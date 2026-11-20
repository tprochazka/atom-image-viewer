[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)][string[]]$Root,
    [switch]$Apply,
    [switch]$TopLevelOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# This migration ships with the source tree. Read the application's namespace
# instead of maintaining another value that can drift.
$identitySource = Join-Path (Split-Path -Parent $PSScriptRoot) 'src\identity.rs'
$identity = [regex]::Match([IO.File]::ReadAllText($identitySource), 'PHOTO_FILE_NAMESPACE: &str = "([a-z][a-z0-9-]+)";')
if (!$identity.Success) { throw 'Photo file namespace is missing from src/identity.rs.' }
$namespace = $identity.Groups[1].Value
$previousIndexes = @(".$namespace.slideshow.sqlite", ".$namespace.sqlite", '.lumenview.sqlite')
$newIndex = ".${namespace}-slideshow.sqlite"
$legacySidecar = '.atomimage.json'
$reparse = [IO.FileAttributes]::ReparsePoint

function Test-OwnedCatalog([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $header = New-Object byte[] 72
        $read = 0
        while ($read -lt $header.Length) {
            $count = $stream.Read($header, $read, $header.Length - $read)
            if ($count -eq 0) { return $false }
            $read += $count
        }
        # SQLite stores user_version and application_id as big-endian words.
        return [Text.Encoding]::ASCII.GetString($header, 0, 16) -ceq "SQLite format 3`0" -and
            [BitConverter]::ToString($header, 60, 4) -eq '00-00-00-01' -and
            [BitConverter]::ToString($header, 68, 4) -eq '4C-56-43-41'
    } finally {
        $stream.Dispose()
    }
}

function Test-OwnedSidecar([IO.FileInfo]$File) {
    if ($File.Length -gt 65536) { return $false }
    try {
        $edit = [IO.File]::ReadAllText($File.FullName) | ConvertFrom-Json
        return $null -ne $edit -and $edit.PSObject.Properties['app'] -and
            $edit.app -ceq 'ATomImageViewer' -and $edit.PSObject.Properties['version'] -and
            $edit.version -eq 1 -and $edit.PSObject.Properties['source_identity'] -and
            $edit.PSObject.Properties['crop']
    } catch [ArgumentException] {
        return $false
    } catch [System.Management.Automation.RuntimeException] {
        if ($_.FullyQualifiedErrorId -like '*ConvertFromJson*' -or $_.FullyQualifiedErrorId -like '*Json*') {
            return $false
        }
        throw
    }
}

foreach ($path in $Root) {
    $folder = Get-Item -LiteralPath $path -Force
    if (!$folder.PSIsContainer -or ($folder.Attributes -band $reparse)) {
        throw "Migration root must be a regular directory: $path"
    }
    $summary = [ordered]@{
        Root = $folder.FullName; Mode = $(if ($Apply) { 'Apply' } else { 'Preview' })
        Directories = 0; Indexes = 0; Sidecars = 0; Renamed = 0
        Conflicts = 0; Unrecognized = 0; SkippedLinks = 0; Errors = 0
    }
    $queue = New-Object 'System.Collections.Generic.Stack[string]'
    $queue.Push($folder.FullName)
    while ($queue.Count -gt 0) {
        $directory = $queue.Pop()
        $summary.Directories++
        try {
            $items = Get-ChildItem -LiteralPath $directory -Force
        } catch {
            $summary.Errors++
            Write-Warning "Cannot list a directory: $($_.Exception.Message)"
            continue
        }
        foreach ($item in $items) {
            if ($item.Attributes -band $reparse) {
                $summary.SkippedLinks++
                continue
            }
            if ($item.PSIsContainer) {
                if (!$TopLevelOnly) { $queue.Push($item.FullName) }
                continue
            }
            $catalogPriority = [Array]::IndexOf($previousIndexes, $item.Name.ToLowerInvariant())
            $catalog = $catalogPriority -ge 0
            if ($catalog) {
                $name = $newIndex
            } elseif ($item.Name.EndsWith($legacySidecar, [StringComparison]::OrdinalIgnoreCase)) {
                $name = $item.Name.Substring(0, $item.Name.Length - $legacySidecar.Length) + ".$namespace.json"
            } else {
                # Recovery journals refer to pending files by path. In-progress
                # backups and temporary databases belong to the original operation.
                continue
            }
            try {
                if ($catalog) {
                    $owned = Test-OwnedCatalog $item.FullName
                } else {
                    $owned = Test-OwnedSidecar $item
                }
                if (!$owned) {
                    $summary.Unrecognized++
                    continue
                }
                $target = Join-Path $directory $name
                # SQLite journal files travel with their original database
                # name. A database with such files needs recovery first.
                if ($catalog -and (
                    (Test-Path -LiteralPath "$($item.FullName)-journal") -or
                    (Test-Path -LiteralPath "$($item.FullName)-wal") -or
                    (Test-Path -LiteralPath "$($item.FullName)-shm")
                )) {
                    $summary.Conflicts++
                    continue
                }
                $higherPriorityExists = $false
                for ($i = 0; $i -lt $catalogPriority; $i++) {
                    if (Test-Path -LiteralPath (Join-Path $directory $previousIndexes[$i])) {
                        $higherPriorityExists = $true
                        break
                    }
                }
                if ($higherPriorityExists) {
                    # Match the application's choice if several old names coexist.
                    $summary.Conflicts++
                    continue
                }
                if (Test-Path -LiteralPath $target) {
                    $summary.Conflicts++
                    continue
                }
                if ($catalog) { $summary.Indexes++ } else { $summary.Sidecars++ }
                if ($Apply -and $PSCmdlet.ShouldProcess($item.FullName, "Rename to $name")) {
                    # File.Move without overwrite also protects against a
                    # destination that appears after the existence check.
                    [IO.File]::Move($item.FullName, $target)
                    $summary.Renamed++
                }
            } catch {
                $summary.Errors++
                Write-Warning "Cannot migrate a companion file: $($_.Exception.Message)"
            }
        }
    }
    [PSCustomObject]$summary
}
