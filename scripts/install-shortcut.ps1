param(
    [Parameter(Mandatory = $true)][string]$ExecutablePath,
    [string]$ProgramsDirectory = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $ExecutablePath -PathType Leaf)) { throw 'Installed executable is missing.' }
if ([string]::IsNullOrWhiteSpace($ProgramsDirectory)) { throw 'Start menu directory is unavailable.' }
$directory = Join-Path $ProgramsDirectory 'ATomSoft'
New-Item -ItemType Directory -Path $directory -Force | Out-Null
$shell = New-Object -ComObject WScript.Shell
$shortcut = $null
try {
    $shortcut = $shell.CreateShortcut((Join-Path $directory 'ATomImageViewer.lnk'))
    $shortcut.TargetPath = [IO.Path]::GetFullPath($ExecutablePath)
    $shortcut.WorkingDirectory = [IO.Path]::GetDirectoryName($shortcut.TargetPath)
    $shortcut.IconLocation = $shortcut.TargetPath + ',0'
    $shortcut.Description = 'ATomImageViewer - ATomSoft'
    $shortcut.Save()
} finally {
    if ($shortcut) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut) }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
}
