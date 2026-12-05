"""Publish synthetic renderer measurements without local profiles or raw ETW logs."""
import copy
import json
import statistics
import sys
from pathlib import Path

from summarize_backends import motion_summary, percentiles

ROOT = Path(__file__).resolve().parents[2]


def read(path):
    return json.loads(path.read_text(encoding='utf-8-sig'))


def phase_metrics(directory, trial):
    trace = read(directory / trial['trace'])
    result = trial['result']
    assert trace['pid'] == result['processId']
    assert trace['qpc_frequency'] == result['qpcFrequency']
    assert trace['dropped_count'] == 0
    events = trace['events']
    markers = {e['name']: e['qpc_ticks'] for e in events if e['phase'] == 'i'}
    scale = 1000 / trace['qpc_frequency']
    return {
        'launch_to_main_ms': (trace['main_qpc_ticks'] - result['launchQpc']) * scale,
        'framework_to_context_ms': (markers['creation_context_ready'] - markers['framework_run_begin']) * scale,
        'photo_paint_enqueued_ms': (markers['first_photo_paint_enqueued'] - result['launchQpc']) * scale,
    }


def publish(directory, pilot_directory):
    directory, pilot_directory = Path(directory), Path(pilot_directory)
    raw, pilot = read(directory / 'results.json'), read(pilot_directory / 'results.json')
    meta = raw['metadata']
    assert meta['mode'] == 'Measure' and meta['artifacts_unchanged']
    assert meta['cpu_preflight_average'] <= 10 and not meta['cold']
    assert pilot['metadata']['mode'] == 'Pilot' and pilot['metadata']['artifacts_unchanged']
    assert all(t['status'] == 'valid' for t in pilot['trials'])
    assert all(t['status'] == 'valid' for t in raw['trials'])
    startup = [t for t in raw['trials'] if t['kind'] == 'startup' and not t['warmup']]
    warmups = [t for t in raw['trials'] if t['kind'] == 'startup' and t['warmup']]
    motions = [t for t in raw['trials'] if t['kind'] == 'motion']
    assert len(startup) == (len(meta['backends']) + 1) * 2 * meta['runs']
    assert len(motions) == len(meta['backends']) * meta['motion_runs']
    rows, motion_rows, adapters = [], [], {}
    for backend in [*meta['backends'], 'production-control']:
        samples = [t for t in startup if t['backend'] == backend]
        actual = [read(directory / t['adapter']) for t in samples]
        assert all(a == actual[0] for a in actual)
        adapters[backend] = actual[0]
        if backend.startswith('software-'):
            assert actual[0]['device_type'] == 'Cpu'
        else:
            assert actual[0]['device_type'] != 'Cpu'
        for file in ['fixture.jpg', 'fixture.png']:
            group = [t for t in samples if t['file'] == file]
            assert len(group) == meta['runs']
            assert all(t['adapter_valid'] and t['trace_valid'] for t in group)
            metrics = [phase_metrics(directory, t) for t in group]
            rows.append(dict(backend=backend, file=file, n=len(group),
                visibility_upper_ms=percentiles([t['result']['readyEndMs'] for t in group]),
                visibility_lower_ms=percentiles([t['result']['readyStartMs'] for t in group]),
                single_positive_capture_count=sum(t['result']['captures'] == 1 for t in group),
                cpu_phase_medians={key: statistics.median(m[key] for m in metrics) for key in metrics[0]},
                samples=[dict(result=t['result'], cpu_phases=m) for t, m in zip(group, metrics)]))
    for trial in motions:
        assert trial['etw_valid'] and trial['motion_valid'] and trial['adapter_valid']
        assert read(directory / trial['adapter']) == adapters[trial['backend']]
        report = read(directory / trial['motion'])
        assert report['pid'] == trial['process_id']
        assert report['qpc_frequency'] == meta['qpc_frequency']
        assert report['frames'][-1]['phase'] == 'complete'
        assert all(a['qpc_ticks'] < b['qpc_ticks'] for a, b in zip(report['frames'], report['frames'][1:]))
        summary = motion_summary(directory, trial, meta['refresh_hz'])
        assert summary['status'] == 'ok'
        assert all(summary['phases'][p]['n'] >= 20 for p in ['zoom_pan', 'crossfade', 'slide'])
        motion_rows.append(dict(backend=trial['backend'], round=trial['round'],
            ui_frame_count=len(report['frames']), **summary))
    metadata = copy.deepcopy(meta)
    for field in ['exe', 'vcrt', 'presentmon', 'production_control', 'software_vulkan_icd']:
        value = metadata.get(field)
        if field == 'exe': metadata[field] = 'isolated experiment/ATomImageViewer.exe'
        elif field == 'vcrt':
            for item in value or []: item['path'] = Path(item['path']).name
        elif isinstance(value, dict) and 'path' in value:
            value['path'] = Path(value['path']).name
    out = dict(date='2026-11-11', status='completed',
        measured_startups=len(startup), startup_warmups=len(warmups),
        measured_motion_runs=len(motions), pilot_startups=sum(t['kind'] == 'startup' for t in pilot['trials']),
        pilot_motion_runs=sum(t['kind'] == 'motion' for t in pilot['trials']),
        metadata=metadata, adapters=adapters, startup=rows, motion=motion_rows,
        build_source_commit='ce37879',
        limitations=[
            'Fresh processes with uncontrolled warmed OS cache, no global cache eviction in this experiment.',
            'Startup values are upper bounds from positive desktop pixel capture; a first already-positive capture has lower bound zero.',
            'Startup opening animations disabled. Motion is a separate preloaded two-texture workload, not disk/decode navigation performance.',
            'DisplayedTime is an ETW-derived displayed-frame duration, not physical photon timing. UI CPU timestamps identify workload phases only.',
            'PresentMon documents less precise CPU/latency instrumentation for OpenGL/Vulkan runtime Other; do not interpret small differences as exact API rankings.',
            'The software CPU adapter still uses Windows graphics APIs and desktop composition; GPU desktop composition was not disabled.',
            'Monitor 2560x1440 at approximately60Hz; 4K and high-refresh behavior were not measured.',
            'Native Computer Use visual pilot failed on window identity and was reset; startup pixels, adapter identity and ETW are independent evidence.',
        ],
        exclusions=['One preflight attempt with CPU average12% stopped before launching a measured target.'],
        references=[
            'https://github.com/GameTechDev/PresentMon/blob/v2.6.0/README.md',
            'https://github.com/GameTechDev/PresentMon/blob/v2.6.0/README-ConsoleApplication.md',
            'https://github.com/gfx-rs/wgpu/blob/v30.0.1/wgpu-hal/src/gles/mod.rs',
        ])
    dest = ROOT / '.benchmarks/renderer-comparison-2026-11-11.json'
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(out, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print(dest)
    print(json.dumps({'startups': len(startup), 'motion_runs': len(motions)}, indent=2))


if __name__ == '__main__':
    publish(sys.argv[1], sys.argv[2])
