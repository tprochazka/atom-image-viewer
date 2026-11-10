"""Launch our own process and sample diagnostics/RSS; no desktop or input automation.

Requires psutil. Synthetic fixtures live in the ignored .local/demo directory.
"""
from pathlib import Path
import json, os, statistics, subprocess, time
import psutil

ROOT=Path(__file__).resolve().parent.parent
OUT=ROOT/'.local/runtime'; OUT.mkdir(parents=True,exist_ok=True)
EXE=ROOT/'target/release/ATomImageViewer.exe'
def run(name,args,seconds=2,config=None):
    first=OUT/f'{name}-first.json'; anim=OUT/f'{name}-animation.json'; adapter=OUT/f'{name}-adapter.json'
    for p in (first,anim,adapter): p.unlink(missing_ok=True)
    env=os.environ.copy(); env.update(LUMENVIEW_CONFIG_DIR=str(config or ROOT/'.local/runtime/config'),LUMENVIEW_METRICS=str(first),LUMENVIEW_ANIMATION_METRICS=str(anim),LUMENVIEW_ADAPTER_METRICS=str(adapter))
    start=time.perf_counter(); p=subprocess.Popen([str(EXE),*map(str,args)],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    peak=0; observed=None; process=psutil.Process(p.pid)
    while time.perf_counter()-start<seconds and p.poll() is None:
        try: peak=max(peak,process.memory_info().rss)
        except psutil.Error: break
        if observed is None and first.exists(): observed=(time.perf_counter()-start)*1000
        time.sleep(.01)
    alive=p.poll() is None
    read=lambda path:json.loads(path.read_text()) if path.exists() else None
    result=dict(name=name,alive_at_end=alive,sample_seconds=seconds,peak_working_set_bytes=peak,first_drawable=read(first),observed_launch_to_marker_ms=observed,animation=read(anim),adapter=read(adapter))
    if alive:p.terminate();p.wait(timeout=5)
    return result

results=[]
for prefix,path,n in [('jpeg',ROOT/'research/runtime-fixtures/photos/00-jpeg.jpg',5),('png',ROOT/'research/runtime-fixtures/photos/05-png.png',3)]:
    for i in range(n):results.append(run(f'{prefix}-{i+1}',[path]))
for name,path,duration in [('gif-finite',ROOT/'.local/demo/photos/05-gif.gif',6),('apng-finite',ROOT/'.local/demo/photos/05-apng.png',5),('apng-large',ROOT/'research/runtime-fixtures/large-apng/large.png',12)]:results.append(run(name,[path],duration))
config=ROOT/'.local/demo/config'
results.append(run('private-direct-blocked',[ROOT/'.local/demo/private/private-test.jpg'],2,config))
results.append(run('catalog-open',['--slideshow',ROOT/'.local/demo'],2,config))
cursor=list(config.glob('cursor-*.json'))
if len(cursor)==1:
    cursor[0].write_text('3')
    results.append(run('catalog-resume',['--slideshow',ROOT/'.local/demo'],2,config))
summary={'date':'2026-11-10','method':'Optimized release; synthetic JPEG/PNG 12 MP and animations. Main-to-drawable includes renderer init; observed process launch-to-marker is polled every 10 ms, not physical presentation. RSS sampled every 10 ms; one high-end Windows machine, warm OS/shader caches. Process termination at end is intentional. No native input or screen control.', 'exe_bytes':EXE.stat().st_size,'runs':results}
for prefix in ('jpeg','png'):
    values=[r['first_drawable']['first_drawable_ms'] for r in results if r['name'].startswith(prefix+'-') and r['first_drawable']]
    summary[prefix]={'n':len(values),'median_main_to_drawable_ms':statistics.median(values),'min_ms':min(values),'max_ms':max(values)}
dest=ROOT/'benchmarks/lumenview-runtime-2026-11-10.json';dest.write_text(json.dumps(summary,indent=2),encoding='utf-8')
print(json.dumps({k:v for k,v in summary.items() if k!='runs'},indent=2))
print(json.dumps([{'name':r['name'],'alive':r['alive_at_end'],'rss_mib':round(r['peak_working_set_bytes']/2**20,1),'animation':r['animation'],'first':r['first_drawable']}for r in results],indent=2))
