[CmdletBinding()]
param(
    [ValidateRange(1,64)][int]$Jobs = 1,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')][string]$Version
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$output = Join-Path $root '.local\qa-build'
$target = 'x86_64-pc-windows-msvc'
$previousNotices = $env:ATOM_QA_NOTICES_PATH
$previousFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
$previousVersion = $env:ATOM_BUILD_VERSION

Push-Location $root
try {
    New-Item -ItemType Directory -Path $output -Force | Out-Null
    $env:ATOM_QA_NOTICES_PATH = Join-Path $output 'notices.txt'
    & python scripts/qa_notices.py $env:ATOM_QA_NOTICES_PATH
    if ($LASTEXITCODE -ne 0) { throw 'QA notice generation failed.' }

    & scripts/Test.ps1 -Jobs $Jobs
    & cargo clippy --locked --features qa-distribution --bin ATomImageViewer -j $Jobs -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw 'QA Clippy failed.' }

    # QA is an independent distribution. Keep its executable outside the standard release and installer paths.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    $env:ATOM_BUILD_VERSION = if ($Version) { $Version } else { $null }
    $cargoOutput = Join-Path $output 'cargo'
    & cargo build --release --locked --features qa-distribution --target $target --target-dir $cargoOutput --bin ATomImageViewer -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw 'QA release build failed.' }
    $built = Join-Path $cargoOutput "$target\release\ATomImageViewer.exe"
    & python scripts/verify_static_crt.py $built
    if ($LASTEXITCODE -ne 0) { throw 'QA executable failed static CRT validation.' }
    $info = (Get-Item -LiteralPath $built).VersionInfo
    if ($info.ProductName -ne 'ATom Image Viewer' -or ($Version -and $info.ProductVersion -ne $Version)) {
        throw 'Unexpected product name or version.'
    }
    $exe = Join-Path $output 'ATomImageViewer.exe'
    Copy-Item -LiteralPath $built -Destination $exe -Force
    $hash = Get-FileHash -LiteralPath $exe
    if ($hash.Hash -ne (Get-FileHash -LiteralPath $built).Hash) { throw 'QA copy hash mismatch.' }
    $hash
} finally {
    $env:ATOM_QA_NOTICES_PATH = $previousNotices
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $previousFlags
    $env:ATOM_BUILD_VERSION = $previousVersion
    Pop-Location
}
