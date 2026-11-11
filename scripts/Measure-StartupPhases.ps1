[CmdletBinding()]
param(
    [ValidateSet('Pilot','Measure')][string]$Mode='Pilot',
    [ValidateRange(1,30)][int]$Runs=10,
    [switch]$QuietMachine,
    [switch]$PilotVerified,
    [ValidateSet('PhaseBaseline','RequestFix')][string]$Comparison='PhaseBaseline',
    [int]$Seed=71126
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$bench=Join-Path $root '.local/startup-bench'
Add-Type -Path (Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs') -ReferencedAssemblies System.Drawing,System.Windows.Forms
if(Get-Process ATomImageViewer -ErrorAction SilentlyContinue){throw 'Close the existing viewer before benchmarking; it was not touched.'}
if($Mode -eq 'Measure' -and (!$QuietMachine -or !$PilotVerified)){throw 'Measure requires -QuietMachine -PilotVerified.'}
$cpu=@(1..3 | ForEach-Object {
    (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
    Start-Sleep -Seconds 1
}) | Measure-Object -Average
if($Mode -eq 'Measure' -and $cpu.Average -gt 10){throw "CPU preflight exceeds 10%: $($cpu.Average)"}
$apps=@(
    [pscustomobject]@{name='production_control';exe=(Join-Path $bench 'optimized/ATomImageViewer.exe');trace=$false},
    [pscustomobject]@{name='production_current';exe=(Join-Path $bench 'phase-production/ATomImageViewer.exe');trace=$false},
    [pscustomobject]@{name='profiled_off';exe=(Join-Path $bench 'profiled/ATomImageViewer.exe');trace=$false},
    [pscustomobject]@{name='profiled_on';exe=(Join-Path $bench 'profiled/ATomImageViewer.exe');trace=$true}
)
if($Comparison -eq 'RequestFix'){
    $apps=@(
        [pscustomobject]@{name='before_production';exe=(Join-Path $bench 'phase-production/ATomImageViewer.exe');trace=$false;bindings=''},
        [pscustomobject]@{name='after_production';exe=(Join-Path $bench 'request-fixed-production/ATomImageViewer.exe');trace=$false;bindings=''},
        [pscustomobject]@{name='before_profiled';exe=(Join-Path $bench 'profiled/ATomImageViewer.exe');trace=$true;bindings=''},
        [pscustomobject]@{name='dedup_original_heap';exe=(Join-Path $bench 'request-fixed-profiled/ATomImageViewer.exe');trace=$true;bindings='1000000'},
        [pscustomobject]@{name='dedup_small_heap';exe=(Join-Path $bench 'request-fixed-profiled/ATomImageViewer.exe');trace=$true;bindings='4096'}
    )
}
foreach($app in $apps){
    if(!(Test-Path $app.exe)){throw "Missing $($app.exe)"}
    $config=Join-Path $bench "profiles/phases-$($app.name)"
    New-Item -ItemType Directory -Force $config | Out-Null
    '{"fullscreen":true,"animate_opening":false,"reduce_motion":true}' | Set-Content -Encoding ASCII (Join-Path $config 'settings.json')
    $app | Add-Member config $config
    $app | Add-Member sha256 (Get-FileHash $app.exe).Hash
}
$runId='phases-'+(Get-Date -Format 'yyyyMMdd-HHmmss')
$output=Join-Path $bench "results/$runId"
New-Item -ItemType Directory -Force $output | Out-Null
$trials=New-Object System.Collections.Generic.List[object]
$random=New-Object Random($Seed)
$dpi=[StartupBench]::InitializeDpi()
$screen=[System.Windows.Forms.Screen]::PrimaryScreen
$metadata=[ordered]@{
    timestamp=(Get-Date).ToString('o'); mode=$Mode; runs=$Runs; seed=$Seed
    comparison=$Comparison
    cpu_preflight_average=$cpu.Average; dpi=$dpi
    monitor_width=$screen.Bounds.Width; monitor_height=$screen.Bounds.Height
    refresh_hz=[StartupBench]::PrimaryRefresh(); qpc_frequency=[Diagnostics.Stopwatch]::Frequency
    os=[Environment]::OSVersion.VersionString
    cpu=(Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name)
    display_adapters=@(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion)
    animation=$false; cold=$false; cache='Uncontrolled OS cache; warmed repeated fresh processes'
    hold_after_photo_ms=350; apps=$apps; fixtures=@()
    git_commit=(& git -C $root rev-parse HEAD)
    source_files=@(foreach($file in @('Cargo.toml','Cargo.lock','src/main.rs','src/startup_profile.rs','src/media.rs','src/viewer.rs','src/gpu_options.rs','scripts/startup-bench/StartupBench.cs')){
        @{name=$file;sha256=(Get-FileHash (Join-Path $root $file)).Hash}
    })
}
foreach($file in @('fixture.jpg','fixture.png')){
    $metadata.fixtures+=@{name=$file;sha256=(Get-FileHash (Join-Path $bench "fixtures/$file")).Hash}
}
function Save-Results {
    [ordered]@{metadata=$metadata;trials=$trials.ToArray()} | ConvertTo-Json -Depth 12 | Set-Content -Encoding UTF8 (Join-Path $output 'results.json')
}
$rounds=if($Mode -eq 'Pilot'){@(1)}else{@(0..$Runs)}
try {
    foreach($round in $rounds){
        $plan=@(foreach($app in $apps){foreach($file in @('fixture.jpg','fixture.png')){
            [pscustomobject]@{app=$app;file=$file;sort=$random.Next()}
        }}) | Sort-Object sort
        foreach($item in $plan){
            $app=$item.app
            $tracePath=if($app.trace){Join-Path $output "$($app.name)-$round-$($item.file).trace.json"}else{''}
            $image=Join-Path $bench "fixtures/$($item.file)"
            $metrics=Join-Path $output "$($app.name)-$round-$($item.file).metrics.json"
            $previousBudget=[Environment]::GetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_DX12_BINDINGS')
            try {
                [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_DX12_BINDINGS',$app.bindings)
                $result=[StartupBench]::RunProfileTrial($app.exe,('"'+$image+'"'),$app.config,$metrics,$tracePath,350)
            } finally {
                [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_DX12_BINDINGS',$previousBudget)
            }
            $trial=[pscustomobject]@{app=$app.name;file=$item.file;round=$round;warmup=($round -eq 0);result=$result;trace=$(if($tracePath){[IO.Path]::GetFileName($tracePath)}else{$null})}
            $trials.Add($trial)
            Save-Results
            Write-Host "$($app.name) $($item.file) round $round : $($result.status) $($result.readyEndMs) ms"
            if($result.status -ne 'valid'){throw "Invalid trial: $($result.status) $($result.error)"}
            if($tracePath){
                $trace=Get-Content -Raw $tracePath | ConvertFrom-Json
                if($trace.pid -ne $result.processId -or $trace.qpc_frequency -ne $result.qpcFrequency -or !$trace.framework_scopes_enabled -or $trace.dropped_count -ne 0){throw 'Invalid trace provenance or truncated trace.'}
                foreach($name in @('main_entry','creation_context_ready','first_photo_paint_enqueued')){
                    if(!($trace.events | Where-Object name -eq $name)){throw "Missing marker $name"}
                }
            }
        }
    }
} finally {
    $metadata['artifacts_unchanged']=$true
    foreach($app in $apps){if((Get-FileHash $app.exe).Hash -ne $app.sha256){$metadata.artifacts_unchanged=$false}}
    Save-Results
    Write-Host "Results: $output"
}
if(!$metadata.artifacts_unchanged){throw 'Executable changed during measurement.'}
