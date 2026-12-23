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
$target = [IO.Path]::GetFullPath($ExecutablePath)
$destination = Join-Path $directory 'ATom Image Viewer.lnk'
$staged = Join-Path $directory ('.atomviewer-' + [Guid]::NewGuid().ToString('N') + '.lnk')

function Get-ShortcutTarget([string]$Path) {
    $link = $shell.CreateShortcut($Path)
    try { $link.TargetPath }
    finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($link) }
}

try {
    # COM can fail while writing. Keep the previous shortcut until the new
    # one has been written and its result can be read back.
    $shortcut = $shell.CreateShortcut($staged)
    $shortcut.TargetPath = $target
    $shortcut.WorkingDirectory = [IO.Path]::GetDirectoryName($shortcut.TargetPath)
    $shortcut.IconLocation = $shortcut.TargetPath + ',0'
    $shortcut.Description = 'ATom Image Viewer - ATomSoft'
    $shortcut.Save()
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut)
    $shortcut = $null
    if ((Get-ShortcutTarget $staged) -ne $target) {
        throw 'Staged Start menu shortcut points to a different target.'
    }
    if (Test-Path -LiteralPath $destination -PathType Leaf) {
        if ((Get-ShortcutTarget $destination) -ne $target) {
            throw 'An unrelated Start menu shortcut already uses the name ATom Image Viewer.'
        }
        [IO.File]::Replace($staged, $destination, [NullString]::Value)
    } else {
        [IO.File]::Move($staged, $destination)
    }
    if ((Get-ShortcutTarget $destination) -ne $target) {
        throw 'Installed Start menu shortcut points to a different target.'
    }
    # Migrate both earlier layouts only after the new shortcut is usable.
    foreach ($legacy in (Join-Path $ProgramsDirectory 'ATomImageViewer.lnk'), (Join-Path $directory 'ATomImageViewer.lnk')) {
        if (Test-Path -LiteralPath $legacy -PathType Leaf) {
            try {
                if ((Get-ShortcutTarget $legacy) -eq $target) {
                    Remove-Item -LiteralPath $legacy -ErrorAction Stop
                }
            } catch {
                Write-Warning "Could not migrate the old Start menu shortcut: $($_.Exception.Message)"
            }
        }
    }
} finally {
    if ($shortcut) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shortcut) }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell)
    if (Test-Path -LiteralPath $staged -PathType Leaf) { Remove-Item -LiteralPath $staged -Force }
}
