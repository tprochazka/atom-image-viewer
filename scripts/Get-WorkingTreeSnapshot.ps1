function Get-WorkingTreeSnapshot {
    param([string]$Root, [string]$Revision)

    # A separate index includes the working files without staging anything for the user.
    $index = Join-Path ([IO.Path]::GetTempPath()) ('atomviewer-index-' + [Guid]::NewGuid().ToString('N'))
    $previousIndex = $env:GIT_INDEX_FILE
    try {
        $env:GIT_INDEX_FILE = $index
        & git -C $Root -c core.splitIndex=false read-tree $Revision
        if ($LASTEXITCODE -ne 0) { throw 'Cannot initialize the temporary build index.' }
        & git -C $Root -c core.splitIndex=false add -A -- .
        if ($LASTEXITCODE -ne 0) { throw 'Cannot capture the working files for the local build.' }
        $tree = (& git -C $Root -c core.splitIndex=false write-tree | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or $tree -notmatch '^[0-9a-fA-F]{40}$') {
            throw 'Cannot write the local build source tree.'
        }
        return $tree
    } finally {
        $env:GIT_INDEX_FILE = $previousIndex
        foreach ($file in @($index, "$index.lock")) {
            if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
        }
    }
}
