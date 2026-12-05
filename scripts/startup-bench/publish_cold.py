"""Publish sanitized completed cold/warm comparisons; never promote to power-on cold."""
import json
import statistics
import sys
from pathlib import Path, PureWindowsPath
from summarize_cold import analyze

ROOT=Path(__file__).resolve().parents[2]


def publish(session):
    session=Path(session)
    state=json.loads(sorted(session.glob('state-*.json'))[-1].read_text(encoding='utf-8-sig'))
    if state['stage']!='complete': raise ValueError('Elevated session not complete')
    published=[]
    for completed in state['completed']:
        directory=Path(completed['measure'])
        summary=analyze(directory)
        raw=json.loads((directory/'results.json').read_text(encoding='utf-8-sig'))
        pilot=analyze(completed['pilot'])
        metadata=raw['metadata']
        if summary['mode']!='Measure' or metadata['cpu_preflight_average']>10:
            raise ValueError('Unqualified final measurement')
        if len(metadata['plan']['apps'])!=2: raise ValueError('Expected combined ATom/XnView comparison')
        for t in raw['trials']:
            if t['result'].get('captureVisibilityGuard')!='probe-window-ownership':
                raise ValueError('Mixed visibility criteria in final comparison')
        for row in summary['summary']:
            samples=[t for t in raw['trials'] if t['app']==row['app'] and t['file']==row['file'] and t['cache_state']==row['cache_state']]
            row['visibility_upper_range_ms']=[min(t['result']['readyEndMs'] for t in samples),max(t['result']['readyEndMs'] for t in samples)]
            row['capture_work_median_ms']=statistics.median(t['result']['captureMeanMs'] for t in samples)
            row['all_first_capture_positive']=all(t['result']['captures']==1 and t['result']['readyStartMs']==0 for t in samples)
        apps=[]
        for app in metadata['plan']['apps']:
            base=PureWindowsPath(app['exe']).parent
            def file(evidence):
                return dict(name=str(PureWindowsPath(evidence['path']).relative_to(base)),sha256=evidence['sha256'],bytes=evidence['bytes'])
            files=app['dependencies'] if app['name']=='xnview' else [app['evidence'],app['runtime']]
            apps.append(dict(name=app['name'],supports_trace=app['supports_trace'],exe_sha256=app['evidence']['sha256'],files=[file(f) for f in files],profile='isolated synthetic benchmark profile'))
        run=dict(cache_scope=summary['cache_scope'],summary=summary['summary'],paired=summary['paired'],trace_metrics=summary['trials'],
                 metadata=dict(cpu_preflight_average=metadata['cpu_preflight_average'],cpu_preflight_samples=metadata['cpu_preflight_samples'],
                               elevated=metadata['controller_and_viewer_elevated'],os=metadata['os'],dpi=metadata['dpi'],
                               monitor_width=metadata['monitor_width'],monitor_height=metadata['monitor_height'],refresh_hz=metadata['refresh_hz'],
                               capture_helper_sha256=metadata['capture_helper_sha256'],controller_sha256=metadata['controller_sha256'],
                               rammap=metadata['plan']['rammap'],apps=apps,
                               fixtures=[dict(name=PureWindowsPath(f['path']).name,sha256=f['sha256'],bytes=f['bytes']) for f in metadata['plan']['fixtures']],
                               capture_visibility_guard=metadata['capture_visibility_guard'],artifacts_unchanged=metadata['artifacts_unchanged']),
                 pilot=dict(valid_trials=len(pilot['trials']),directory=Path(completed['pilot']).name),
                 trials=raw['trials'])
        published.append(run)
    result=dict(date='2026-11-11',application='ATomImageViewer',competitor='XnView MP 1.12.2.0',
                status='completed',measured_valid=sum(len(r['trials']) for r in published),pilot_valid=sum(r['pilot']['valid_trials'] for r in published),
                cold_verified=False,target_file_residency_verified=False,animation=False,cache_operations=['RAMMap -Es','RAMMap -Et'],
                runs=published,launch_host='Visible elevated PowerShell; all viewer children elevated',
                limitations=['Global cache operations do not prove complete per-file eviction; active/shared pages and storage/driver caches may remain.',
                             'Each group has five paired observations. Do not claim an exact physical first-pixel time or stable population percentile.',
                             'Every final positive frame was the first eligible capture. No negative pixel frame was observed: conservative color brackets are [0, positive capture end], not 50ms intervals.',
                             'Capture work durations around20ms describe detector overhead, not a valid lower bound for first appearance.',
                             'Ownership of all six test patches is checked before and after capture; keyboard foreground is not required. No focus is injected.',
                             'ATom process-to-main includes loader, CRT and scheduling; code may be demand-paged after main. No ETW disk-I/O or hard-fault timing.',
                             'XnView has no internal application trace; only common process-to-visible-photo observations are compared.',
                             'A whole-application comparison does not isolate EXE versus DLL architecture as the cause of performance differences.'],
                exclusions=['Earlier ATom-only 40 valid measured starts retained as exploratory observations, not pooled into the balanced comparison.',
                            'Failed orchestration status writes occurred outside the timed trials.',
                            'cold-20261111-211756 and cold-20261111-212549 each contain one never_foreground trial and are excluded entirely.',
                            'CPU preflight10.67% aborted before measured trials; final series passed refreshed three-sample checks.'])
    # Trace filenames are synthetic local basenames, not user photograph paths.
    output=ROOT/'.benchmarks/cold-start-comparison-2026-11-11.json'
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding='utf-8')
    print(output,output.stat().st_size,'bytes')
    print(json.dumps([dict(scope=r['cache_scope'],summary=r['summary']) for r in published],indent=2))


if __name__=='__main__': publish(sys.argv[1])
