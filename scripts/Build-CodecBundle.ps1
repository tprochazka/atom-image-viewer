[CmdletBinding()]
param([switch]$PassThru)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root 'codecs/Cargo.toml'
$target = Join-Path $root 'target/optional-codecs'
$destination = Join-Path $root 'dist/optional-codecs/codecs'
$bundleRoot = Split-Path -Parent $destination
New-Item -ItemType Directory -Force -Path $destination | Out-Null
$builtModules = @()
foreach ($codec in @('tga', 'pnm', 'jxl', 'heif', 'svg', 'jp2')) {
    $envName = 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS'
    $previousFlags = [Environment]::GetEnvironmentVariable($envName)
    try {
        [Environment]::SetEnvironmentVariable($envName, '-C target-feature=+crt-static')
        & cargo build --locked --release --manifest-path $manifest --target-dir $target --target x86_64-pc-windows-msvc --features $codec
        if ($LASTEXITCODE -ne 0) { throw "Could not build optional codec $codec." }
    } finally { [Environment]::SetEnvironmentVariable($envName, $previousFlags) }
    $dll = Join-Path $target 'x86_64-pc-windows-msvc/release/atomcodec.dll'
    $module = Join-Path $destination "aiv_codec_$codec.dll"
    Copy-Item -LiteralPath $dll -Destination $module -Force
    $builtModules += $module
    $previousName = Join-Path $destination "atomcodec_$codec.dll"
    if (Test-Path -LiteralPath $previousName -PathType Leaf) {
        Remove-Item -LiteralPath $previousName -Force
    }
}
$docs = @('LICENSE', 'THIRD_PARTY_NOTICES.md', 'codecs/README.md') | ForEach-Object { Join-Path $root $_ }
Copy-Item -LiteralPath $docs -Destination $bundleRoot -Force
$metadata = & cargo metadata --locked --format-version 1 --manifest-path $manifest --features jxl,heif,svg,jp2 --filter-platform x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Could not enumerate optional codec dependencies.' }
$licenses = Join-Path $bundleRoot 'codec-dependency-licenses'
New-Item -ItemType Directory -Force -Path $licenses | Out-Null
$dependencies = ($metadata | ConvertFrom-Json).packages
$dependencyLicenses = foreach ($dependency in $dependencies) {
    if ($dependency.source -notlike 'registry+*') { continue }
    $sources = @(Get-ChildItem -LiteralPath (Split-Path -Parent $dependency.manifest_path) -File |
        Where-Object { $_.Name -match '^(LICENSE|COPYING|NOTICE)([._-]|$)' })
    if ($sources.Count -eq 0 -and $dependency.name -eq 'alloc-stdlib' -and $dependency.version -eq '0.2.4') {
        # This subcrate's archive omits the repository's shared BSD license.
        # The sibling alloc-no-stdlib crate ships the same upstream text.
        $sibling = $dependencies | Where-Object { $_.name -eq 'alloc-no-stdlib' -and $_.repository -eq $dependency.repository }
        $sources = @(Get-Item -LiteralPath (Join-Path (Split-Path -Parent $sibling.manifest_path) 'LICENSE'))
    }
    if ($sources.Count -eq 0) { throw "License files are missing for $($dependency.name)." }
    $folder = Join-Path $licenses "$($dependency.name)-$($dependency.version)"
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    foreach ($source in $sources) { Copy-Item -LiteralPath $source.FullName -Destination $folder -Force }
    "$($dependency.name) $($dependency.version) | $($dependency.license) | $($dependency.repository)"
}
$dependencyLicenses | Set-Content -LiteralPath (Join-Path $licenses 'dependencies.txt') -Encoding utf8
$archiveFiles = @($destination, (Join-Path $bundleRoot 'README.md'), (Join-Path $bundleRoot 'LICENSE'),
    (Join-Path $bundleRoot 'THIRD_PARTY_NOTICES.md'), $licenses)
$archive = Join-Path $root 'dist/ATomImageViewer-codecs-win-x64.zip'
Compress-Archive -LiteralPath $archiveFiles -DestinationPath $archive -Force
if ($PassThru) {
    [pscustomobject]@{ Archive = $archive; Modules = $builtModules }
} else {
    Write-Output $archive
}
