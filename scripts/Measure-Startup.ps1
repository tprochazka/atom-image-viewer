[CmdletBinding()]
param(
[ValidateSet('Prepare','SelfTest','Pilot','Measure')][string]$Mode='Prepare',
[switch]$QuietMachine,
[switch]$PilotVerified,
[ValidateRange(1,100)][int]$Runs=10,
[ValidateRange(0,30)][int]$PilotHoldSeconds=0,
[int]$Seed=4711,
[string]$XnViewArguments='-ini "{ini}" "{image}"'
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$bench=Join-Path $root '.local/startup-bench'
$helper=Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs'
Add-Type -Path $helper -ReferencedAssemblies System.Drawing,System.Windows.Forms
if($Mode -eq 'SelfTest') {
    $fixtures=Join-Path $bench 'fixtures';
    if(!(Test-Path (Join-Path $fixtures 'fixture.png')) -or !(Test-Path (Join-Path $fixtures 'fixture.jpg'))) {
        [StartupBench]::Fixtures($fixtures)
    };
    [StartupBench]::SelfTest($fixtures);
    Write-Host 'Offline bitmap detector self-test passed; no desktop capture or viewer launch.';
    return
}
New-Item -ItemType Directory -Force $bench,(Join-Path $bench 'fixtures'),(Join-Path $bench 'profiles/baseline'),(Join-Path $bench 'profiles/optimized'),(Join-Path $bench 'profiles/xnview'),(Join-Path $bench 'results') | Out-Null
$fixtures=Join-Path $bench 'fixtures'
if(!(Test-Path (Join-Path $fixtures 'fixture.png')) -or !(Test-Path (Join-Path $fixtures 'fixture.jpg'))) {
    [StartupBench]::Fixtures($fixtures)
}
foreach($name in @('baseline','optimized')) {
    $config=Join-Path $bench "profiles/$name/settings.json"
    '{"fullscreen":true,"animate_opening":false,"reduce_motion":true}' | Set-Content -Encoding ASCII $config
}
$ini=Join-Path $bench 'profiles/xnview/xnview.ini'
# This file is wholly owned by the benchmark, never the user's XnView profile.
$xn=(Join-Path $bench 'profiles/xnview').Replace('\','/').TrimEnd('/') + '/';
$fixturePath=$fixtures.Replace('\','/').TrimEnd('/') + '/';
if(!(Test-Path -LiteralPath $ini)) {
    # Preserve settings validated in Pilot, including update timestamps and
    # the choice not to ask about saving a synthetic viewing session.
    @('[Start]','startInFull=1','startBrowser=false','updater=0','restoreLastFilename=false',"PathBrowser=$fixturePath","customPath=$fixturePath",'otherFlag=2',"otherFolder=$xn",'dbFlag=2',"dbFolder=$xn",'dbThumbFlag=2',"dbThumbFolder=$xn",'oneInstance=false','sessionSave=false') | Set-Content -Encoding ASCII $ini
}
if($Mode -eq 'Prepare') {
    $source=Join-Path $env:LOCALAPPDATA 'Programs/ATomSoft/ImageViewer';
    $dest=Join-Path $bench 'optimized';
    New-Item -ItemType Directory -Force $dest | Out-Null;
    foreach($f in @('ATomImageViewer.exe','vcruntime140.dll','deployment.json')) {
        if(!(Test-Path (Join-Path $source $f))) {
            throw "Stable installation missing $f; snapshot incomplete."
        };
        Copy-Item -LiteralPath (Join-Path $source $f) -Destination (Join-Path $dest $f) -Force
    }
}
$apps=@(
[pscustomobject]@{
    name='baseline';
    exe=(Join-Path $bench 'baseline/ATomImageViewer.exe');
    config=(Join-Path $bench 'profiles/baseline')
},
[pscustomobject]@{
    name='optimized';
    exe=(Join-Path $bench 'optimized/ATomImageViewer.exe');
    config=(Join-Path $bench 'profiles/optimized')
},
[pscustomobject]@{
    name='xnview';
    exe='C:\Program Files\XnViewMP\xnviewmp.exe';
    config=''
}
)
function Get-Snapshot {
    $snapshot=[ordered]@{
        apps=@($apps | ForEach-Object {
            [ordered]@{
                name=$_.name;
                exists=(Test-Path $_.exe);
                sha256=$(if(Test-Path $_.exe){
                    (Get-FileHash $_.exe -Algorithm SHA256).Hash
                }else{
                    $null
                });
                version=$(if(Test-Path $_.exe){
                    (Get-Item $_.exe).VersionInfo.FileVersion
                }else{
                    $null
                })
            }
        });
        fixtures=@('fixture.png','fixture.jpg' | ForEach-Object {
            [ordered]@{
                name=$_;
                sha256=(Get-FileHash (Join-Path $fixtures $_)).Hash
            }
        });
        packages=@(foreach($name in @('baseline','optimized')){
            foreach($f in @('vcruntime140.dll','deployment.json')){
                $path=Join-Path $bench "$name/$f";
                [ordered]@{
                    package=$name;
                    name=$f;
                    sha256=$(if(Test-Path $path){
                        (Get-FileHash $path).Hash
                    }else{
                        $null
                    });
                    manifest=$(if($f -eq 'deployment.json' -and (Test-Path $path)){
                        Get-Content -Raw $path | ConvertFrom-Json
                    }else{
                        $null
                    })
                }
            }
        })
    }
    return $snapshot
}
$preparation=[ordered]@{
    created=(Get-Date).ToString('o');
    cli_visual_verification=$false;
    xnview_arguments=$XnViewArguments;
    note='XnView flags and fullscreen appearance need a user-observed Pilot.';
    snapshot=(Get-Snapshot)
}
$preparation | ConvertTo-Json -Depth 10 | Set-Content -Encoding UTF8 (Join-Path $bench 'preparation.json')
if($Mode -eq 'Prepare'){
    Write-Host "Prepared synthetic fixtures and isolated profiles in $bench. No viewer launched; CLI and visual behavior unverified.";
    return
}
if($Mode -eq 'Measure' -and $PilotHoldSeconds -ne 0) {
    throw 'Measure requires -PilotHoldSeconds 0.'
}
if($Mode -eq 'Measure' -and (!$QuietMachine -or !$PilotVerified)){
    throw 'Measure requires -QuietMachine and -PilotVerified after observing Pilot.'
}
if($Mode -eq 'Measure') {
    $samples=@(1..3 | ForEach-Object {
        $x=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'";
        if($null -eq $x){
            throw 'CPU preflight unavailable.'
        };
        Start-Sleep -Seconds 1;
        [double]$x.PercentProcessorTime
    });
    $cpu=$samples | Measure-Object -Average;
    if($cpu.Average -gt 10){
        throw ('CPU preflight failed: {0:N1}% average exceeds 10%.' -f $cpu.Average)
    }
} else {
    $cpu=$null
}
foreach($app in $apps){
    if(!(Test-Path $app.exe)){
        throw "Missing executable for $($app.name)."
    };
    $base=[IO.Path]::GetFileNameWithoutExtension($app.exe);
    if(Get-Process -Name $base -ErrorAction SilentlyContinue){
        throw "A $base process is already running. Close it manually before starting; no existing process was touched."
    }
}
foreach($name in @('baseline','optimized')) {
    foreach($dependency in @('vcruntime140.dll','deployment.json')) {
        if(!(Test-Path (Join-Path $bench "$name/$dependency"))) {
            throw "$name snapshot is missing $dependency."
        }
    }
    $manifest=Get-Content -Raw (Join-Path $bench "$name/deployment.json") | ConvertFrom-Json
    $exeHash=(Get-FileHash (Join-Path $bench "$name/ATomImageViewer.exe")).Hash
    if($exeHash -ine $manifest.source_sha256) {
        throw "$name executable does not match its frozen deployment manifest. Run Prepare again."
    }
}
if($Mode -eq 'Measure' -and ((Get-FileHash $apps[0].exe).Hash -eq (Get-FileHash $apps[1].exe).Hash)) {
    throw 'Baseline and optimized executable hashes are identical; deploy the optimized build before comparing.'
}
if($Mode -eq 'Pilot' -and !$PSBoundParameters.ContainsKey('Runs')) {
    $Runs=1
}
$random=New-Object Random($Seed)
$files=@('fixture.png','fixture.jpg')
$trials=New-Object System.Collections.Generic.List[object]
$runId=Get-Date -Format 'yyyyMMdd-HHmmss'
$plan=New-Object System.Collections.Generic.List[object]
# Pilot observes its first launches; Measure has one warmup per application and file.
$rounds=if($Mode -eq 'Pilot') { @(1..$Runs) } else { @(0..$Runs) }
foreach($round in $rounds){
    $roundPlan=@(foreach($app in $apps){
        foreach($file in $files){
            [pscustomobject]@{
                app=$app;
                file=$file;
                warmup=($round -eq 0);
                phase=$(if($Mode -eq 'Pilot' -and $round -eq 1) { 'pilot_first_observed' } elseif($round -eq 0) { 'warmup' } else { 'repeated' });
                round=$round;
                sort=$random.Next()
            }
        }
    });
    foreach($item in ($roundPlan | Sort-Object sort)){
        $plan.Add($item)
    }
}
$dpi=[StartupBench]::InitializeDpi()
$screen=[System.Windows.Forms.Screen]::PrimaryScreen
$refresh=[StartupBench]::PrimaryRefresh()
$meta=[ordered]@{
    mode=$Mode;
    timestamp=(Get-Date).ToString('o');
    seed=$Seed;
    runs=$Runs;
    cache='new process; files read before trials, OS cache uncontrolled';
    cold=$false;
    pilot_hold_seconds=$(if($Mode -eq 'Pilot') { $PilotHoldSeconds } else { 0 });
    operator_asserts_pilot_verified=[bool]$PilotVerified;
    stopwatch_frequency_hz=[Diagnostics.Stopwatch]::Frequency;
    stopwatch_high_resolution=[Diagnostics.Stopwatch]::IsHighResolution;
    dpi_awareness=$dpi;
    cpu_preflight_average=$(if($cpu){
        $cpu.Average
    }else{
        $null
    });
    os=[Environment]::OSVersion.VersionString;
    cpu=(Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name);
    monitor_width=$screen.Bounds.Width;
    monitor_height=$screen.Bounds.Height;
    monitor_nominal_refresh_hz=$refresh;
    before=(Get-Snapshot);
    after=$null;
    preparation=$preparation
}
$rawPath=Join-Path $bench "results/$runId.json"
function Save-Checkpoint {
    [ordered]@{
        metadata=$meta;
        trials=@($trials.ToArray())
    } | ConvertTo-Json -Depth 12 | Set-Content -Encoding UTF8 $rawPath
}
Save-Checkpoint
try {
    foreach($item in $plan){
        $app=$item.app;
        $image=Join-Path $fixtures $item.file
        $base=[IO.Path]::GetFileNameWithoutExtension($app.exe);
        if(Get-Process -Name $base -ErrorAction SilentlyContinue){
            throw "A $base process is already running; aborting without touching it."
        }
        if($app.name -eq 'xnview'){
            $arguments=$XnViewArguments.Replace('{ini}',$ini).Replace('{image}',$image)
        }else{
            $arguments='"'+$image+'"'
        }
        $metrics=Join-Path $bench "results/$runId-$($app.name)-$($item.round)-$($item.file).metrics.json"
        $hold=if($Mode -eq 'Pilot') { $PilotHoldSeconds } else { 0 }
        $result=[StartupBench]::RunTrial($app.exe,$arguments,$app.config,$metrics,$hold)
        $trials.Add([pscustomobject]@{
            app=$app.name;
            file=$item.file;
            round=$item.round;
            warmup=$item.warmup;
            phase=$item.phase;
            cache='new process; files read before trials, OS cache uncontrolled';
            cold=$false;
            result=$result
        })
        Save-Checkpoint
        Write-Host "$($app.name) $($item.file) round $($item.round): $($result.status)"
        if($result.status -ne 'valid'){
            $meta['aborted']=$result.status;
            break
        }
    }
} catch {
    $meta['aborted']='exception';
    throw
} finally {
    $meta['after']=Get-Snapshot;
    $beforeJson=$meta.before | ConvertTo-Json -Depth 12 -Compress
    $afterJson=$meta.after | ConvertTo-Json -Depth 12 -Compress
    $meta['artifacts_unchanged']=($beforeJson -ceq $afterJson)
    if(!$meta.artifacts_unchanged) {
        $meta['aborted']='artifacts_changed'
        foreach($trial in $trials) {
            if($trial.result.status -eq 'valid') { $trial.result.status='artifacts_changed' }
        }
    }
    Save-Checkpoint
}
function Stats($values) {
    $v=@($values | Sort-Object);
    if(!$v.Count){
        return @{
            median=$null;
            p95=$null
        }
    };
    $n=$v.Count;
    $m=if($n%2){
        $v[[int][math]::Floor($n/2)]
    }else{
        ($v[$n/2-1]+$v[$n/2])/2
    };
    return @{
        median=$m;
        p95=$v[[int][math]::Ceiling(.95*$n)-1]
    }
}
$summary=foreach($app in $apps){
    foreach($file in $files){
        $group=@($trials | Where-Object {
            $_.app -eq $app.name -and $_.file -eq $file -and !$_.warmup
        });
        $valid=@($group | Where-Object {
            $_.result.status -eq 'valid'
        });
        $recognizable=Stats @($valid | ForEach-Object {
            $_.result.recognizableEndMs
        });
        $ready=Stats @($valid | ForEach-Object {
            $_.result.readyEndMs
        });
        $rw=Stats @($valid | ForEach-Object {
            $_.result.recognizableEndMs-$_.result.recognizableStartMs
        });
        $dw=Stats @($valid | ForEach-Object {
            $_.result.readyEndMs-$_.result.readyStartMs
        });
        [pscustomobject]@{
            app=$app.name;
            file=$file;
            valid=$valid.Count;
            invalid=($group.Count-$valid.Count);
            recognizable_upper_median_ms=$recognizable.median;
            recognizable_upper_p95_ms=$recognizable.p95;
            recognizable_width_median_ms=$rw.median;
            recognizable_width_p95_ms=$rw.p95;
            ready_upper_median_ms=$ready.median;
            ready_upper_p95_ms=$ready.p95;
            ready_width_median_ms=$dw.median;
            ready_width_p95_ms=$dw.p95
        }
    }
}
$summary | Export-Csv -NoTypeInformation -Encoding UTF8 (Join-Path $bench "results/$runId-summary.csv")
Write-Host "Results saved under $bench/results. Desktop composition is not physical photon timing. Pilot and unverified CLI profiles are exploratory."
