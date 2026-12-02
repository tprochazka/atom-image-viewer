[CmdletBinding()]
param(
    [string]$DemoRoot = 'D:\FotoDemo',
    [string]$RawDir = '',
    [switch]$SkipCapture,
    [switch]$CheckOnly,
    [ValidateRange(1, 64)][int]$Jobs = 1
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $RawDir) { $RawDir = Join-Path $root '.local\product-video-raw' }
elseif (-not [IO.Path]::IsPathRooted($RawDir)) { $RawDir = Join-Path $root $RawDir }
$RawDir = [IO.Path]::GetFullPath($RawDir)
$names = @('ATOMIMAGEVIEWER_DEMO_ROOT', 'ATOMIMAGEVIEWER_WEB_VIDEOS', 'ATOMIMAGEVIEWER_CONFIG_DIR', 'ATOMIMAGEVIEWER_VIDEO_PILOT')
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
function Invoke-Checked([string]$Command, [string[]]$CommandArgs) {
    & $Command @CommandArgs
    if ($LASTEXITCODE -ne 0) { throw "$Command failed ($LASTEXITCODE)." }
}
Push-Location $root
try {
    if ($CheckOnly) {
        Invoke-Checked 'python' @('scripts/update_product_videos.py', '--check')
    } else {
        Invoke-Checked 'python' @('scripts/update_product_web.py', '--demo-root', $DemoRoot, '--prepare-web-photos')
        Invoke-Checked 'python' @('scripts/update_product_web.py', '--demo-root', $DemoRoot, '--check-photos')
        if (-not $SkipCapture) {
            New-Item -ItemType Directory -Force -Path $rawDir | Out-Null
            $stateFile = Join-Path $rawDir 'source-state-before.json'
            $state = & python 'scripts/update_product_web.py' '--source-state'
            if ($LASTEXITCODE -ne 0) { throw 'Cannot record source state.' }
            [IO.File]::WriteAllText($stateFile, ($state -join "`n"), [Text.UTF8Encoding]::new($false))
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_DEMO_ROOT', $DemoRoot, 'Process')
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_WEB_VIDEOS', $rawDir, 'Process')
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_VIDEO_PILOT', '0', 'Process')
            [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_CONFIG_DIR', (Join-Path $root '.local\product-video-profile'), 'Process')
            Invoke-Checked 'cargo' @('test', '--locked', '--lib', 'render_product_web_videos', '-j', "$Jobs", '--', '--ignored', '--nocapture')
            Invoke-Checked 'python' @('scripts/update_product_videos.py', '--raw-dir', $rawDir, '--record-capture', $stateFile)
        }
        Invoke-Checked 'python' @('scripts/update_product_videos.py', '--raw-dir', $rawDir)
        Invoke-Checked 'python' @('scripts/update_product_videos.py', '--check')
    }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
    Pop-Location
}
