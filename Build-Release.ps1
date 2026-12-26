[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$AllowDirty,
    [switch]$NoStart,
    [switch]$OpenDefaultApps,
    [switch]$StopRunning,
    [string]$PerformanceReportPath,
    [ValidateRange(1, 64)][int]$Jobs = 1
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
    foreach ($process in $running) {
        if (-not $process.CloseMainWindow()) { throw "Cannot gracefully close viewer PID $($process.Id)." }
    }
    if ($running.Count -gt 0) { Wait-Process -Id @($running.Id) -Timeout 15 -ErrorAction Stop }
}

# Checks also apply to packaging an existing binary with -SkipBuild.
# They run before asking the running viewer to be closed for deployment.
& (Join-Path $root 'scripts\Test.ps1') -Jobs $Jobs
Assert-NoRunningInstances
$performanceStatus = 'unmeasured'
Push-Location $root
try {
    if (-not $SkipBuild) {
        & (Join-Path $root "scripts\Build-ReleaseBinary.ps1") -Jobs $Jobs -AllowDirty:$AllowDirty
    }
    # A measured comparison may approve only this exact executable. Never reuse
    # a passing result from another build, or publish a known measured regression.
    $explicitPerformanceReport = $PSBoundParameters.ContainsKey('PerformanceReportPath')
    if (-not $PerformanceReportPath) {
        $latestComparison = Join-Path $root '.local\performance\latest-comparison.json'
        if (Test-Path -LiteralPath $latestComparison -PathType Leaf) { $PerformanceReportPath = $latestComparison }
    }
    if ($PerformanceReportPath) {
        $performance = Get-Content -LiteralPath $PerformanceReportPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $candidateHash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
        $hashProperty = $performance.PSObject.Properties['candidate_exe_sha256']
        $matchesCurrent = $hashProperty -and $hashProperty.Value -ieq $candidateHash
        if ($explicitPerformanceReport -and -not $matchesCurrent) {
            throw 'Performance comparison does not identify this release executable.'
        }
        if ($matchesCurrent -and $performance.status -ne 'pass') {
            throw "Performance comparison is $($performance.status); release blocked."
        }
        if ($matchesCurrent) { $performanceStatus = 'pass' }
    }
    & (Join-Path $root 'scripts\New-ReleasePackage.ps1') -LocalInstall -Jobs $Jobs -AllowDirty:$AllowDirty
    $codecBundle = & (Join-Path $root 'scripts\Build-CodecBundle.ps1') -PassThru
} finally { Pop-Location }

$bundle = Join-Path $root 'dist\ATomImageViewer-local'
$packageNames = @($identity.executable_name, 'START.txt', 'SHA256SUMS.txt', 'LICENSE', 'THIRD_PARTY_NOTICES.md')
$sources = [ordered]@{}
foreach ($name in $packageNames) { $sources[$name] = Join-Path $bundle $name }
if (@($codecBundle.Modules).Count -eq 0) { throw 'No codec modules were built.' }
$codecHashes = [ordered]@{}
foreach ($module in $codecBundle.Modules) {
    $filename = Split-Path -Leaf $module
    if ($filename -cnotmatch '^aiv_codec_[a-z0-9]+\.dll$') { throw "Unexpected codec module name: $filename" }
    $sources[(Join-Path 'codecs' $filename)] = $module
}
$names = @($sources.Keys) + @('deployment.json')
$proof = Get-Content -LiteralPath (Join-Path $bundle 'build-provenance.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$workingTree = [bool]($proof.PSObject.Properties['working_tree'] -and $proof.working_tree)
$version = $proof.version
if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(?:-dev|-beta\.[1-9][0-9]*)?$') { throw 'Could not determine the packaged build version.' }
$commit = $proof.commit
if ($commit -notmatch '^[0-9a-fA-F]{40}$' -or
    $proof.exe_sha256 -ne (Get-FileHash -LiteralPath (Join-Path $bundle $identity.executable_name)).Hash) {
    throw 'Packaged executable does not match its build provenance.'
}
New-Item -ItemType Directory -Path $install -Force | Out-Null
$installedCodecs = Join-Path $install 'codecs'
New-Item -ItemType Directory -Path $installedCodecs -Force | Out-Null
if ((Get-Item -LiteralPath $installedCodecs -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'The installed codecs directory is a reparse point.'
}
$stage = [IO.Path]::Combine($install, '.stage-' + [Guid]::NewGuid().ToString('N'))
if ([IO.Path]::GetDirectoryName($stage) -ne $install) { throw 'Invalid staging directory.' }
New-Item -ItemType Directory -Path $stage | Out-Null
$stagedCodecs = Join-Path $stage 'codecs'
$sourceHashes = @{}
$changed = New-Object System.Collections.ArrayList
$hadOldExe = Test-Path -LiteralPath $exe -PathType Leaf
$rollbackErrors = @()
try {
    New-Item -ItemType Directory -Path $stagedCodecs | Out-Null
    foreach ($name in $sources.Keys) {
        $source = $sources[$name]
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { throw "Package file missing: $name" }
        $destination = Join-Path $stage $name
        Copy-Item -LiteralPath $source -Destination $destination
        $sourceHashes[$name] = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
        if ($name.StartsWith('codecs\')) {
            $codecHashes[(Split-Path -Leaf $name)] = $sourceHashes[$name].ToLowerInvariant()
        }
        if ($sourceHashes[$name] -ne (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash) {
            throw "Staging hash mismatch: $name"
        }
    }
    $sourceHash = $sourceHashes[$identity.executable_name].ToLowerInvariant()
    [ordered]@{ version = $version; commit = $commit; working_tree = $workingTree; source_sha256 = $sourceHash; app_id = $identity.app_id; prog_id = $identity.prog_id; executable_name = $identity.executable_name; performance_status = $performanceStatus; codec_sha256 = $codecHashes } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $stage 'deployment.json') -Encoding UTF8
    Assert-NoRunningInstances
    foreach ($name in $names) {
        $target = Join-Path $install $name
        if ($name.StartsWith('codecs\') -and (Test-Path -LiteralPath $target) -and
            ((Get-Item -LiteralPath $target -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "An installed codec module is a reparse point: $name"
        }
        $incoming = Join-Path $stage $name
        $backup = Join-Path $stage ($name + '.previous')
        $existed = Test-Path -LiteralPath $target -PathType Leaf
        if ($existed) { [IO.File]::Replace($incoming, $target, $backup) }
        else { [IO.File]::Move($incoming, $target) }
        [void]$changed.Add([pscustomobject]@{ Target = $target; Backup = $backup; Existed = $existed })
        if ($name -ne 'deployment.json' -and (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -ne $sourceHashes[$name]) {
            throw "Installed hash mismatch: $name"
        }
    }
    $registration = Start-Process -FilePath $exe -ArgumentList '--register' -Wait -PassThru -WindowStyle Hidden
    if ($registration.ExitCode -ne 0) { throw "Registration failed ($($registration.ExitCode))." }
    foreach ($name in $sources.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $install $name) -Algorithm SHA256).Hash -ne $sourceHashes[$name]) { throw "Installed hash changed during registration: $name" }
    }
    # Keep the rollback files until the required Start menu entry is ready.
    & (Join-Path $root 'scripts\Install-Shortcut.ps1') -ExecutablePath $exe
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
        if (Test-Path -LiteralPath $stagedCodecs -PathType Container) {
            Remove-Item -LiteralPath $stagedCodecs -ErrorAction SilentlyContinue
        }
        Remove-Item -LiteralPath $stage -ErrorAction SilentlyContinue
    }
}
if ($OpenDefaultApps) {
    $defaults = Start-Process -FilePath $exe -ArgumentList '--default-apps' -Wait -PassThru -WindowStyle Hidden
    if ($defaults.ExitCode -ne 0) { throw "Opening Default Apps failed ($($defaults.ExitCode)); deployment remains installed." }
}
if (-not $NoStart) { Start-Process -FilePath $exe | Out-Null }



