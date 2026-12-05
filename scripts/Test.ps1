[CmdletBinding()]
param([ValidateRange(1, 64)][int]$Jobs = 1)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Checked {
    param([string]$Command, [string[]]$Arguments)
    Write-Host ("Checking: " + $Command + ' ' + ($Arguments -join ' '))
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Command failed ($LASTEXITCODE)." }
}

Push-Location $root
try {
    Invoke-Checked -Command python -Arguments @('scripts/check_markdown_links.py')
    Invoke-Checked -Command cargo -Arguments @('fmt', '--all', '--', '--check')
    Invoke-Checked -Command cargo -Arguments @('clippy', '--locked', '--all-targets', '-j', "$Jobs", '--', '-D', 'warnings')
    Invoke-Checked -Command cargo -Arguments @('test', '--locked', '--all-targets', '-j', "$Jobs")
    foreach ($test in @('pipeline.Tests.ps1', 'release-script.Tests.ps1', 'release-provenance.Tests.ps1', 'startup-summary.Tests.ps1', 'photo-companion-migration.Tests.ps1')) {
        & (Join-Path $root "tests\$test")
    }
    foreach ($test in @('backend-summary.py', 'startup-cold.py', 'startup-phases.py')) {
        Invoke-Checked -Command python -Arguments @((Join-Path $root "tests\$test"))
    }
    Invoke-Checked -Command python -Arguments @('-m', 'unittest', 'discover', '-s', 'scripts/startup-bench', '-p', 'test_*.py')
    Write-Host 'All quality checks and automated tests passed. Native GUI and performance measurements are separate.'
} finally { Pop-Location }
