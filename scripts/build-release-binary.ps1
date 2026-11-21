[CmdletBinding()]
param([ValidateRange(1,64)][int]$Jobs = 1)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$revision = (& git -C $root rev-parse HEAD | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $revision -notmatch '^[0-9a-fA-F]{40}$') { throw 'Cannot determine the build commit.' }
& git -C $root diff --quiet HEAD --
if ($LASTEXITCODE -ne 0) { throw 'Commit tracked source changes before building a release.' }
$identity = Get-Content -Raw -Encoding UTF8 (Join-Path $root 'app-identity.json') | ConvertFrom-Json
$target = 'x86_64-pc-windows-msvc'
$previous = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
$previousEpoch = $env:SOURCE_DATE_EPOCH
try {
    if (-not $previousEpoch) { $env:SOURCE_DATE_EPOCH = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds().ToString() }
    # Target-specific flags leave build scripts and proc macros on the host CRT.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    Push-Location $root
    try {
        & cargo build --release --locked --target $target --bin $identity.cargo_binary -j $Jobs
        if ($LASTEXITCODE -ne 0) { throw "Release build failed ($LASTEXITCODE)." }
        $targetRoot = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
        $built = Join-Path $targetRoot "$target\release\$($identity.executable_name)"
        & python (Join-Path $PSScriptRoot 'verify_static_crt.py') $built
        if ($LASTEXITCODE -ne 0) { throw 'Built executable failed static CRT import validation.' }
        $canonical = Join-Path $root "target\release\$($identity.executable_name)"
        New-Item -ItemType Directory -Path (Split-Path $canonical) -Force | Out-Null
        Copy-Item -LiteralPath $built -Destination $canonical -Force
        if ((Get-FileHash $built).Hash -ne (Get-FileHash $canonical).Hash) { throw 'Release staging hash mismatch.' }
        # Later packaging, including SkipBuild, must prove that the candidate
        # still matches the commit that Cargo compiled.
        $current = (& git -C $root rev-parse HEAD | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or $current -ne $revision) { throw 'The source commit changed during the build.' }
        & git -C $root diff --quiet HEAD --
        if ($LASTEXITCODE -ne 0) { throw 'Tracked source changes appeared during the build.' }
        @{ commit = $revision; exe_sha256 = (Get-FileHash -LiteralPath $canonical).Hash } |
            ConvertTo-Json | Set-Content -LiteralPath "$canonical.build.json" -Encoding UTF8
    } finally { Pop-Location }
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $previous
    $env:SOURCE_DATE_EPOCH = $previousEpoch
}
