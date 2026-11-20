$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$script = Join-Path (Split-Path -Parent $PSScriptRoot) 'scripts\Rename-PhotoCompanions.ps1'
$root = Join-Path ([IO.Path]::GetTempPath()) ("atomviewer-migration-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
try {
    $nested = Join-Path $root 'nested [test]'
    New-Item -ItemType Directory -Path $nested | Out-Null
    $ownedEdit = '{"app":"ATomImageViewer","version":1,"source_identity":{"len":4,"modified_ns":"0"},"crop":{"x":0,"y":0,"width":1,"height":1}}'
    $oldEdit = Join-Path $nested 'photo.JPG.atomimage.json'
    $newEdit = Join-Path $nested 'photo.JPG.atomviewer.json'
    $oldIndex = Join-Path $root '.lumenview.sqlite'
    $newIndex = Join-Path $root '.atomviewer-slideshow.sqlite'
    $pending = Join-Path $root '.atomimageviewer-delete-00000000000000000000000000000042.pending'
    [IO.File]::WriteAllText($oldEdit, $ownedEdit)
    [IO.File]::WriteAllText($pending, 'pending')
    [IO.File]::WriteAllText((Join-Path $nested 'invalid.atomimage.json'), '{')
    [IO.File]::WriteAllText((Join-Path $nested 'both.jpg.atomimage.json'), $ownedEdit)
    [IO.File]::WriteAllText((Join-Path $nested 'both.jpg.atomviewer.json'), 'do not overwrite')
    [IO.File]::WriteAllText((Join-Path $nested '.lumenview.sqlite'), 'foreign')
    # Only the SQLite header is needed by the migration ownership check.
    $header = New-Object byte[] 100
    [Text.Encoding]::ASCII.GetBytes("SQLite format 3`0").CopyTo($header, 0)
    $header[63] = 1
    [byte[]]$appId = 0x4c, 0x56, 0x43, 0x41
    $appId.CopyTo($header, 68)
    [IO.File]::WriteAllBytes($oldIndex, $header)
    $indexHash = (Get-FileHash -LiteralPath $oldIndex).Hash
    $preview = & $script -Root $root
    if ($preview.Indexes -ne 1 -or $preview.Sidecars -ne 1 -or $preview.Conflicts -ne 1 -or
        $preview.Unrecognized -ne 2 -or $preview.Errors -ne 0 -or $preview.Renamed -ne 0) {
        throw "Unexpected migration preview: $($preview | ConvertTo-Json -Compress)"
    }
    if (!(Test-Path -LiteralPath $oldIndex) -or (Test-Path -LiteralPath $newEdit)) {
        throw 'Preview modified files.'
    }
    $applied = & $script -Root $root -Apply
    if ($applied.Renamed -ne 2 -or $applied.Errors -ne 0) { throw 'Migration did not rename both owned files.' }
    if ((Get-FileHash -LiteralPath $newIndex).Hash -ne $indexHash -or [IO.File]::ReadAllText($newEdit) -cne $ownedEdit) {
        throw 'Migration changed file contents.'
    }
    if ((Test-Path -LiteralPath $oldEdit) -or (Test-Path -LiteralPath $oldIndex) -or
        !(Test-Path -LiteralPath $pending) -or
        [IO.File]::ReadAllText((Join-Path $nested 'both.jpg.atomviewer.json')) -cne 'do not overwrite') {
        throw 'Migration modified a file outside the eligible set.'
    }
    $again = & $script -Root $root -Apply
    if ($again.Renamed -ne 0 -or $again.Errors -ne 0) { throw 'Migration is not repeatable.' }
    $intermediate = Join-Path $root '.atomviewer.sqlite'
    [IO.File]::Move($newIndex, $intermediate)
    $last = & $script -Root $root -Apply -TopLevelOnly
    if ($last.Renamed -ne 1 -or $last.Directories -ne 1 -or
        (Test-Path -LiteralPath $intermediate) -or (Get-FileHash -LiteralPath $newIndex).Hash -ne $indexHash) {
        throw 'The intermediate catalog name did not migrate to the final name.'
    }
    Write-Host 'Photo companion migration tests passed.'
} finally {
    $resolved = (Get-Item -LiteralPath $root).FullName
    if ($resolved -eq [IO.Path]::GetFullPath($root)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
