"""Validate prepared cold/warm pairs without claiming verified per-file residency."""
import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path
from summarize_phases import intervals


def analyze(directory):
    directory = Path(directory)
    raw = json.loads((directory/'results.json').read_text(encoding='utf-8-sig'))
    metadata = raw['metadata']
    if not metadata.get('artifacts_unchanged'):
        raise ValueError('Target files changed or final verification is missing')
    if metadata.get('cold_verified') or not metadata.get('controller_and_viewer_elevated'):
        raise ValueError('Unexpected cache/elevation claim for this protocol')
    scope = metadata['plan']['cache_scope']
    if scope not in ('ApplicationOnly', 'ApplicationAndImage'):
        raise ValueError('Unknown prepared cache scope')
    expected = metadata['runs']*len(metadata['plan']['apps'])*len(metadata['plan']['fixtures'])*2
    if len(raw['trials']) != expected:
        raise ValueError('Incomplete cold/warm series')
    groups, pairs = defaultdict(list), defaultdict(dict)
    details = []
    fixture_sizes = {Path(f['path'].replace('\\','/')).name:f['bytes'] for f in metadata['plan']['fixtures']}
    apps = {app['name']:app for app in metadata['plan']['apps']}
    for trial in raw['trials']:
        result, state = trial['result'], trial['cache_state']
        if result['status'] != 'valid':
            raise ValueError('Invalid trial in series')
        if state not in ('standby-purged-attempt','warm-after-purge'):
            raise ValueError('Unknown cache state')
        if state == 'standby-purged-attempt':
            purge = trial.get('purge') or {}
            steps = purge.get('steps', [])
            if not purge.get('success') or [s['argument'] for s in steps] != ['-Es','-Et'] or any(s['exit_code'] != 0 for s in steps):
                raise ValueError('Cold label without successful ordered cache commands')
            begin, end = result['beforeLaunchBeginQpc'], result['beforeLaunchEndQpc']
            if not (0 < begin <= steps[0]['begin_qpc'] <= steps[0]['end_qpc'] <= steps[1]['begin_qpc'] <= steps[1]['end_qpc'] <= end <= result['launchQpc']):
                raise ValueError('Purge timestamps do not precede process launch')
            if purge['standby_purge_end_qpc'] != steps[-1]['end_qpc']:
                raise ValueError('Incorrect purge-completion timestamp')
            image = purge.get('image_prewarm')
            if scope == 'ApplicationOnly':
                if not image or image['bytes'] != fixture_sizes[trial['file']] or not (steps[-1]['end_qpc'] <= image['begin_qpc'] <= image['end_qpc'] <= end):
                    raise ValueError('Application-only control lacks deliberate image prewarm evidence')
            elif image:
                raise ValueError('Image was prewarmed in application-and-image cold mode')
        elif trial.get('purge') or result['beforeLaunchBeginQpc'] or result['beforeLaunchEndQpc']:
            raise ValueError('Warm trial unexpectedly invoked a cache callback')
        values = dict(
            launch_to_main_ms=None,framework_to_context_ms=None,requested_media_load_ms=None,photo_paint_enqueued_ms=None,
            visibility_lower_ms=result['readyStartMs'], visibility_upper_ms=result['readyEndMs'],
            visibility_interval_ms=result['readyEndMs']-result['readyStartMs'],
        )
        diagnostic, framework_scopes = {}, None
        if apps[trial['app']].get('supports_trace',trial['app']!='xnview'):
            if not trial['trace']: raise ValueError('Missing required application trace')
            trace = json.loads((directory/trial['trace']).read_text(encoding='utf-8-sig'))
            if trace['pid'] != result['processId'] or trace['qpc_frequency'] != result['qpcFrequency'] or trace['dropped_count']:
                raise ValueError('Startup trace provenance failed')
            marks = {}
            for event in sorted(trace['events'], key=lambda e:e['qpc_ticks']):
                if event['phase'] == 'i':
                    marks.setdefault(event['name'], (event['qpc_ticks']-result['launchQpc'])*1000/trace['qpc_frequency'])
            spans = intervals(trace,result['launchQpc'],diagnostic)
            media = next(s for s in spans if s['name'] == 'media_load')
            values.update(launch_to_main_ms=(trace['main_qpc_ticks']-result['launchQpc'])*1000/trace['qpc_frequency'],
                          framework_to_context_ms=marks['creation_context_ready']-marks['framework_run_begin'],
                          requested_media_load_ms=media['duration_ms'],photo_paint_enqueued_ms=marks['first_photo_paint_enqueued'])
            framework_scopes=trace['framework_scopes_enabled']
        elif trial.get('trace'):
            raise ValueError('External application unexpectedly claims an internal trace')
        if min(value for value in values.values() if value is not None) < 0 or (values['photo_paint_enqueued_ms'] is not None and values['photo_paint_enqueued_ms'] > values['visibility_upper_ms']):
            raise ValueError('Invalid clock alignment or capture before photo preparation')
        record=dict(app=trial['app'],file=trial['file'],round=trial['round'],cache_state=state,metrics=values,
                    purge_to_launch_ms=trial['purge_to_launch_ms'],prepared_action_to_launch_ms=trial['prepared_action_to_launch_ms'],
                    trace_diagnostics=diagnostic,framework_scopes_enabled=framework_scopes)
        details.append(record)
        groups[(trial['app'],trial['file'],state)].append(record)
        key=(trial['app'],trial['file'],trial['round'])
        if state in pairs[key]: raise ValueError('Duplicate pair member')
        pairs[key][state]=(record,result['launchQpc'])
    deltas = defaultdict(list)
    for (app,file,_),pair in pairs.items():
        if set(pair) != {'standby-purged-attempt','warm-after-purge'}:
            raise ValueError('Unmatched cold/warm pair')
        cold, warm = pair['standby-purged-attempt'], pair['warm-after-purge']
        if cold[1] >= warm[1]: raise ValueError('Warm process must follow its purged partner')
        deltas[(app,file)].append({key:cold[0]['metrics'][key]-warm[0]['metrics'][key] if cold[0]['metrics'][key] is not None and warm[0]['metrics'][key] is not None else None for key in cold[0]['metrics']})
    def median(values):
        values=[value for value in values if value is not None]
        return statistics.median(values) if values else None
    summary=[dict(app=app,file=file,cache_state=state,n=len(rows),medians={key:median(r['metrics'][key] for r in rows) for key in rows[0]['metrics']}) for (app,file,state),rows in sorted(groups.items())]
    paired=[dict(app=app,file=file,n=len(rows),purged_minus_warm_median_ms={key:median(row[key] for row in rows) for key in rows[0]}) for (app,file),rows in sorted(deltas.items())]
    return dict(mode=metadata['mode'],cache_scope=scope,cold_verified=False,target_file_residency_verified=False,
                summary=summary,paired=paired,trials=details,
                limitations=['The cache operations are global; active/shared pages and storage/driver caches may remain.',
                             'Both members use new elevated viewer processes; absolute times are not directly comparable to earlier non-elevated runs.',
                             'Launch-to-main includes loader, CRT, scheduling and faults before main; demand-paged code may load after main.',
                             'No ETW disk I/O or hard-fault timing collected. CPU wall spans overlap; capture is not physical photon timing.'])


if __name__ == '__main__':
    directory = Path(sys.argv[1])
    result = analyze(directory)
    (directory/'summary.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
    print(json.dumps(dict(summary=result['summary'],paired=result['paired']),indent=2))
