$ErrorActionPreference = 'Stop'
$base = Join-Path ([IO.Path]::GetTempPath()) ('atom-pipeline-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path (Join-Path $base 'scripts'), (Join-Path $base 'tests') -Force | Out-Null
try {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\scripts\Test.ps1') -Destination (Join-Path $base 'scripts\Test.ps1')
    foreach ($name in @('pipeline.Tests.ps1', 'release-script.Tests.ps1', 'release-provenance.Tests.ps1', 'startup-summary.Tests.ps1', 'photo-companion-migration.Tests.ps1')) {
        '# Offline fixture: do not invoke real tests recursively.' | Set-Content (Join-Path $base "tests\$name")
    }
    # Function mocks do not compile Rust, run Python, install, or start a viewer.
    function cargo {
        $global:atomPipelineTestCalls.Add(('cargo ' + ($args -join ' ')))
        $global:LASTEXITCODE = 0
        if ($args[0] -eq $global:atomPipelineFailCommand) { $global:LASTEXITCODE = 17 }
    }
    function python {
        $global:atomPipelineTestCalls.Add(('python ' + ($args -join ' ')))
        $global:LASTEXITCODE = 0
        if ($args[0] -eq $global:atomPipelineFailCommand) { $global:LASTEXITCODE = 17 }
    }
    foreach ($failure in @('', 'scripts/check_markdown_links.py', 'fmt', 'clippy', 'test')) {
        $global:atomPipelineFailCommand = $failure
        $global:atomPipelineTestCalls = New-Object 'System.Collections.Generic.List[string]'
        $failed = $false
        try { & (Join-Path $base 'scripts\Test.ps1') -Jobs 2 } catch {
            if ($_.Exception.Message -notlike '*failed (17)*') { throw }
            $failed = $true
        }
        if ($failed -ne ($failure -ne '')) { throw "Incorrect pipeline outcome for $failure" }
        $expectedCount = switch ($failure) {
            'scripts/check_markdown_links.py' { 1 }
            'fmt' { 2 }
            'clippy' { 3 }
            'test' { 4 }
            default { 8 }
        }
        if ($global:atomPipelineTestCalls.Count -ne $expectedCount) { throw "Pipeline continued after failure: $failure" }
        if ($global:atomPipelineTestCalls[0] -ne 'python scripts/check_markdown_links.py') { throw 'Documentation check missing' }
        if ($expectedCount -ge 2 -and $global:atomPipelineTestCalls[1] -ne 'cargo fmt --all -- --check') { throw 'Formatter arguments missing' }
        if ($expectedCount -ge 3 -and $global:atomPipelineTestCalls[2] -ne 'cargo clippy --locked --all-targets -j 2 -- -D warnings') { throw 'Strict Clippy arguments missing' }
    }
    Write-Host 'Quality pipeline success and fail-fast checks passed.'
} finally {
    if ([IO.Path]::GetDirectoryName($base) -ne [IO.Path]::GetTempPath().TrimEnd('\') -or [IO.Path]::GetFileName($base) -notlike 'atom-pipeline-*') { throw 'Invalid fixture cleanup path' }
    Remove-Item -LiteralPath $base -Recurse -Force
}
