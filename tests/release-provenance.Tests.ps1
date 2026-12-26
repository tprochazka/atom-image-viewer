$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) '.'))
$fixture = [IO.Path]::GetFullPath((Join-Path $temp ('atomviewer-proof-test-' + [Guid]::NewGuid().ToString('N'))))
if ([IO.Path]::GetDirectoryName($fixture) -ne $temp) { throw 'Invalid test staging directory.' }
$sources = Join-Path $fixture 'scripts'
New-Item -ItemType Directory -Path $sources -Force | Out-Null
$oldTarget = $env:CARGO_TARGET_DIR
try {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\scripts\Build-ReleaseBinary.ps1') -Destination $sources
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\scripts\resolve_build_version.rs') -Destination $sources
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\scripts\Get-WorkingTreeSnapshot.ps1') -Destination $sources
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\build_version.rs') -Destination $fixture
    'version = "1.2.3-dev"' | Set-Content (Join-Path $fixture 'Cargo.toml')
    '' | Set-Content (Join-Path $sources 'verify_static_crt.py')
    '{"executable_name":"ATomImageViewer.exe", "cargo_binary":"ATomImageViewer"}' | Set-Content (Join-Path $fixture 'app-identity.json')
    'committed fixture' | Set-Content (Join-Path $fixture 'tracked.txt')
    & git -C $fixture init --quiet
    if ($LASTEXITCODE -ne 0) { throw 'Test repository creation failed.' }
    & git -C $fixture add -- .
    if ($LASTEXITCODE -ne 0) { throw 'Test source staging failed.' }
    & git -C $fixture -c user.name=Test -c user.email=test@example.invalid -c commit.gpgSign=false commit --quiet -m 'Test build source'
    if ($LASTEXITCODE -ne 0) { throw 'Test source commit failed.' }
    $revision = (& git -C $fixture rev-parse HEAD).Trim()
    'local fixture only' | Set-Content (Join-Path $fixture 'untracked.txt')
    $env:CARGO_TARGET_DIR = 'relative-cache'

    $expectWorkingTree = $false
    function cargo {
        if ((Get-Location).Path -eq $fixture) { throw 'Cargo can see the mutable checkout.' }
        if ($expectWorkingTree) {
            if ((Get-Content 'tracked.txt' -Raw).Trim() -ne 'working fixture' -or
                (Get-Content 'untracked.txt' -Raw).Trim() -ne 'local fixture only' -or
                (Test-Path -LiteralPath 'ignored.txt')) {
                throw 'Working-tree build did not use the correct snapshot files.'
            }
        } elseif ((Test-Path -LiteralPath 'untracked.txt') -or
            (Get-Content 'tracked.txt' -Raw).Trim() -ne 'committed fixture') {
            throw 'Release build did not use only the committed files.'
        }
        if ($env:CARGO_TARGET_DIR -ne (Join-Path $fixture 'relative-cache')) { throw 'Relative target cache resolved from the snapshot rather than the checkout.' }
        $binary = Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc\release\ATomImageViewer.exe'
        New-Item -ItemType Directory -Path (Split-Path -Parent $binary) -Force | Out-Null
        'test executable' | Set-Content -LiteralPath $binary
        $global:LASTEXITCODE = 0
    }
    function python {
        if ([IO.Path]::GetDirectoryName($args[0]) -eq $sources) { throw 'Used the mutable checking script.' }
        $global:LASTEXITCODE = 0
    }

    & (Join-Path $sources 'Build-ReleaseBinary.ps1')
    $candidate = Join-Path $fixture 'target\release\ATomImageViewer.exe'
    $proof = Get-Content -Raw -LiteralPath "$candidate.build.json" | ConvertFrom-Json
    if ($proof.commit -ne $revision -or $proof.exe_sha256 -ne (Get-FileHash -LiteralPath $candidate).Hash) {
        throw 'Executable proof does not match the recorded build.'
    }
    if ($proof.version -ne '1.2.3-dev') { throw 'The untagged build did not use the development baseline.' }
    $packagedSource = Join-Path $fixture 'regenerated.zip'
    & git -C $fixture archive --format=zip "--output=$packagedSource" $revision
    if ($LASTEXITCODE -ne 0 -or $proof.source_archive_sha256 -ne (Get-FileHash -LiteralPath $packagedSource).Hash) {
        throw 'The package cannot reproduce the source archive used by Cargo.'
    }
    if ($env:CARGO_TARGET_DIR -ne 'relative-cache') { throw 'Build did not restore the target cache setting.' }
    & (Join-Path $sources 'Build-ReleaseBinary.ps1') -ReleaseVersion '2.4.6-beta.1'
    $taggedProof = Get-Content -Raw -LiteralPath "$candidate.build.json" | ConvertFrom-Json
    if ($taggedProof.version -ne '2.4.6-beta.1') { throw 'The tagged build did not preserve the beta suffix.' }
    & git -C $fixture tag '1.2.3'
    if ($LASTEXITCODE -ne 0) { throw 'Could not tag the test fixture.' }
    'staged fixture' | Set-Content (Join-Path $fixture 'tracked.txt')
    & git -C $fixture add -- tracked.txt
    if ($LASTEXITCODE -ne 0) { throw 'Could not stage the test fixture.' }
    'working fixture' | Set-Content (Join-Path $fixture 'tracked.txt')
    'ignored.txt' | Add-Content (Join-Path $fixture '.git/info/exclude')
    'excluded fixture' | Set-Content (Join-Path $fixture 'ignored.txt')
    $indexBefore = (Get-FileHash (Join-Path $fixture '.git/index')).Hash
    $expectWorkingTree = $true
    & (Join-Path $sources 'Build-ReleaseBinary.ps1') -AllowDirty
    $localProof = Get-Content -Raw -LiteralPath "$candidate.build.json" | ConvertFrom-Json
    if (!$localProof.working_tree -or $localProof.version -ne '1.2.4-dev' -or
        $localProof.source_tree -notmatch '^[0-9a-f]{40}$' -or $localProof.commit -ne $revision -or
        (Get-FileHash (Join-Path $fixture '.git/index')).Hash -ne $indexBefore) {
        throw 'Working-tree provenance, version, or real index is incorrect.'
    }
    foreach ($arguments in @(@{}, @{ AllowDirty = $true; ReleaseVersion = '1.2.3' })) {
        $blocked = $false
        try { & (Join-Path $sources 'Build-ReleaseBinary.ps1') @arguments } catch { $blocked = $true }
        if (!$blocked) { throw 'A strict or tagged build accepted modified working files.' }
    }
    Write-Host 'Pinned release and local working-tree provenance tests passed.'
} finally {
    $env:CARGO_TARGET_DIR = $oldTarget
    Remove-Item -LiteralPath $fixture -Recurse -Force
}
