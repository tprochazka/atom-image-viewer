[CmdletBinding()]
param(
 [ValidateSet('Pilot','Measure')][string]$Mode='Pilot',
 [Parameter(Mandatory=$true)][string]$ExePath,
 [ValidateSet(5,10)][int]$Runs=5, [ValidateRange(1,5)][int]$MotionRuns=3,
 [switch]$QuietMachine,[switch]$PilotVerified,
 [string]$PresentMonPath='',[string]$SoftwareVulkanIcdPath='',[string]$ProductionControlPath='',[int]$Seed=71126,
 [string[]]$Backends=@('dx12','vulkan','gl','software-dx12','software-vulkan','software-gl')
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$bench=Join-Path $root '.local/startup-bench'
$valid=@('dx12','vulkan','gl','software-dx12','software-vulkan','software-gl')
foreach($b in $Backends){if($b -notin $valid){throw "Unknown backend $b"}}
if(@($Backends | Select-Object -Unique).Count -ne $Backends.Count){throw 'Duplicate backends'}
if($Mode -eq 'Measure' -and (!$QuietMachine -or !$PilotVerified)){throw 'Measure requires -QuietMachine -PilotVerified'}
if(Get-Process ATomImageViewer -ErrorAction SilentlyContinue){throw 'Close the existing viewer before benchmarking; it was not touched.'}
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$fixtureDir=Join-Path $bench 'fixtures'
foreach($name in @('fixture.jpg','fixture.png')){if(!(Test-Path (Join-Path $fixtureDir $name))){throw "Missing fixture $name; prepare the startup benchmark first."}}
if($PresentMonPath){$PresentMonPath=(Resolve-Path -LiteralPath $PresentMonPath).Path}
if($SoftwareVulkanIcdPath){$SoftwareVulkanIcdPath=(Resolve-Path -LiteralPath $SoftwareVulkanIcdPath).Path}
if($ProductionControlPath){$ProductionControlPath=(Resolve-Path -LiteralPath $ProductionControlPath).Path}
Add-Type -Path (Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs') -ReferencedAssemblies System.Drawing,System.Windows.Forms
[StartupBench]::SelfTest($fixtureDir)
$dpi=[StartupBench]::InitializeDpi()
$null=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'"
Start-Sleep -Seconds 1
$cpuSamples=@(1..3 | ForEach-Object {(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime; Start-Sleep -Seconds 1})
$cpu=($cpuSamples | Measure-Object -Average).Average
if($Mode -eq 'Measure' -and $cpu -gt 10){throw "CPU preflight exceeds 10%: $cpu"}
$output=Join-Path $bench ('results/backends-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $output | Out-Null
$screen=[System.Windows.Forms.Screen]::PrimaryScreen
$metadata=[ordered]@{mode=$Mode;runs=$(if($Mode -eq 'Pilot'){1}else{$Runs});seed=$Seed;timestamp=(Get-Date).ToString('o');exe=$exe;exe_sha256=(Get-FileHash $exe).Hash;controller_sha256=(Get-FileHash $PSCommandPath).Hash;helper_sha256=(Get-FileHash (Join-Path $PSScriptRoot 'startup-bench/StartupBench.cs')).Hash;git_commit=(& git -C $root rev-parse HEAD);cpu_preflight_samples=$cpuSamples;cpu_preflight_average=$cpu;cpu=(Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name);display_adapters=@(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion);os=[Environment]::OSVersion.VersionString;dpi=$dpi;monitor_width=$screen.Bounds.Width;monitor_height=$screen.Bounds.Height;refresh_hz=[StartupBench]::PrimaryRefresh();qpc_frequency=[Diagnostics.Stopwatch]::Frequency;cache='uncontrolled; fixtures and executables read before runs';cold=$false;animation=$false;backends=$Backends;fixtures=@(foreach($f in @('fixture.jpg','fixture.png')){@{name=$f;sha256=(Get-FileHash (Join-Path $fixtureDir $f)).Hash}});presentmon=$(if($PresentMonPath){@{path=$PresentMonPath;sha256=(Get-FileHash $PresentMonPath).Hash}}else{$null});artifacts_unchanged=$null}
$metadata['experimental_features_add_binary_bytes']=$true
$metadata['cpu_preflight_initial_observation_discarded']=$true
$metadata['motion_runs']=$(if($Mode -eq 'Pilot'){1}else{$MotionRuns})
$metadata['exe_bytes']=(Get-Item $exe).Length
$metadata['vcrt']=@(foreach($f in (Get-ChildItem (Split-Path -Parent $exe) -Filter 'vcruntime*.dll')){@{path=$f.FullName;sha256=(Get-FileHash $f.FullName).Hash}})
$metadata['software_vulkan_icd']=$null
if($SoftwareVulkanIcdPath){
 $icd=Get-Content -Raw $SoftwareVulkanIcdPath | ConvertFrom-Json
 $dll=[string]$icd.ICD.library_path
 if(![IO.Path]::IsPathRooted($dll)){$dll=Join-Path (Split-Path -Parent $SoftwareVulkanIcdPath) $dll}
 $dll=(Resolve-Path -LiteralPath $dll).Path
 $metadata['software_vulkan_icd']=@{path=$SoftwareVulkanIcdPath;sha256=(Get-FileHash $SoftwareVulkanIcdPath).Hash;dll_path=$dll;dll_sha256=(Get-FileHash $dll).Hash}
}
$metadata['production_control']=$(if($ProductionControlPath){@{path=$ProductionControlPath;sha256=(Get-FileHash $ProductionControlPath).Hash}}else{$null})
$trials=New-Object System.Collections.Generic.List[object]
function Save-Results { @{metadata=$metadata;trials=$trials.ToArray()} | ConvertTo-Json -Depth 16 | Set-Content -Encoding UTF8 (Join-Path $output 'results.json') }
function Test-Adapter($path,$backend) {
 if(!(Test-Path $path)){return $false}
 try {$a=Get-Content -Raw $path | ConvertFrom-Json} catch {return $false}
 if($backend -eq 'production-control'){return (([string]$a.backend).ToLowerInvariant() -eq 'dx12' -and ![string]::IsNullOrWhiteSpace([string]$a.name) -and ![string]::IsNullOrWhiteSpace([string]$a.device_type) -and ([string]$a.device_type).ToLowerInvariant() -ne 'cpu')}
 $expected=if($backend -like 'software-*'){$backend.Substring(9)}else{$backend}
 $actual=([string]$a.backend).ToLowerInvariant()
 if($expected -eq 'gl'){$match=$actual -in @('gl','opengl')}else{$match=$actual -eq $expected}
 return ($match -and ![string]::IsNullOrWhiteSpace([string]$a.name) -and ![string]::IsNullOrWhiteSpace([string]$a.device_type) -and $(if($backend -like 'software-*'){([string]$a.device_type).ToLowerInvariant() -eq 'cpu'}else{([string]$a.device_type).ToLowerInvariant() -ne 'cpu'}))
}
$random=New-Object Random($Seed)
$rounds=if($Mode -eq 'Pilot'){@(1)}else{@(0..$Runs)}
try {
 foreach($round in $rounds){
  $startupBackends=@($Backends);if($ProductionControlPath){$startupBackends+=@('production-control')}
  $plan=@(foreach($b in $startupBackends){foreach($file in @('fixture.jpg','fixture.png')){[pscustomobject]@{backend=$b;file=$file;sort=$random.Next()}}}) | Sort-Object sort
  foreach($item in $plan){
   if(Get-Process ATomImageViewer -ErrorAction SilentlyContinue){throw 'A viewer is running; no further trial started.'}
   $id="$($item.backend)-$round-$($item.file)"
   $profile=Join-Path $output "profiles/$id";New-Item -ItemType Directory -Force $profile | Out-Null
   '{"fullscreen":true,"animate_opening":false,"reduce_motion":true}' | Set-Content -Encoding ASCII (Join-Path $profile 'settings.json')
   $trace=Join-Path $output "$id.trace.json";$adapter=Join-Path $output "$id.adapter.json"
   $oldVk=[Environment]::GetEnvironmentVariable('VK_DRIVER_FILES');$oldIcd=[Environment]::GetEnvironmentVariable('VK_ICD_FILENAMES')
   $oldB=[Environment]::GetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_BACKEND');$oldA=[Environment]::GetEnvironmentVariable('LUMENVIEW_ADAPTER_METRICS');$oldM=[Environment]::GetEnvironmentVariable('ATOM_MOTION_BENCH')
   try {
    [Environment]::SetEnvironmentVariable('VK_DRIVER_FILES',$(if($item.backend -eq 'software-vulkan' -and $SoftwareVulkanIcdPath){$SoftwareVulkanIcdPath}else{$null}));[Environment]::SetEnvironmentVariable('VK_ICD_FILENAMES',$null)
    [Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_BACKEND',$(if($item.backend -eq 'production-control'){$null}else{$item.backend}))
    [Environment]::SetEnvironmentVariable('LUMENVIEW_ADAPTER_METRICS',$adapter)
    [Environment]::SetEnvironmentVariable('ATOM_MOTION_BENCH',$null)
    $trialExe=if($item.backend -eq 'production-control'){$ProductionControlPath}else{$exe}
    $result=[StartupBench]::RunPreparedTrial($trialExe,('"'+(Join-Path $fixtureDir $item.file)+'"'),$profile,$trace,0,$null)
   } finally {[Environment]::SetEnvironmentVariable('VK_DRIVER_FILES',$oldVk);[Environment]::SetEnvironmentVariable('VK_ICD_FILENAMES',$oldIcd);[Environment]::SetEnvironmentVariable('ATOMIMAGEVIEWER_BENCH_BACKEND',$oldB);[Environment]::SetEnvironmentVariable('LUMENVIEW_ADAPTER_METRICS',$oldA);[Environment]::SetEnvironmentVariable('ATOM_MOTION_BENCH',$oldM)}
   $adapterValid=Test-Adapter $adapter $item.backend
   $traceValid=$false
   if(Test-Path $trace){try {$t=Get-Content -Raw $trace | ConvertFrom-Json;$traceValid=($t.pid -eq $result.processId -and $t.qpc_frequency -eq $result.qpcFrequency -and $t.dropped_count -eq 0 -and @($t.events | Where-Object name -eq 'first_photo_paint_enqueued').Count -gt 0)}catch{}}
   $trial=@{kind='startup';backend=$item.backend;file=$item.file;round=$round;warmup=($round -eq 0);result=$result;adapter=$(if(Test-Path $adapter){[IO.Path]::GetFileName($adapter)}else{$null});adapter_valid=$adapterValid;trace=$(if(Test-Path $trace){[IO.Path]::GetFileName($trace)}else{$null});trace_valid=$traceValid;status=$(if($result.status -eq 'valid' -and $adapterValid -and $traceValid){'valid'}elseif($result.status -eq 'process_exited' -and !$adapterValid){'unavailable_or_init_failed'}else{'invalid'})}
   $trials.Add($trial);Save-Results
   Write-Host "$id : $($trial.status)"
   if($result.status -eq 'manual_close_required'){throw 'Viewer did not close normally; stop and close it manually.'}
   if($Mode -eq 'Measure' -and $trial.status -ne 'valid'){throw "Invalid measured startup trial: $id $($trial.status)"}
  }
 }
 # Motion is a separate process, so startup capture and ETW collection do not overlap.
 foreach($motionRound in 1..$(if($Mode -eq 'Pilot'){1}else{$MotionRuns})){
 foreach($b in @($Backends | ForEach-Object {[pscustomobject]@{name=$_;sort=$random.Next()}} | Sort-Object sort | ForEach-Object {$_.name})){
  if($Mode -eq 'Pilot'){
   $validFiles=@($trials | Where-Object {$_.kind -eq 'startup' -and $_.backend -eq $b -and $_.status -eq 'valid'} | ForEach-Object {$_.file} | Select-Object -Unique)
   if($validFiles.Count -ne 2){$trials.Add(@{kind='motion';round=$motionRound;backend=$b;status='skipped_unsupported';reason='Both startup formats must be valid'});Save-Results;Write-Host "motion-$b-$motionRound : skipped_unsupported";continue}
  }
  if(Get-Process ATomImageViewer -ErrorAction SilentlyContinue){throw 'A viewer is running; motion stopped.'}
  $id="motion-$b-$motionRound";$profile=Join-Path $output "profiles/$id";New-Item -ItemType Directory -Force $profile | Out-Null
  '{"fullscreen":true,"animate_opening":false,"reduce_motion":true}' | Set-Content -Encoding ASCII (Join-Path $profile 'settings.json')
  $motion=Join-Path $output "$id.json";$adapter=Join-Path $output "$id.adapter.json";$csv=Join-Path $output "$id.presentmon.csv"
  $psi=New-Object Diagnostics.ProcessStartInfo($exe,('"'+(Join-Path $fixtureDir 'fixture.jpg')+'"'))
  $psi.UseShellExecute=$false;$psi.RedirectStandardOutput=$true;$psi.RedirectStandardError=$true;$psi.WorkingDirectory=Split-Path -Parent $exe
  $psi.EnvironmentVariables['ATOMIMAGEVIEWER_CONFIG_DIR']=$profile;$psi.EnvironmentVariables['LUMENVIEW_CONFIG_DIR']=$profile
  $psi.EnvironmentVariables['ATOMIMAGEVIEWER_BENCH_BACKEND']=$b;$psi.EnvironmentVariables['LUMENVIEW_ADAPTER_METRICS']=$adapter;$psi.EnvironmentVariables['ATOM_MOTION_BENCH']=$motion
  $psi.EnvironmentVariables.Remove('VK_DRIVER_FILES');$psi.EnvironmentVariables.Remove('VK_ICD_FILENAMES');if($b -eq 'software-vulkan' -and $SoftwareVulkanIcdPath){$psi.EnvironmentVariables['VK_DRIVER_FILES']=$SoftwareVulkanIcdPath}
  $psi.EnvironmentVariables.Remove('ATOMIMAGEVIEWER_STARTUP_TRACE');$psi.EnvironmentVariables.Remove('LUMENVIEW_METRICS')
  $viewer=[Diagnostics.Process]::Start($psi);$stdoutTask=$viewer.StandardOutput.ReadToEndAsync();$stderrTask=$viewer.StandardError.ReadToEndAsync();$pm=$null;$pmExit=$null;$timeout=$false
  try {
   if($PresentMonPath){
    $session='ATomBench'+[guid]::NewGuid().ToString('N')
    $pmi=New-Object Diagnostics.ProcessStartInfo($PresentMonPath,('--process_id '+$viewer.Id+' --output_file "'+$csv+'" --qpc_time --v2_metrics --timed 25 --terminate_after_timed --session_name '+$session+' --no_console_stats --no_track_input'))
    $pmi.UseShellExecute=$false;$pmi.CreateNoWindow=$true
    $pm=[Diagnostics.Process]::Start($pmi)
   }
   if(!$viewer.WaitForExit(30000)){$timeout=$true;$viewer.CloseMainWindow() | Out-Null;if(!$viewer.WaitForExit(5000)){throw "Motion viewer PID $($viewer.Id) needs manual close."}}
   $exit=$viewer.ExitCode
   [IO.File]::WriteAllText((Join-Path $output "$id.stdout.txt"),$stdoutTask.Result);[IO.File]::WriteAllText((Join-Path $output "$id.stderr.txt"),$stderrTask.Result)
   if($pm){if(!$pm.WaitForExit(30000)){throw "PresentMon PID $($pm.Id) did not finish; close manually."};$pmExit=$pm.ExitCode}
   $motionValid=$false
   if(Test-Path $motion){try {$m=Get-Content -Raw $motion | ConvertFrom-Json;$motionValid=($m.schema -eq 'atom-motion-ui-v1' -and $m.pid -eq $viewer.Id -and $m.qpc_frequency -eq [Diagnostics.Stopwatch]::Frequency -and @('warmup','zoom_pan','crossfade','slide','complete' | Where-Object {$_ -notin @($m.frames | ForEach-Object {$_.phase})}).Count -eq 0)}catch{}}
   $adapterValid=Test-Adapter $adapter $b
   $etwValid=($null -ne $pmExit -and $pmExit -eq 0 -and (Test-Path $csv) -and (Get-Item $csv).Length -gt 0)
   $trial=@{kind='motion';round=$motionRound;etw_valid=$etwValid;backend=$b;file='fixture.jpg';process_id=$viewer.Id;exit_code=$exit;timed_out=$timeout;adapter=$(if(Test-Path $adapter){[IO.Path]::GetFileName($adapter)}else{$null});adapter_valid=$adapterValid;motion=$(if(Test-Path $motion){[IO.Path]::GetFileName($motion)}else{$null});motion_valid=$motionValid;presentmon_csv=$(if(Test-Path $csv){[IO.Path]::GetFileName($csv)}else{$null});presentmon_exit=$pmExit;status=$(if(!$timeout -and $exit -eq 0 -and $adapterValid -and $motionValid){'valid'}elseif($exit -ne 0 -and !$adapterValid){'unavailable_or_init_failed'}else{'invalid'})}
   $trials.Add($trial);Save-Results;Write-Host "$id : $($trial.status)"
   if($Mode -eq 'Measure' -and ($trial.status -ne 'valid' -or ($PresentMonPath -and !$etwValid))){throw "Invalid measured motion or ETW: $id"}
  } finally {if($pm){$pm.Dispose()};$viewer.Dispose()}
 }
 }
} finally {$metadata.artifacts_unchanged=((Get-FileHash $exe).Hash -eq $metadata.exe_sha256 -and (!$ProductionControlPath -or (Get-FileHash $ProductionControlPath).Hash -eq $metadata.production_control.sha256));foreach($v in $metadata.vcrt){if(!(Test-Path $v.path) -or (Get-FileHash $v.path).Hash -ne $v.sha256){$metadata.artifacts_unchanged=$false}};if($metadata.software_vulkan_icd){$i=$metadata.software_vulkan_icd;if((Get-FileHash $i.path).Hash -ne $i.sha256 -or (Get-FileHash $i.dll_path).Hash -ne $i.dll_sha256){$metadata.artifacts_unchanged=$false}};Save-Results;Write-Host "Results: $output"}
if(!$metadata.artifacts_unchanged){throw 'Executable changed during measurement.'}
