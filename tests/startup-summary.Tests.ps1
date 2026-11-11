$ErrorActionPreference = 'Stop'
$scriptPath = Join-Path $PSScriptRoot '..\scripts\Measure-Startup.ps1'
$tokens = $null
$parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count) { throw 'Benchmark script has syntax errors.' }
$stats = $ast.Find({ param($node)
    $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Stats'
}, $true)
if (-not $stats) { throw 'Summary function missing.' }
# Load only the statistics function: no fixtures, viewer processes, or capture.
& ([scriptblock]::Create('function script:Stats' + $stats.Extent.Text.Substring('function Stats'.Length)))
foreach ($case in @(
    @{ values=@(); median=$null; p95=$null },
    @{ values=@(100); median=100; p95=100 },
    @{ values=@(200,100); median=150; p95=200 },
    @{ values=@(200,100,101); median=101; p95=200 },
    @{ values=@(1..20); median=10.5; p95=19 }
)) {
    $actual = Stats $case.values
    if ($actual.median -ne $case.median -or $actual.p95 -ne $case.p95) {
        throw 'Median or nearest-rank p95 is incorrect.'
    }
}
Write-Host 'Offline median/p95 checks passed; no viewer launch or capture.'
