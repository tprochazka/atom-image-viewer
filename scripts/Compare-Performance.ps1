[CmdletBinding(DefaultParameterSetName='Single')]
param(
    [Parameter(Mandatory=$true, ParameterSetName='Single')][string]$ReportPath,
    [Parameter(Mandatory=$true, ParameterSetName='Pair')][string]$BaselineReport,
    [Parameter(Mandatory=$true, ParameterSetName='Pair')][string]$CandidateReport,
    [string]$OutputPath
)
if (!$OutputPath) {
    $OutputPath = Join-Path (Split-Path -Parent $PSScriptRoot) '.local/performance/latest-comparison.json'
    $outputParent = Split-Path -Parent $OutputPath
    if (!(Test-Path -LiteralPath $outputParent)) { New-Item -ItemType Directory -Force -Path $outputParent | Out-Null }
}
$arguments = @((Join-Path $PSScriptRoot 'startup-bench/compare_performance.py'))
if ($PSCmdlet.ParameterSetName -eq 'Single') { $arguments += @('--report-path', $ReportPath) }
else { $arguments += @('--baseline-report', $BaselineReport, '--candidate-report', $CandidateReport) }
if ($OutputPath) { $arguments += @('--output-path', $OutputPath) }
& python @arguments
exit $LASTEXITCODE
