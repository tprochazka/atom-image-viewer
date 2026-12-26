$ErrorActionPreference = 'Stop'
$base = Join-Path ([IO.Path]::GetTempPath()) ('release test ž ' + [Guid]::NewGuid().ToString('N'))
$root = Join-Path $base 'project'
$local = Join-Path $base 'local'
New-Item -ItemType Directory -Path (Join-Path $root 'scripts'), (Join-Path $root 'dist\ATomImageViewer-local'), $local -Force | Out-Null
try {
    $script = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '..\Build-Release.ps1')
    $script = $script.Replace('$local = [Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)', ('$local = ' + "'" + $local.Replace("'", "''") + "'"))
    Set-Content -LiteralPath (Join-Path $root 'Build-Release.ps1') -Value $script -Encoding UTF8
    '{"manufacturer":"ATomSoft","app_id":"ATomSoft.ATomImageViewer","prog_id":"ATomSoft.ATomImageViewer.Image","executable_name":"ATomImageViewer.exe","install_folder":"ImageViewer","cargo_binary":"ATomImageViewer"}' | Set-Content (Join-Path $root 'app-identity.json')
    'version = "1.2.0"' | Set-Content (Join-Path $root 'Cargo.toml')
    'param([switch]$LocalInstall, [switch]$AllowDirty, [int]$Jobs); if (!$LocalInstall) { throw "Local install must not build the distribution archive" }; $global:packageAllowsDirty = [bool]$AllowDirty' | Set-Content (Join-Path $root 'scripts\New-ReleasePackage.ps1')
    @'
param([switch]$PassThru)
$output = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist\aiv_codec_jxl.dll'
Set-Content -LiteralPath $output -Value 'new-codec'
[pscustomobject]@{ Modules = @($output) }
'@ | Set-Content (Join-Path $root 'scripts\Build-CodecBundle.ps1')
    'param($Jobs); if ($global:atomReleaseQualityFailure) { throw "Simulated quality failure" }' | Set-Content (Join-Path $root 'scripts\Test.ps1')
    'param([switch]$AllowDirty, [int]$Jobs); $global:buildAllowsDirty = [bool]$AllowDirty' | Set-Content (Join-Path $root 'scripts/Build-ReleaseBinary.ps1')
    $shortcutScript = Join-Path $root 'scripts\Install-Shortcut.ps1'
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\scripts\Install-Shortcut.ps1') -Destination $shortcutScript
    $programs = Join-Path $base 'Start Menu'
    $script = $script.Replace('-ExecutablePath $exe', ('-ExecutablePath $exe -ProgramsDirectory ' + "'" + $programs.Replace("'", "''") + "'"))
    Set-Content -LiteralPath (Join-Path $root 'Build-Release.ps1') -Value $script -Encoding UTF8
    $bundle = Join-Path $root 'dist\ATomImageViewer-local'
    foreach ($name in @('ATomImageViewer.exe','START.txt','SHA256SUMS.txt','LICENSE','THIRD_PARTY_NOTICES.md','SOURCE.zip')) { Set-Content (Join-Path $bundle $name) "new-$name" }
    @{ commit = '0123456789012345678901234567890123456789'; version = '1.2.3'; exe_sha256 = (Get-FileHash (Join-Path $bundle 'ATomImageViewer.exe')).Hash } |
        ConvertTo-Json | Set-Content (Join-Path $bundle 'build-provenance.json')
    function Get-Process { @() }
    # Like a native process, the producer must finish before its exit code is
    # reliable. Selecting its first output inline would interrupt this function.
    $global:LASTEXITCODE = -1
    function git { '0123456789012345678901234567890123456789'; $global:LASTEXITCODE = 0 }
    $global:registrationCalls = 0
    $global:atomReleaseQualityFailure = $false
    $global:failRegistration = $false
    function Start-Process {
        param($FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru, $WindowStyle)
        if ($ArgumentList -eq '--register') {
            $global:registrationCalls++
            if ($global:failRegistration -and $global:registrationCalls -eq 1) { return [pscustomobject]@{ ExitCode = 7 } }
        }
        return [pscustomobject]@{ ExitCode = 0 }
    }
    & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart
    $installed = Join-Path $local 'Programs\ATomSoft\ImageViewer'
    $codec = Join-Path $installed 'codecs\aiv_codec_jxl.dll'
    if ((Get-Content (Join-Path $installed 'ATomImageViewer.exe') -Raw).Trim() -ne 'new-ATomImageViewer.exe') { throw 'First install failed' }
    if ((Get-Content -LiteralPath $codec -Raw).Trim() -ne 'new-codec') { throw 'First codec install failed' }
    if (Test-Path -LiteralPath (Join-Path $installed 'SOURCE.zip')) { throw 'The local install copied the source archive' }
    $manifest = Get-Content (Join-Path $installed 'deployment.json') -Raw | ConvertFrom-Json
    if ($manifest.version -ne '1.2.3' -or $manifest.codec_sha256.'aiv_codec_jxl.dll' -ne (Get-FileHash -LiteralPath $codec).Hash) { throw 'Manifest missing or codec hash mismatch' }
    $shell = New-Object -ComObject WScript.Shell
    $target = Join-Path $installed 'ATomImageViewer.exe'
    $shortcut = $shell.CreateShortcut((Join-Path $programs 'ATomSoft\ATom Image Viewer.lnk'))
    if ($shortcut.TargetPath -ne $target) { throw 'Start shortcut target is incorrect' }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut)
    $legacy = Join-Path $programs 'ATomSoft\ATomImageViewer.lnk'
    $unrelated = Join-Path $programs 'ATomImageViewer.lnk'
    foreach ($path in $legacy, $unrelated) {
        $link = $shell.CreateShortcut($path)
        $link.TargetPath = if ($path -eq $legacy) { $target } else { Join-Path $base 'unrelated.exe' }
        $link.Save()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($link)
    }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
    # A normal update exercises replacing an existing .lnk, not just creating it.
    & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart
    if (!(Test-Path -LiteralPath (Join-Path $programs 'ATomSoft\ATom Image Viewer.lnk'))) {
        throw 'Updating the existing Start shortcut failed.'
    }
    if (Test-Path -LiteralPath $legacy) { throw 'Old shortcut to this application was not removed.' }
    if (!(Test-Path -LiteralPath $unrelated)) { throw 'Unrelated shortcut was removed.' }
    foreach ($name in @('ATomImageViewer.exe','vcruntime140.dll','LICENSE','THIRD_PARTY_NOTICES.md','SOURCE.zip')) { Set-Content (Join-Path $installed $name) "old-$name" }
    Set-Content -LiteralPath $codec -Value 'old-codec'
    $global:registrationCalls = 0; $global:failRegistration = $true
    $failed = $false
    try { & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart } catch { $failed = $true }
    if (-not $failed -or $global:registrationCalls -ne 2) { throw 'Failed registration did not restore old registration' }
    foreach ($name in @('ATomImageViewer.exe','vcruntime140.dll','LICENSE','THIRD_PARTY_NOTICES.md','SOURCE.zip')) {
        if ((Get-Content (Join-Path $installed $name) -Raw).Trim() -ne "old-$name") { throw "Rollback failed: $name" }
    }
    if ((Get-Content -LiteralPath $codec -Raw).Trim() -ne 'old-codec') { throw 'Codec rollback failed' }
    if (@(Get-ChildItem -LiteralPath $installed -Directory -Filter '.stage-*').Count -ne 0) { throw 'Staging cleanup failed' }
    $global:atomReleaseQualityFailure = $true
    $global:registrationCalls = 0
    $blocked = $false
    try { & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart } catch {
        if ($_.Exception.Message -ne 'Simulated quality failure') { throw }
        $blocked = $true
    }
    if (-not $blocked -or $global:registrationCalls -ne 0) { throw 'Quality failure did not block deployment' }
    if ((Get-Content (Join-Path $installed 'ATomImageViewer.exe') -Raw).Trim() -ne 'old-ATomImageViewer.exe') { throw 'Quality failure changed installed executable' }
    $global:atomReleaseQualityFailure = $false
    New-Item -ItemType Directory -Path (Join-Path $root 'target\release') -Force | Out-Null
    $candidate = Join-Path $root 'target\release\ATomImageViewer.exe'
    Copy-Item -LiteralPath (Join-Path $bundle 'ATomImageViewer.exe') -Destination $candidate
    $report = Join-Path $root 'comparison.json'
    foreach ($status in @('regressed', 'inconclusive', 'incomparable')) {
        @{ status=$status; candidate_exe_sha256=(Get-FileHash -LiteralPath $candidate).Hash } | ConvertTo-Json | Set-Content -LiteralPath $report
        $blocked = $false
        try { & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart -PerformanceReportPath $report } catch {
            if ($_.Exception.Message -ne "Performance comparison is $status; release blocked.") { throw }
            $blocked = $true
        }
        if (-not $blocked -or $global:registrationCalls -ne 0) { throw 'Performance gate did not block deployment' }
    }
    @{ status='pass'; candidate_exe_sha256=('0' * 64) } | ConvertTo-Json | Set-Content -LiteralPath $report
    $blocked = $false
    try { & (Join-Path $root 'Build-Release.ps1') -SkipBuild -NoStart -PerformanceReportPath $report } catch {
        if ($_.Exception.Message -ne 'Performance comparison does not identify this release executable.') { throw }
        $blocked = $true
    }
    if (-not $blocked -or $global:registrationCalls -ne 0) { throw 'Stale performance result accepted' }
    $global:failRegistration = $false
    $global:buildAllowsDirty = $false
    $global:packageAllowsDirty = $false
    @{ commit = '0123456789012345678901234567890123456789'; version = '1.2.3-dev'; working_tree = $true; exe_sha256 = (Get-FileHash (Join-Path $bundle 'ATomImageViewer.exe')).Hash } |
        ConvertTo-Json | Set-Content (Join-Path $bundle 'build-provenance.json')
    & (Join-Path $root 'Build-Release.ps1') -AllowDirty -NoStart
    $manifest = Get-Content (Join-Path $installed 'deployment.json') -Raw | ConvertFrom-Json
    if (!$global:buildAllowsDirty -or !$global:packageAllowsDirty -or !$manifest.working_tree -or $manifest.version -ne '1.2.3-dev') {
        throw 'Local development flag or provenance did not reach deployment.'
    }
    Write-Host 'Release deployment, registration rollback, and local development tests passed.'
} finally {
    if (([IO.Path]::GetDirectoryName($base) -eq [IO.Path]::GetTempPath().TrimEnd('\')) -and ([IO.Path]::GetFileName($base) -like 'release test ž *')) { Remove-Item -LiteralPath $base -Recurse -Force }
}


