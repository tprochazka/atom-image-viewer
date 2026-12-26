[CmdletBinding()]
param(
    [ValidateRange(1,64)][int]$Jobs = 1,
    [switch]$AllowDirty,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[1-9][0-9]*)?$')][string]$ReleaseVersion
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$revision = (& git -C $root rev-parse HEAD | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $revision -notmatch '^[0-9a-fA-F]{40}$') { throw 'Cannot determine the build commit.' }
if ($AllowDirty -and $ReleaseVersion) { throw '-AllowDirty cannot build a tagged release.' }
$sourceRef = $revision
if ($AllowDirty) {
    . (Join-Path $PSScriptRoot 'Get-WorkingTreeSnapshot.ps1')
    $sourceRef = Get-WorkingTreeSnapshot -Root $root -Revision $revision
} else {
    & git -C $root diff --quiet HEAD --
    if ($LASTEXITCODE -ne 0) { throw 'Commit tracked source changes or use -AllowDirty for a local build.' }
}
$target = 'x86_64-pc-windows-msvc'
$previousFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
$previousTarget = $env:CARGO_TARGET_DIR
$previousEpoch = $env:SOURCE_DATE_EPOCH
$previousVersion = $env:ATOM_BUILD_VERSION
$targetRoot = if (!$previousTarget) { Join-Path $root 'target' } elseif ([IO.Path]::IsPathRooted($previousTarget)) {
    [IO.Path]::GetFullPath($previousTarget)
} else { [IO.Path]::GetFullPath((Join-Path $root $previousTarget)) }
$tempRoot = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) '.'))
$stageName = 'atomviewer-source-' + [Guid]::NewGuid().ToString('N')
$stage = [IO.Path]::GetFullPath((Join-Path $tempRoot $stageName))
if ((Split-Path -Leaf $stage) -ne $stageName -or [IO.Path]::GetDirectoryName($stage) -ne $tempRoot) {
    throw 'Invalid release source staging path.'
}
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    # Cargo uses an archive of the selected source tree, isolated from editor
    # writes during compilation. Only development snapshots include untracked files.
    $archive = Join-Path $stage 'source.zip'
    & git -C $root archive --format=zip ("--output=$archive") $sourceRef
    if ($LASTEXITCODE -ne 0) { throw 'Release source archive failed.' }
    $sourceDigest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    $source = Join-Path $stage 'source'
    Expand-Archive -LiteralPath $archive -DestinationPath $source
    $identity = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $source 'app-identity.json') | ConvertFrom-Json
    if (-not $previousEpoch) { $env:SOURCE_DATE_EPOCH = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds().ToString() }
    # Target-specific flags leave build scripts and proc macros on the host CRT.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    $env:CARGO_TARGET_DIR = $targetRoot
    $env:ATOM_BUILD_VERSION = if ($ReleaseVersion) {
        $ReleaseVersion
    } else {
        $resolver = Join-Path $stage 'resolve-build-version.exe'
        & rustc --edition 2024 (Join-Path $source 'scripts\resolve_build_version.rs') -o $resolver
        if ($LASTEXITCODE -ne 0) { throw 'Could not compile the build version resolver.' }
        $versionArgs = @($root)
        if ($AllowDirty) { $versionArgs += @('--development', (Join-Path $source 'Cargo.toml')) }
        $resolvedVersion = (& $resolver @versionArgs | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or !$resolvedVersion) { throw 'Could not resolve the build version.' }
        $resolvedVersion
    }
    Write-Host "Build version $env:ATOM_BUILD_VERSION"
    Push-Location $source
    try {
        & cargo build --release --locked --target $target --bin $identity.cargo_binary -j $Jobs
        if ($LASTEXITCODE -ne 0) { throw "Release build failed ($LASTEXITCODE)." }
        $built = Join-Path $targetRoot "$target\release\$($identity.executable_name)"
        & python (Join-Path $source 'scripts\verify_static_crt.py') $built
        if ($LASTEXITCODE -ne 0) { throw 'Built executable failed static CRT import validation.' }
        $canonical = Join-Path $root "target\release\$($identity.executable_name)"
        New-Item -ItemType Directory -Path (Split-Path $canonical) -Force | Out-Null
        Copy-Item -LiteralPath $built -Destination $canonical -Force
        if ((Get-FileHash $built).Hash -ne (Get-FileHash $canonical).Hash) { throw 'Release staging hash mismatch.' }
        # Later packaging, including SkipBuild, must prove that the candidate
        # still matches the commit that Cargo compiled.
        $current = (& git -C $root rev-parse HEAD | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or $current -ne $revision) { throw 'The source commit changed during the build.' }
        if (!$AllowDirty) {
            & git -C $root diff --quiet HEAD --
            if ($LASTEXITCODE -ne 0) { throw 'Tracked source changes appeared during the build.' }
        }
        @{ commit = $revision; working_tree = [bool]$AllowDirty; source_tree = $sourceRef; version = $env:ATOM_BUILD_VERSION; exe_sha256 = (Get-FileHash -LiteralPath $canonical).Hash; source_archive_sha256 = $sourceDigest } |
            ConvertTo-Json | Set-Content -LiteralPath "$canonical.build.json" -Encoding UTF8
    } finally { Pop-Location }
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $previousFlags
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:SOURCE_DATE_EPOCH = $previousEpoch
    $env:ATOM_BUILD_VERSION = $previousVersion
    Remove-Item -LiteralPath $stage -Recurse -Force
}
