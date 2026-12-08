[CmdletBinding()]
param([switch]$PassThru)
$ErrorActionPreference = 'Stop'
$arguments = @((Join-Path $PSScriptRoot 'build_codec_bundle.py'), '--target', 'x86_64-pc-windows-msvc')
if ($PassThru) { $arguments += '--json' }
$result = & python @arguments
if ($LASTEXITCODE -ne 0) { throw "Could not build the optional Windows codec bundle ($LASTEXITCODE)." }
if ($PassThru) { $result | ConvertFrom-Json } else { $result }
