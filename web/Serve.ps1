[CmdletBinding()]
param([ValidateRange(1, 65535)][int]$Port = 8781)
$ErrorActionPreference = 'Stop'
& python (Join-Path $PSScriptRoot 'serve.py') --port $Port
if ($LASTEXITCODE -ne 0) { throw "Website server exited with code $LASTEXITCODE" }
