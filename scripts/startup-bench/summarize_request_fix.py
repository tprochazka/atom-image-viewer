"""Compare original startup, dedup alone, and dedup with the smaller DX12 heap."""
import json
import statistics as stats
import sys
from collections import defaultdict
from pathlib import Path
from summarize_phases import intervals

ROOT = Path(__file__).resolve().parents[2]


def summarize(directory):
    directory = Path(directory)
    raw = json.loads((directory/'results.json').read_text(encoding='utf-8-sig'))
    if raw['metadata']['mode'] != 'Measure':
        raise ValueError('Pilot timings must not be published as a completed performance comparison')
    groups = defaultdict(list)
    profiles = defaultdict(list)
    traces = []
    for t in raw['trials']:
        if t['result']['status'] != 'valid':
            raise ValueError('Invalid trial in completed comparison')
        if t['warmup']:
            continue
        groups[(t['app'],t['file'])].append(t['result'])
        if not t['trace']:
            continue
        trace = json.loads((directory/t['trace']).read_text(encoding='utf-8'))
        if trace['dropped_count'] or trace['pid'] != t['result']['processId'] or trace['qpc_frequency'] != t['result']['qpcFrequency']:
            raise ValueError('Trace provenance failure')
        diagnostics = {}
        spans = intervals(trace,t['result']['launchQpc'],diagnostics)
        if diagnostics['unclosed_at_shutdown']:
            raise ValueError('Unbalanced trace')
        marks = {}
        accepted=[]
        ready=[]
        for e in sorted(trace['events'],key=lambda e:e['qpc_ticks']):
            if e['phase']!='i':
                continue
            time=(e['qpc_ticks']-t['result']['launchQpc'])*1000/trace['qpc_frequency']
            marks.setdefault(e['name'],time)
            if e['name']=='media_ready_accepted': accepted.append(e['request_id'])
            if e['name']=='photo_ready_channel_send': ready.append(dict(id=e['request_id'],time_ms=time))
        values={
            'framework_to_context_ms':marks['creation_context_ready']-marks['framework_run_begin'],
            'first_ui_to_photo_ms':marks['first_photo_paint_enqueued']-marks['first_ui_begin'],
            'photo_paint_from_launch_ms':marks['first_photo_paint_enqueued'],
        }
        for name in ['ID3D12Device::create_device','ID3D12Device::CreateDescriptorHeap','request_device','create_render_pipeline','media_load','viewer_construct']:
            values[name]=next(s['duration_ms'] for s in spans if s['name']==name)
        present=next(s for s in spans if s['name']=='present' and s['start_ms']>=marks['first_photo_paint_enqueued'])
        values['photo_present_from_launch_ms']=present['end_ms']
        record=dict(app=t['app'],file=t['file'],round=t['round'],metrics=values,marks=marks,accepted_ids=accepted,ready=ready,photo_present=present)
        traces.append(record)
        profiles[(t['app'],t['file'])].append(record)
    summary=[]
    for (app,file),items in sorted(groups.items()):
        summary.append(dict(app=app,file=file,n=len(items),lower_median_ms=stats.median(t['readyStartMs'] for t in items),upper_median_ms=stats.median(t['readyEndMs'] for t in items),bracket_median_ms=stats.median(t['readyEndMs']-t['readyStartMs'] for t in items)))
    phase_summary=[]
    for (app,file),items in sorted(profiles.items()):
        phase_summary.append(dict(app=app,file=file,n=len(items),metrics={key:stats.median(t['metrics'][key] for t in items) for key in items[0]['metrics']},accepted_ids=sorted({i for t in items for i in t['accepted_ids']})))
    metadata=raw['metadata']
    for app in metadata['apps']:
        app.pop('config',None)
        app['exe']=app['name']+'/ATomImageViewer.exe'
    result=dict(metadata=metadata,visibility=summary,phases=phase_summary,profiled_trials=traces,
                trials=[dict(app=t['app'],file=t['file'],round=t['round'],warmup=t['warmup'],result=t['result']) for t in raw['trials']],
                note='Warm repeated fresh processes; animation disabled. CPU inclusive wall scopes, not GPU execution or photon timestamps. Diagnostic old/new heap comparison uses the same executable with feature-gated benchmark override.')
    output=ROOT/'.benchmarks/startup-request-fix-2026-11-11.json'
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding='utf-8')
    print(json.dumps(dict(visibility=summary,phases=phase_summary),indent=2))
    print(output)


if __name__=='__main__': summarize(sys.argv[1])
