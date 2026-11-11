[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$NoStart,
    [switch]$OpenDefaultApps,
    [switch]$StopRunning,
    [ValidateRange(1, 64)][int]$Jobs = 1,
    [string]$RuntimePath
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath($PSScriptRoot)
$identity = Get-Content -LiteralPath (Join-Path $root 'app-identity.json') -Raw -Encoding UTF8 | ConvertFrom-Json
if ($identity.manufacturer -ne 'ATomSoft' -or $identity.app_id -ne 'ATomSoft.ATomImageViewer' -or $identity.prog_id -ne 'ATomSoft.ATomImageViewer.Image' -or
    $identity.executable_name -ne 'ATomImageViewer.exe' -or $identity.install_folder -ne 'ImageViewer' -or $identity.cargo_binary -ne 'ATomImageViewer') {
    throw 'Unexpected app identity; refusing to deploy.'
}
$local = [Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)
if ([string]::IsNullOrWhiteSpace($local)) { throw 'LocalAppData is unavailable.' }
$install = [IO.Path]::GetFullPath([IO.Path]::Combine($local, 'Programs', $identity.manufacturer, $identity.install_folder))
$exe = [IO.Path]::Combine($install, $identity.executable_name)
$release = [IO.Path]::GetFullPath([IO.Path]::Combine($root, 'target', 'release', $identity.executable_name))

function Assert-NoRunningInstances {
    $running = @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
        try {
            $path = $_.Path
            $path -and (([IO.Path]::GetFullPath($path) -eq $exe) -or ([IO.Path]::GetFullPath($path) -eq $release))
        } catch { $false }
    })
    if ($running.Count -gt 0 -and -not $StopRunning) {
        throw "ATomImageViewer is running (PID $($running.Id -join ', ')). Close it and retry, or explicitly pass -StopRunning."
    }
    foreach ($process in $running) { Stop-Process -Id $process.Id -ErrorAction Stop }
    if ($running.Count -gt 0) { Wait-Process -Id @($running.Id) -Timeout 15 -ErrorAction Stop }
}

Assert-NoRunningInstances
Push-Location $root
try {
    if (-not $SkipBuild) {
        & cargo build --release --locked --bin $identity.cargo_binary -j $Jobs
        if ($LASTEXITCODE -ne 0) { throw "Release build failed ($LASTEXITCODE)." }
    }
    $packageArgs = @{}
    if ($RuntimePath) { $packageArgs.RuntimePath = $RuntimePath }
    & (Join-Path $root 'scripts\package.ps1') @packageArgs
} finally { Pop-Location }

$bundle = Join-Path $root 'dist\ATomImageViewer'
$packageNames = @($identity.executable_name, 'vcruntime140.dll', 'START.txt', 'SHA256SUMS.txt', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'SOURCE.zip')
$names = $packageNames + @('deployment.json')
$versionLine = Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $versionLine) { throw 'Could not determine package version.' }
$version = $versionLine.Matches[0].Groups[1].Value
# Drain native output before selecting a line: Select-Object -First can stop git
# prematurely and report LASTEXITCODE=-1 in Windows PowerShell 5.1.
$commitOutput = @(& git -C $root rev-parse HEAD 2>$null)
$commitExit = $LASTEXITCODE
$commit = $commitOutput | Select-Object -First 1
if ($commitExit -ne 0 -or $commit -notmatch '^[0-9a-fA-F]{40}$') { throw 'Could not determine Git commit.' }
New-Item -ItemType Directory -Path $install -Force | Out-Null
$stage = [IO.Path]::Combine($install, '.stage-' + [Guid]::NewGuid().ToString('N'))
if ([IO.Path]::GetDirectoryName($stage) -ne $install) { throw 'Invalid staging directory.' }
New-Item -ItemType Directory -Path $stage | Out-Null
$changed = New-Object System.Collections.ArrayList
$hadOldExe = Test-Path -LiteralPath $exe -PathType Leaf
$rollbackErrors = @()
try {
    foreach ($name in $packageNames) {
        $source = Join-Path $bundle $name
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { throw "Package file missing: $name" }
        $destination = Join-Path $stage $name
        Copy-Item -LiteralPath $source -Destination $destination
        if ((Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash) {
            throw "Staging hash mismatch: $name"
        }
    }
    $sourceHash = (Get-FileHash -LiteralPath (Join-Path $bundle $identity.executable_name) -Algorithm SHA256).Hash.ToLowerInvariant()
    [ordered]@{ version = $version; commit = $commit; source_sha256 = $sourceHash; app_id = $identity.app_id; prog_id = $identity.prog_id; executable_name = $identity.executable_name } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'deployment.json') -Encoding UTF8
    Assert-NoRunningInstances
    foreach ($name in $names) {
        $target = Join-Path $install $name
        $incoming = Join-Path $stage $name
        $backup = Join-Path $stage ($name + '.previous')
        $existed = Test-Path -LiteralPath $target -PathType Leaf
        if ($existed) { [IO.File]::Replace($incoming, $target, $backup) }
        else { [IO.File]::Move($incoming, $target) }
        [void]$changed.Add([pscustomobject]@{ Target = $target; Backup = $backup; Existed = $existed })
        if ($name -ne 'deployment.json' -and (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath (Join-Path $bundle $name) -Algorithm SHA256).Hash) {
            throw "Installed hash mismatch: $name"
        }
    }
    $registration = Start-Process -FilePath $exe -ArgumentList '--register' -Wait -PassThru -WindowStyle Hidden
    if ($registration.ExitCode -ne 0) { throw "Registration failed ($($registration.ExitCode))." }
    foreach ($name in $packageNames) {
        if ((Get-FileHash -LiteralPath (Join-Path $install $name) -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath (Join-Path $bundle $name) -Algorithm SHA256).Hash) { throw "Installed hash changed during registration: $name" }
    }
    Write-Host "Deployed: $exe"
    Write-Host "SHA256: $sourceHash"
} catch {
    $failure = $_
    $rollbackErrors = @()
    for ($i = $changed.Count - 1; $i -ge 0; $i--) {
        $entry = $changed[$i]
        try {
            if ($entry.Existed) { [IO.File]::Copy($entry.Backup, $entry.Target, $true) }
            elseif (Test-Path -LiteralPath $entry.Target -PathType Leaf) { Remove-Item -LiteralPath $entry.Target -Force }
        } catch { $rollbackErrors += $_.Exception.Message }
    }
    if ($hadOldExe -and (Test-Path -LiteralPath $exe -PathType Leaf) -and $rollbackErrors.Count -eq 0) {
        try {
            $oldRegistration = Start-Process -FilePath $exe -ArgumentList '--register' -Wait -PassThru -WindowStyle Hidden
            if ($oldRegistration.ExitCode -ne 0) { $rollbackErrors += "Previous registration failed ($($oldRegistration.ExitCode))." }
        } catch { $rollbackErrors += $_.Exception.Message }
    }
    if ($rollbackErrors.Count -gt 0) { throw "Deployment failed: $failure. Rollback errors: $($rollbackErrors -join '; '). Backups remain in $stage" }
    throw $failure
} finally {
    # Never recursively delete: only known files within the generated staging directory.
    if ($rollbackErrors.Count -eq 0 -and (Test-Path -LiteralPath $stage -PathType Container)) {
        foreach ($name in $names) {
            foreach ($suffix in @('', '.previous')) {
                $file = Join-Path $stage ($name + $suffix)
                if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file -Force }
            }
        }
        Remove-Item -LiteralPath $stage -ErrorAction SilentlyContinue
    }
}
& (Join-Path $root 'scripts\install-shortcut.ps1') -ExecutablePath $exe
if ($OpenDefaultApps) {
    $defaults = Start-Process -FilePath $exe -ArgumentList '--default-apps' -Wait -PassThru -WindowStyle Hidden
    if ($defaults.ExitCode -ne 0) { throw "Opening Default Apps failed ($($defaults.ExitCode)); deployment remains installed." }
}
if (-not $NoStart) { Start-Process -FilePath $exe | Out-Null }



