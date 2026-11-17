[CmdletBinding()]
param(
    [string]$DemoRoot = 'D:\FotoDemo',
    [string]$RawDir = '',
    [switch]$SkipPhotoDownload,
    [switch]$SkipScreenshots,
    [switch]$SkipDownload,
    [switch]$CheckOnly,
    [ValidateRange(1, 64)][int]$Jobs = 1
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $RawDir) { $RawDir = Join-Path $root '.local\product-web-raw' }
elseif (-not [IO.Path]::IsPathRooted($RawDir)) { $RawDir = Join-Path $root $RawDir }
$rawDir = [IO.Path]::GetFullPath($RawDir)
$profileDir = Join-Path $root '.local\product-web-profile'
function Invoke-Checked([string]$Command, [string[]]$CommandArgs) {
    & $Command @CommandArgs
    if ($LASTEXITCODE -ne 0) { throw "$Command failed ($LASTEXITCODE)." }
}
$names = @('ATOMIMAGEVIEWER_DEMO_ROOT', 'ATOMIMAGEVIEWER_WEB_SCREENSHOTS', 'ATOMIMAGEVIEWER_CONFIG_DIR')
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
Push-Location $root
try {
    if ($CheckOnly) {
        Invoke-Checked 'python' @('scripts/update_product_web.py', '--demo-root', $DemoRoot, '--raw-dir', $rawDir, '--check')
    } else {
        if (-not $SkipPhotoDownload) { Invoke-Checked 'python' @('scripts/prepare_demo_photos.py', '--root', $DemoRoot) }
        Invoke-Checked 'python' @('scripts/update_product_web.py', '--demo-root', $DemoRoot, '--check-photos')
        if (-not $SkipScreenshots) {
            New-Item -ItemType Directory -Force -Path $profileDir | Out-Null
            New-Item -ItemType Directory -Force -Path $rawDir | Out-Null
            $stateFile = Join-Path $rawDir 'source-state-before.json'
            $provenanceFile = Join-Path $rawDir 'capture-provenance.json'
            if (Test-Path -LiteralPath $provenanceFile) { Remove-Item -LiteralPath $provenanceFile }
            $state = & python 'scripts/update_product_web.py' '--source-state'
            if ($LASTEXITCODE -ne 0) { throw "Unable to record source state ($LASTEXITCODE)." }
            [IO.File]::WriteAllText($stateFile, ($state -join "`n"), [Text.UTF8Encoding]::new($false))
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_DEMO_ROOT', $DemoRoot, 'Process')
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_WEB_SCREENSHOTS', $rawDir, 'Process')
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_CONFIG_DIR', $profileDir, 'Process')
            Invoke-Checked 'cargo' @('test', '--locked', '--lib', 'render_product_web_screenshots', '-j', "$Jobs", '--', '--ignored', '--nocapture')
            Invoke-Checked 'python' @('scripts/update_product_web.py', '--raw-dir', $rawDir, '--record-capture', $stateFile)
        }
        $argsForPython = @('scripts/update_product_web.py', '--demo-root', $DemoRoot, '--raw-dir', $rawDir)
        if ($SkipDownload) { $argsForPython += '--skip-download' }
        Invoke-Checked 'python' $argsForPython
    }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
    Pop-Location
}
