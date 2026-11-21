param([Parameter(Mandatory)][string]$ProjectRoot)

$ErrorActionPreference = 'Stop'
$baseLine = Select-String -LiteralPath (Join-Path $ProjectRoot 'Cargo.toml') -Pattern '^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"' | Select-Object -First 1
if (!$baseLine) { throw 'Missing production version baseline in Cargo.toml.' }
$base = [Version]$baseLine.Matches[0].Groups[1].Value
$gitDir = (& git -C $ProjectRoot rev-parse --path-format=absolute --git-common-dir | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or ![IO.Directory]::Exists($gitDir)) { throw 'Cannot locate shared production version state.' }
$state = Join-Path $gitDir "atomviewer-production-$($base.Major).$($base.Minor).txt"
$deadline = [DateTime]::UtcNow.AddSeconds(10)
while ($true) {
    try {
        $lock = [IO.File]::Open("$state.lock", 'OpenOrCreate', 'ReadWrite', 'None')
        break
    } catch {
        $code = $_.Exception.GetBaseException().HResult -band 0xffff
        if ($code -notin 32, 33 -or [DateTime]::UtcNow -ge $deadline) { throw }
        Start-Sleep -Milliseconds 50
    }
}
try {
    $previous = $base.Build
    if ([IO.File]::Exists($state)) {
        $stored = [IO.File]::ReadAllText($state).Trim()
        if ($stored -notmatch '^[0-9]{1,5}$') { throw 'Invalid production version state.' }
        $previous = [Math]::Max($previous, [int]$stored)
    }
    $next = $previous + 1
    if ($next -gt [UInt16]::MaxValue) { throw 'Production patch version exceeds Windows resource limits.' }
    $temporary = "$state.next"
    [IO.File]::WriteAllText($temporary, "$next")
    [IO.File]::Move($temporary, $state, $true)
    "$($base.Major).$($base.Minor).$next"
} finally {
    $lock.Dispose()
}
