[CmdletBinding()]
param(
    [ValidateSet('Prepare','SelfTest','Pilot','Measure')][string]$Mode='Prepare',
    [ValidateRange(1,20)][int]$Runs=5,
    [switch]$ComparePrevious,
    [switch]$IncludeXnView,
    [switch]$QuietMachine,
    [switch]$PilotVerified,
    [switch]$AllowSystemCacheEviction,
    [ValidateSet('ApplicationOnly','ApplicationAndImage')][string]$CacheScope='ApplicationOnly',
    [string]$RamMapPath,
    [int]$Seed=112611
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$bench=Join-Path $root '.local/startup-bench'
$planPath=Join-Path $bench 'cold-plan.json'
# Exact Microsoft-signed 1.63 binary whose own usage resource was inspected.
$knownRamMapHash='E970913798481432CD590991577089E68510B861DC669DCAB24FEB06AAE0DF52'
$purgeArguments=@('-Es','-Et') # RAMMap: Empty System Working Sets, then Empty Standby List.

function Get-IsElevated {
    $identity=[Security.Principal.WindowsIdentity]::GetCurrent()
    $principal=New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}
function Assert-NoViewers {
    if(Get-Process ATomImageViewer,xnviewmp -ErrorAction SilentlyContinue){
        throw 'A viewer is running. Close it before this test; no existing process was touched.'
    }
    if(Get-Process RAMMap,RAMMap64,RAMMap64a -ErrorAction SilentlyContinue){
        throw 'RAMMap is already running. Close it before this test; it was not touched.'
    }
}
function Assert-RamMap($path) {
    if(!(Test-Path -LiteralPath $path -PathType Leaf)){throw 'RAMMap64.exe is missing; run Prepare first.'}
    $hash=(Get-FileHash -LiteralPath $path).Hash
    if($hash -ne $knownRamMapHash){throw 'RAMMap differs from the inspected 1.63 binary. Revalidate its CLI semantics before updating this pin.'}
    $signature=Get-AuthenticodeSignature -LiteralPath $path
    if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation,'){
        throw 'RAMMap must have a valid Microsoft Authenticode signature.'
    }
    return @{sha256=$hash;version=(Get-Item -LiteralPath $path).VersionInfo.FileVersion;signature='Valid Microsoft Corporation';arguments=$purgeArguments;source='https://download.sysinternals.com/files/RAMMap.zip'}
}
function Get-FileEvidence($path) {
    if(!(Test-Path -LiteralPath $path -PathType Leaf)){throw "Missing benchmark file: $path"}
    return @{path=[IO.Path]::GetFullPath($path);sha256=(Get-FileHash -LiteralPath $path).Hash;bytes=(Get-Item -LiteralPath $path).Length}
}
function Assert-PlanTargets($plan) {
    if($plan.schema -ne 1){throw 'Unsupported cold-start plan schema.'}
    if(@($plan.apps).Count -lt 1 -or @($plan.apps).Count -gt 3 -or @($plan.fixtures).Count -ne 2){throw 'Unexpected plan targets.'}
    foreach($app in $plan.apps) {
        $expectedExe=switch($app.name) {
            'current' {Join-Path $env:LOCALAPPDATA 'Programs/ATomSoft/ImageViewer/ATomImageViewer.exe'}
            'previous' {Join-Path $bench 'phase-production/ATomImageViewer.exe'}
            'xnview' {'C:\Program Files\XnViewMP\xnviewmp.exe'}
            default {throw 'Unknown app in cold-start plan.'}
        }
        if([IO.Path]::GetFullPath($app.exe) -ne [IO.Path]::GetFullPath($expectedExe) -or $app.evidence.path -ne $app.exe){throw 'Plan target paths differ from the benchmark scope.'}
        if($app.name -eq 'xnview') {
            $expectedConfig=Join-Path $bench 'profiles/xnview'
            $expectedIni=Join-Path $expectedConfig 'xnview.ini'
            if($app.config -ne $expectedConfig -or $app.ini -ne $expectedIni -or $app.supports_trace -ne $false -or !(Test-Path -LiteralPath $expectedIni -PathType Leaf)){throw 'XnView must use the benchmark-owned INI and no trace.'}
            $actualPaths=@(Get-ChildItem -LiteralPath (Split-Path $expectedExe) -File -Recurse | Where-Object {$_.Extension -in @('.exe','.dll') -and ($_.Extension -eq '.dll' -or $_.FullName -eq $expectedExe)} | ForEach-Object FullName | Sort-Object)
            $recordedPaths=@($app.dependencies | ForEach-Object path | Sort-Object)
            if(($actualPaths -join "`n") -ne ($recordedPaths -join "`n")){throw 'XnView executable/dependency set changed; run Prepare again.'}
            $ini=Get-Content -Raw -LiteralPath $expectedIni
            foreach($setting in @('startInFull=1','startBrowser=false','updater=0','sessionFlag=2','sessionSave=false')){if($ini -notmatch ("(?m)^"+[regex]::Escape($setting)+"\s*$")){throw 'XnView benchmark INI settings changed.'}}
        } else {
            $expectedConfig=Join-Path $bench "profiles/cold-$($app.name)"
            $expectedRuntime=Join-Path (Split-Path $expectedExe) 'vcruntime140.dll'
            if($app.runtime.path -ne $expectedRuntime -or $app.config -ne $expectedConfig -or $app.supports_trace -ne $true){throw 'Plan target paths differ from the benchmark scope.'}
            $settings=Get-Content -Raw (Join-Path $app.config 'settings.json') | ConvertFrom-Json
            if(!$settings.fullscreen -or $settings.animate_opening -or !$settings.reduce_motion){throw 'Synthetic settings changed; run Prepare again.'}
        }
    }
    foreach($fixture in $plan.fixtures) {
        $name=[IO.Path]::GetFileName($fixture.path)
        if($name -notin @('fixture.jpg','fixture.png') -or $fixture.path -ne (Join-Path $bench "fixtures/$name")){throw 'Plan must use only benchmark-owned synthetic fixtures.'}
    }
    if($plan.cache_scope -notin @('ApplicationOnly','ApplicationAndImage')){throw 'Run Prepare with an explicit supported cache scope.'}
}

if($Mode -in @('Pilot','Measure')) {
    if(!$AllowSystemCacheEviction){throw 'This operation affects the GLOBAL system file cache and standby list. Explicit -AllowSystemCacheEviction is required. Prepare/SelfTest never purge.'}
    if(!(Get-IsElevated)){throw 'Cold-cache execution requires an elevated PowerShell. No UAC prompt, purge, or viewer launch was attempted.'}
    if(!$QuietMachine){throw 'Run on an idle machine with -QuietMachine.'}
    if($Mode -eq 'Measure' -and !$PilotVerified){throw 'Validate the cold-cache Pilot first, then specify -PilotVerified.'}
    Assert-NoViewers
}
Add-Type -Path (Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs') -ReferencedAssemblies System.Drawing,System.Windows.Forms
if($Mode -eq 'SelfTest') {
    [StartupBench]::SelfTest((Join-Path $bench 'fixtures'))
    Write-Host 'Offline cold-launch callback and bitmap checks passed; no viewer launch or cache purge.'
    return
}
if(!$RamMapPath){$RamMapPath=Join-Path $bench 'tools/RAMMap/RAMMap64.exe'}
if($Mode -eq 'Prepare') {
    New-Item -ItemType Directory -Force $bench | Out-Null
    if(!(Test-Path -LiteralPath $RamMapPath)) {
        $toolDir=Join-Path $bench 'tools'
        New-Item -ItemType Directory -Force $toolDir | Out-Null
        $zip=Join-Path $toolDir 'RAMMap.zip'
        Invoke-WebRequest -Uri 'https://download.sysinternals.com/files/RAMMap.zip' -OutFile $zip
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $toolDir 'RAMMap') -Force
    }
    $tool=Assert-RamMap $RamMapPath
    $fixtures=Join-Path $bench 'fixtures'
    if(!(Test-Path (Join-Path $fixtures 'fixture.jpg')) -or !(Test-Path (Join-Path $fixtures 'fixture.png'))){[StartupBench]::Fixtures($fixtures)}
    $apps=@(@{name='current';exe=(Join-Path $env:LOCALAPPDATA 'Programs/ATomSoft/ImageViewer/ATomImageViewer.exe')})
    if($ComparePrevious){$apps+=@{name='previous';exe=(Join-Path $bench 'phase-production/ATomImageViewer.exe')}}
    if($IncludeXnView){$apps+=@{name='xnview';exe='C:\Program Files\XnViewMP\xnviewmp.exe'}}
    foreach($app in $apps) {
        $app.evidence=Get-FileEvidence $app.exe
        if($app.name -eq 'xnview') {
            $app.config=Join-Path $bench 'profiles/xnview'
            $app.ini=Join-Path $app.config 'xnview.ini'
            $app.supports_trace=$false
            $app.dependencies=@(Get-ChildItem -LiteralPath (Split-Path $app.exe) -File -Recurse | Where-Object {$_.Extension -eq '.dll' -or $_.FullName -eq $app.exe} | Sort-Object FullName | ForEach-Object {Get-FileEvidence $_.FullName})
            continue
        }
        $app.supports_trace=$true
        $app.runtime=Get-FileEvidence (Join-Path (Split-Path $app.exe) 'vcruntime140.dll')
        $app.config=Join-Path $bench "profiles/cold-$($app.name)"
        New-Item -ItemType Directory -Force $app.config | Out-Null
        '{"fullscreen":true,"animate_opening":false,"reduce_motion":true}' | Set-Content -Encoding ASCII (Join-Path $app.config 'settings.json')
    }
    $plan=[ordered]@{
        schema=1;prepared_at=(Get-Date).ToString('o');apps=$apps
        fixtures=@('fixture.jpg','fixture.png' | ForEach-Object {Get-FileEvidence (Join-Path $fixtures $_)})
        rammap_path=[IO.Path]::GetFullPath($RamMapPath);rammap=$tool
        cache_scope=$CacheScope
        sequence='Prepared capture/PSI -> RAMMap -Es -> RAMMap -Et -> optional deliberate image prewarm -> immediate Process.Start -> photo detection -> graceful close -> fresh warm process'
        global_cache_effect=$true;all_process_working_sets_trim_requested=$false;modified_page_list_flush_requested=$false
        target_file_residency_verified=$false;cold_result_label='standby-purged-attempt'
        requirements=@('Elevated PowerShell; controller and viewer children have the same elevated token','Idle machine; no existing viewer/RAMMap','Explicit -AllowSystemCacheEviction; RAMMap EULA accepted by -accepteula when executed','No hashing, executable/runtime reads, copying, diagnostics, or result writes between purge and launch','ApplicationOnly deliberately reads the image after purge to hold image cache warm; ApplicationAndImage does not','Shared active pages and storage/driver caches may remain; this is not power-on cold')
    }
    Assert-PlanTargets $plan
    $plan | ConvertTo-Json -Depth 9 | Set-Content -Encoding UTF8 $planPath
    Write-Host "Prepared: $planPath"
    Write-Host 'No application was launched and no cache was purged. Pilot/Measure require an elevated PowerShell and explicit global-cache flag.'
    return
}
if(!(Test-Path $planPath)){throw 'Run Prepare first.'}
$plan=Get-Content -Raw $planPath | ConvertFrom-Json
Assert-PlanTargets $plan
if($PSBoundParameters.ContainsKey('CacheScope') -and $CacheScope -ne $plan.cache_scope){throw 'CacheScope differs from the prepared plan. Run Prepare again.'}
if($PSBoundParameters.ContainsKey('ComparePrevious') -and [bool]$ComparePrevious -ne (@($plan.apps | Where-Object name -eq 'previous').Count -gt 0)){throw 'ComparePrevious differs from the prepared plan. Run Prepare again.'}
if($PSBoundParameters.ContainsKey('IncludeXnView') -and [bool]$IncludeXnView -ne (@($plan.apps | Where-Object name -eq 'xnview').Count -gt 0)){throw 'IncludeXnView differs from the prepared plan. Run Prepare again.'}
$script:RamMapExe=$plan.rammap_path
$tool=Assert-RamMap $script:RamMapExe
if($tool.sha256 -ne $plan.rammap.sha256){throw 'RAMMap changed since Prepare.'}
$files=@($plan.fixtures)+@($plan.apps | ForEach-Object {if($_.name -eq 'xnview'){$_.dependencies}else{$_.evidence;$_.runtime}})
foreach($file in $files){if((Get-FileHash -LiteralPath $file.path).Hash -ne $file.sha256){throw 'A planned file changed. Run Prepare again before measuring.'}}
[StartupBench]::SelfTest((Join-Path $bench 'fixtures'))
$dpi=[StartupBench]::InitializeDpi()
$screen=[System.Windows.Forms.Screen]::PrimaryScreen
# Establish a fresh provider baseline after setup/hashing before the three
# measured CPU samples. The initial observation is not an idle-machine sample.
$null=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'"
Start-Sleep -Seconds 1
$cpuSamples=@(1..3 | ForEach-Object {
    (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
    Start-Sleep -Seconds 1
})
$cpu=($cpuSamples | Measure-Object -Average).Average
if($cpu -gt 10){throw "CPU preflight exceeds 10%: $cpu"}
$output=Join-Path $bench ('results/cold-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force $output | Out-Null
$trials=New-Object System.Collections.Generic.List[object]
$metadata=[ordered]@{
    mode=$Mode;runs=$(if($Mode -eq 'Pilot'){1}else{$Runs});cpu_preflight_average=$cpu
    cpu_preflight_samples=$cpuSamples;cpu_preflight_initial_observation_discarded=$true
    plan=$plan;animation=$false;cold_verified=$false;controller_and_viewer_elevated=$true
    os=[Environment]::OSVersion.VersionString;dpi=$dpi;monitor_width=$screen.Bounds.Width;monitor_height=$screen.Bounds.Height
    refresh_hz=[StartupBench]::PrimaryRefresh();qpc_frequency=[Diagnostics.Stopwatch]::Frequency
    legacy_pre_present_metrics_disabled=$true;trace_written_after_close=$true
    capture_visibility_guard='probe-window-ownership: centers and corners of all six 5x5 patches checked before and after capture'
    foreground_required=$false
    controller_sha256=(Get-FileHash -LiteralPath $PSCommandPath).Hash
    capture_helper_sha256=(Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs')).Hash
    disk_io_etw_collected=$false;pre_main_metric='Process.Start -> Rust main entry includes loader/CRT/scheduling; not pure disk I/O time'
}
function Save-ColdResults {
    @{metadata=$metadata;trials=$trials.ToArray()} | ConvertTo-Json -Depth 14 | Set-Content -Encoding UTF8 (Join-Path $output 'results.json')
}
function Invoke-CachePurge {
    $script:LastPurge=[ordered]@{steps=@();success=$false}
    foreach($flag in $purgeArguments) {
        $begin=[Diagnostics.Stopwatch]::GetTimestamp()
        $step=[ordered]@{argument=$flag;exit_code=$null;begin_qpc=$begin;end_qpc=$null;process_id=$null;status='starting';child_may_still_run=$false}
        $script:LastPurge.steps+=@($step)
        $startInfo=New-Object Diagnostics.ProcessStartInfo($script:RamMapExe,('-accepteula '+$flag))
        $startInfo.UseShellExecute=$false
        $startInfo.CreateNoWindow=$true
        $startInfo.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden
        $process=$null
        try {
            $process=[Diagnostics.Process]::Start($startInfo)
            $step.process_id=$process.Id
            $step.status='running'
            if(!$process.WaitForExit(15000)){
                $step.status='timed_out';$step.child_may_still_run=$true
                throw "RAMMap did not finish (PID $($process.Id)). Close it manually before retrying; no force-kill was used."
            }
            $step.exit_code=$process.ExitCode
            $step.status='completed'
        } catch {
            if($step.status -ne 'timed_out'){$step.status='exception'}
            throw
        } finally {
            $step.end_qpc=[Diagnostics.Stopwatch]::GetTimestamp()
            if($null -ne $process){$process.Dispose()}
        }
        if($step.exit_code -ne 0){throw "RAMMap failed: $flag exit $($step.exit_code)"}
    }
    $script:LastPurge['standby_purge_end_qpc']=$script:LastPurge.steps[-1].end_qpc
    if($plan.cache_scope -eq 'ApplicationOnly') {
        # Intentional control: image remains warm while executable/runtime stay
        # untouched. This read is outside the measured process-start interval.
        $imageBegin=[Diagnostics.Stopwatch]::GetTimestamp()
        $imageBytes=[IO.File]::ReadAllBytes($script:ImageToPrewarm)
        $script:LastPurge['image_prewarm']=@{bytes=$imageBytes.Length;begin_qpc=$imageBegin;end_qpc=[Diagnostics.Stopwatch]::GetTimestamp()}
    }
    $script:LastPurge.success=$true
}
Save-ColdResults
$random=New-Object Random($Seed)
$rounds=if($Mode -eq 'Pilot'){@(1)}else{@(1..$Runs)}
# Keep the signed helper immutable while it may be launched elevated.
$toolLock=[IO.File]::Open($script:RamMapExe,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
try {
    if((Get-FileHash -LiteralPath $script:RamMapExe).Hash -ne $knownRamMapHash){throw 'RAMMap changed before the immutable helper lock was acquired.'}
    foreach($round in $rounds) {
        $pairs=@(foreach($app in $plan.apps){foreach($fixture in $plan.fixtures){@{app=$app;fixture=$fixture;sort=$random.Next()}}}) | Sort-Object sort
        foreach($pair in $pairs) {
            Assert-NoViewers
            foreach($state in @('standby-purged-attempt','warm-after-purge')) {
                $app=$pair.app;$fixture=$pair.fixture
                $script:ImageToPrewarm=$fixture.path
                $tracePath=if($app.supports_trace){Join-Path $output "$($app.name)-$round-$state-$([IO.Path]::GetFileName($fixture.path)).trace.json"}else{$null}
                $arguments=if($app.name -eq 'xnview'){'-ini "'+$app.ini+'" "'+$fixture.path+'"'}else{'"'+$fixture.path+'"'}
                $trialConfig=if($app.supports_trace){$app.config}else{''}
                $script:LastPurge=$null
                $action=if($state -eq 'standby-purged-attempt'){[Action]{Invoke-CachePurge}}else{$null}
                $result=[StartupBench]::RunPreparedTrial($app.exe,$arguments,$trialConfig,$tracePath,0,$action)
                $trial=@{app=$app.name;file=[IO.Path]::GetFileName($fixture.path);round=$round;cache_state=$state;result=$result;purge=$script:LastPurge;trace=$(if($tracePath){[IO.Path]::GetFileName($tracePath)}else{$null})}
                $trials.Add($trial)
                Save-ColdResults
                if($result.status -ne 'valid'){throw "Invalid $state trial: $($result.status) $($result.error)"}
                if($state -eq 'standby-purged-attempt' -and (!$script:LastPurge.success -or $result.beforeLaunchEndQpc -eq 0)){throw 'No successful purge evidence; refusing cold label.'}
                $trial['launch_to_main_ms']=$null
                if($app.supports_trace){
                $trace=Get-Content -Raw $tracePath | ConvertFrom-Json
                if($trace.pid -ne $result.processId -or $trace.qpc_frequency -ne $result.qpcFrequency -or $trace.dropped_count -ne 0){throw 'Invalid startup trace provenance.'}
                if(!($trace.events | Where-Object name -eq 'first_photo_paint_enqueued')){throw 'Missing photo marker.'}
                $trial['launch_to_main_ms']=($trace.main_qpc_ticks-$result.launchQpc)*1000.0/$result.qpcFrequency
                }
                $trial['prepared_action_to_launch_ms']=$(if($result.beforeLaunchEndQpc){($result.launchQpc-$result.beforeLaunchEndQpc)*1000.0/$result.qpcFrequency}else{$null})
                $trial['purge_to_launch_ms']=$(if($script:LastPurge){($result.launchQpc-$script:LastPurge.standby_purge_end_qpc)*1000.0/$result.qpcFrequency}else{$null})
                Save-ColdResults
                Write-Host "$($app.name) $($trial.file) $state round $round : valid"
            }
        }
    }
} finally {
    $toolLock.Dispose()
    $purgeChildMayRun=($null -ne $script:LastPurge -and @($script:LastPurge.steps | Where-Object {$_.child_may_still_run}).Count -gt 0)
    $metadata['purge_child_may_still_run']=$purgeChildMayRun
    $metadata['artifacts_unchanged']=$null
    if(!$purgeChildMayRun){
        $metadata.artifacts_unchanged=$true
        try {Assert-PlanTargets $plan} catch {$metadata.artifacts_unchanged=$false}
        foreach($file in $files){if((Get-FileHash -LiteralPath $file.path).Hash -ne $file.sha256){$metadata.artifacts_unchanged=$false}}
    }
    Save-ColdResults
    Write-Host "Results: $output"
}
if(!$metadata.artifacts_unchanged){throw 'Target files changed during measurement; invalidate the series.'}
