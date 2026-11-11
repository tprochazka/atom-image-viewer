"""Summarize QPC-aligned startup traces; nested durations are inclusive, never summed."""
import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path


def intervals(trace, launch, diagnostics=None):
    stacks = defaultdict(list)
    result = []
    scale = 1000 / trace['qpc_frequency']
    for event in sorted(trace['events'], key=lambda e: e['qpc_ticks']):
        key = (event['thread'], event['scope_id'])
        time = (event['qpc_ticks'] - launch) * scale
        if event['phase'] == 'B':
            stacks[key].append((time, event))
        elif event['phase'] == 'E':
            if not stacks[key]:
                raise ValueError(f'Unmatched scope end: {key}')
            start, begin = stacks[key].pop()
            if any(begin.get(field) != event.get(field) for field in ('name', 'target', 'request_id')):
                raise ValueError(f'Mismatched scope identity: {key}')
            result.append(dict(name=begin['name'], target=begin['target'], thread=begin['thread'],
                               request_id=begin.get('request_id'), start_ms=start,
                               end_ms=time, duration_ms=time-start))
    if diagnostics is not None:
        diagnostics['unclosed_at_shutdown'] = [begin['name'] for stack in stacks.values() for _, begin in stack]
    return sorted(result, key=lambda span: span['start_ms'])


def summarize(directory):
    directory = Path(directory)
    raw = json.loads((directory / 'results.json').read_text(encoding='utf-8-sig'))
    groups = defaultdict(list)
    profiles = []
    for trial in raw['trials']:
        if trial['warmup'] or trial['result']['status'] != 'valid':
            continue
        groups[(trial['app'], trial['file'])].append(trial)
        if not trial['trace']:
            continue
        trace = json.loads((directory / trial['trace']).read_text(encoding='utf-8-sig'))
        launch = trial['result']['launchQpc']
        scale = 1000 / trace['qpc_frequency']
        marks = {}
        for e in sorted(trace['events'], key=lambda event: event['qpc_ticks']):
            if e['phase'] == 'i':
                marks.setdefault(e['name'], (e['qpc_ticks']-launch)*scale)
        diagnostics = {}
        spans = intervals(trace, launch, diagnostics)
        profiles.append(dict(file=trial['file'], round=trial['round'], marks_ms=marks,
                             spans=spans, diagnostics=diagnostics, result=trial['result']))
    summary = []
    for (app, file), trials in sorted(groups.items()):
        summary.append(dict(app=app, file=file, n=len(trials),
                            lower_median_ms=statistics.median(t['result']['readyStartMs'] for t in trials),
                            upper_median_ms=statistics.median(t['result']['readyEndMs'] for t in trials)))
    by_file = {}
    for file in sorted({p['file'] for p in profiles}):
        selected = [p for p in profiles if p['file'] == file]
        marks = {name: statistics.median(p['marks_ms'][name] for p in selected if name in p['marks_ms'])
                 for name in selected[0]['marks_ms']}
        names = {s['name'] for p in selected for s in p['spans']}
        phases = []
        for name in sorted(names):
            # First invocation per trial: subsequent redraws/prefetches are separate work.
            first = [next((s for s in p['spans'] if s['name'] == name), None) for p in selected]
            first = [s for s in first if s]
            phases.append(dict(name=name, n=len(first),
                               start_median_ms=statistics.median(s['start_ms'] for s in first),
                               end_median_ms=statistics.median(s['end_ms'] for s in first),
                               duration_median_ms=statistics.median(s['duration_ms'] for s in first)))
        by_file[file] = dict(n=len(selected), marks_median_ms=marks, first_scopes=phases)
    output = dict(metadata=raw['metadata'], visibility=summary, phases=by_file, trials=profiles,
                  note='Warm repeated processes; animation disabled. Inclusive CPU wall scopes overlap. QPC-aligned desktop capture brackets are not photon timestamps or GPU execution timings.')
    (directory / 'summary.json').write_text(json.dumps(output, indent=2), encoding='utf-8')
    print(json.dumps(dict(visibility=summary, phases=by_file), indent=2))


if __name__ == '__main__':
    summarize(sys.argv[1])
