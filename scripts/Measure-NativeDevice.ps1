[CmdletBinding()]
param([ValidateRange(1,30)][int]$Runs=10,[switch]$QuietMachine)
$ErrorActionPreference='Stop'
if(!$QuietMachine){throw 'Run on an idle machine with -QuietMachine.'}
$root=Split-Path -Parent $PSScriptRoot
$probe=Join-Path $root '.local/startup-bench/d3d_device_probe.exe'
if(!(Test-Path $probe)){throw 'Build scripts/startup-bench/d3d_device_probe.rs with rustc first.'}
$samples=@(1..3 | ForEach-Object {
    (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
    Start-Sleep -Seconds 1
})
$cpu=($samples | Measure-Object -Average).Average
if($cpu -gt 10){throw "CPU preflight exceeds 10%: $cpu"}
$before=(Get-FileHash $probe).Hash
$trials=@()
$random=New-Object Random(1126)
foreach($round in 0..$Runs){
    $plan=@('d3d12','d3d11') | Sort-Object { $random.Next() }
    foreach($api in $plan){
        $text=& $probe $api
        if($LASTEXITCODE -ne 0){throw "Native probe failed: $api"}
        $result=$text | ConvertFrom-Json
        $trials+=@{round=$round;warmup=($round -eq 0);result=$result}
    }
}
if((Get-FileHash $probe).Hash -ne $before){throw 'Probe changed during measurement.'}
function Median($values){
    $sorted=@($values | Sort-Object)
    $middle=[int][Math]::Floor($sorted.Count/2)
    if($sorted.Count % 2){return $sorted[$middle]}
    return ($sorted[$middle-1]+$sorted[$middle])/2
}
$summary=@(foreach($api in @('d3d12','d3d11')){
    $selected=@($trials | Where-Object {!$_.warmup -and $_.result.api -eq $api})
    @{api=$api;n=$selected.Count;library_median_ms=(Median @($selected | ForEach-Object {$_.result.load_library_ms}));first_device_median_ms=(Median @($selected | ForEach-Object {$_.result.first_device_ms}));held_device_second_call_median_ms=(Median @($selected | ForEach-Object {$_.result.second_device_while_first_alive_ms}));all_second_calls_same_pointer=(@($selected | Where-Object {!$_.result.same_interface_pointer}).Count -eq 0)}
})
$output=Join-Path $root '.benchmarks/native-d3d-device-2026-11-11.json'
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $output) | Out-Null
[ordered]@{
    timestamp=(Get-Date).ToString('o');cpu_preflight_average=$cpu
    probe_sha256=$before;probe_source_sha256=(Get-FileHash (Join-Path $root 'scripts/startup-bench/d3d_device_probe.rs')).Hash
    display_adapters=@(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion)
    cache='Fresh process per trial; uncontrolled warmed OS cache; no system cache changes'
    method='Direct native API; default hardware adapter; feature level11_0; no debug flag; no window/renderer/shader creation. Second call while first device is still alive. API timings exclude process launch and include native driver initialization inside the call.'
    summary=$summary;trials=$trials
} | ConvertTo-Json -Depth 7 | Set-Content -Encoding UTF8 $output
$summary | ConvertTo-Json
Write-Host "Results: $output"
