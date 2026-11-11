"""Summarize validated startup brackets and QPC-aligned PresentMon intervals.

CPUStartQPC and MsBetweenPresents describe presents, not physical photon time.
Incomplete or unsupported captures are explicitly reported, never extrapolated.
"""
import csv
import json
import math
import statistics
import sys
from collections import defaultdict
from pathlib import Path


def percentiles(values):
    values = sorted(values)
    if not values:
        return None
    return {'n': len(values), 'median_ms': statistics.median(values),
            'p95_ms': values[math.ceil(.95 * len(values)) - 1], 'max_ms': values[-1]}


def motion_summary(directory, trial, refresh_hz):
    if trial['status'] != 'valid' or not trial.get('presentmon_csv') or trial.get('presentmon_exit') != 0:
        return {'status': 'unavailable_or_invalid_capture'}
    motion = json.loads((directory / trial['motion']).read_text(encoding='utf-8-sig'))
    frames = sorted(motion['frames'], key=lambda f: f['qpc_ticks'])
    phases = defaultdict(list)
    for frame in frames:
        phases[frame['phase']].append(frame['qpc_ticks'])
    # Use consecutive phase boundaries; omit final phase without a closing boundary.
    boundaries = []
    for frame in frames:
        if not boundaries or frame['phase'] != boundaries[-1][0]:
            boundaries.append((frame['phase'], frame['qpc_ticks']))
    # The final UI frame is a conservative end boundary for the final phase.
    boundaries.append((None, frames[-1]['qpc_ticks']))
    rows = []
    with (directory / trial['presentmon_csv']).open(encoding='utf-8-sig', newline='') as f:
        reader = csv.DictReader(f)
        required = {'ProcessID', 'SwapChainAddress', 'CPUStartQPC', 'DisplayLatency', 'DisplayedTime'}
        if not required.issubset(reader.fieldnames or []):
            return {'status': 'unsupported_csv_schema', 'columns': reader.fieldnames}
        for row in reader:
            try:
                if int(row['ProcessID']) != trial['process_id']:
                    continue
                qpc = int(row['CPUStartQPC'])
                latency, duration = float(row['DisplayLatency']), float(row['DisplayedTime'])
                if not all(math.isfinite(v) and v >= 0 for v in (latency, duration)) or duration == 0:
                    continue
                displayed = qpc + latency * motion['qpc_frequency'] / 1000
                for (name, start), (_, end) in zip(boundaries, boundaries[1:]):
                    if start <= displayed and displayed + duration * motion['qpc_frequency'] / 1000 <= end:
                        rows.append((row['SwapChainAddress'], name, duration))
                        break
            except (ValueError, TypeError, KeyError):
                continue
    counts = defaultdict(int)
    for swap, _, _ in rows:
        counts[swap] += 1
    if not counts:
        return {'status': 'no_correlated_presents'}
    dominant = max(counts, key=counts.get)
    samples = defaultdict(list)
    for swap, name, duration in rows:
        if swap == dominant:
            samples[name].append(duration)
    return {'status': 'ok', 'dominant_swapchain': dominant, 'swapchain_counts': dict(counts),
            'phases': {name: {**percentiles(values), 'over_1_5_refresh_count': sum(v > 1500 / refresh_hz for v in values), 'over_1_5_refresh_ratio': sum(v > 1500 / refresh_hz for v in values) / len(values)} if refresh_hz and refresh_hz > 0 else percentiles(values) for name, values in samples.items()},
            'note': 'DisplayedTime on dominant swapchain, PID/QPC aligned using DisplayLatency; phase-crossing frames omitted. ETW display timing is not physical photon measurement.'}



def summarize(directory):
    directory = Path(directory)
    raw = json.loads((directory / 'results.json').read_text(encoding='utf-8-sig'))
    groups = defaultdict(list)
    failures = []
    motions = []
    for trial in raw['trials']:
        if trial['kind'] == 'motion':
            motions.append({'backend': trial['backend'], **motion_summary(directory, trial, raw['metadata'].get('refresh_hz'))})
        elif trial['status'] != 'valid':
            failures.append({'backend': trial['backend'], 'file': trial['file'], 'round': trial['round'], 'status': trial['status']})
        elif not trial['warmup']:
            groups[(trial['backend'], trial['file'])].append(trial['result'])
    startup = []
    for (backend, file), results in sorted(groups.items()):
        startup.append({'backend': backend, 'file': file, 'n': len(results),
                        'ready_upper_ms': percentiles([r['readyEndMs'] for r in results]),
                        'ready_lower_ms': percentiles([r['readyStartMs'] for r in results])})
    summary = {'metadata': raw['metadata'], 'startup': startup, 'failures': failures, 'motion': motions,
               'note': 'Fresh processes, uncontrolled cache. Desktop ownership capture brackets are not photon times. Software is a CPU adapter, not a separate software renderer.'}
    (directory / 'summary.json').write_text(json.dumps(summary, indent=2), encoding='utf-8')
    print(json.dumps({'startup': startup, 'failures': failures, 'motion': motions}, indent=2))


if __name__ == '__main__':
    summarize(sys.argv[1])
