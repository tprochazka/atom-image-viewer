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
$destination = Join-Path $directory 'ATomImageViewer.lnk'
$staged = Join-Path $directory ('.atomviewer-' + [Guid]::NewGuid().ToString('N') + '.lnk')
try {
    # COM can fail while writing. Keep the previous shortcut until the new
    # one has been written and its result can be read back.
    $shortcut = $shell.CreateShortcut($staged)
    $shortcut.TargetPath = [IO.Path]::GetFullPath($ExecutablePath)
    $shortcut.WorkingDirectory = [IO.Path]::GetDirectoryName($shortcut.TargetPath)
    $shortcut.IconLocation = $shortcut.TargetPath + ',0'
    $shortcut.Description = 'ATomImageViewer - ATomSoft'
    $shortcut.Save()
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut)
    $shortcut = $shell.CreateShortcut($staged)
    if ($shortcut.TargetPath -ne [IO.Path]::GetFullPath($ExecutablePath)) {
        throw 'Staged Start menu shortcut points to a different target.'
    }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut)
    $shortcut = $null
    if (Test-Path -LiteralPath $destination -PathType Leaf) {
        [IO.File]::Replace($staged, $destination, [NullString]::Value)
    } else {
        [IO.File]::Move($staged, $destination)
    }
} finally {
    if ($shortcut) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut) }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
    if (Test-Path -LiteralPath $staged -PathType Leaf) { Remove-Item -LiteralPath $staged -Force }
}
