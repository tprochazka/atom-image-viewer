#!/usr/bin/env python3
"""Compare paired baseline/optimized trials in one completed Measure-Startup report.

Both input files must contain the same report: rounds from separate runs are not
paired. New Measure reports record metadata.comparison_context from actual trial adapter,
window DPI, monitor and frozen profile evidence. Older reports lacking it are
incomparable and must not be retroactively augmented.
"""
import argparse
import json
import math
import random
import statistics
import sys
from pathlib import Path

METRICS = ('recognizableEndMs', 'readyEndMs')
FILES = ('fixture.jpg', 'fixture.png')
PROFILE = dict(renderer='Auto', fullscreen=True, ui_zoom=1.0, font_size=14.0, animate_opening=False, reduce_motion=True, auto_reveal_panels=False)

class Incomparable(ValueError):
    pass

def require(condition, message):
    if not condition:
        raise Incomparable(message)

def digest(value):
    return isinstance(value, str) and len(value) == 64 and all(c in '0123456789abcdefABCDEF' for c in value)

def valid_profile(settings):
    if not isinstance(settings, dict):
        return False
    for key, expected in PROFILE.items():
        value = settings.get(key)
        if isinstance(expected, bool):
            if type(value) is not bool or value != expected:
                return False
        elif isinstance(expected, float):
            if type(value) not in (int, float) or not math.isfinite(value) or value != expected:
                return False
        elif type(value) is not type(expected) or value != expected:
            return False
    return True

def known_hash(report, role):
    try:
        matches = [x['sha256'] for x in report['metadata']['before']['apps'] if x.get('name') == role]
        return matches[0] if len(matches) == 1 and digest(matches[0]) else None
    except (TypeError, KeyError, AttributeError):
        return None

def percentile(values, q):
    data = sorted(values)
    return data[max(0, math.ceil(q * len(data)) - 1)]

def compare(baseline, candidate):
    require(baseline == candidate, 'Inputs must be the same paired report; separate runs are not paired.')
    report = baseline
    m = report.get('metadata', {})
    require(m.get('mode') == 'Measure' and m.get('operator_asserts_pilot_verified') is True, 'Completed Measure and verified Pilot required.')
    require(m.get('artifacts_unchanged') is True and not m.get('aborted'), 'Run incomplete, aborted, or artifacts changed.')
    require(all(m.get('after', {}).get(k) == m.get('before', {}).get(k) and k in m.get('before', {}) for k in ('apps', 'fixtures', 'packages')), 'Executable, fixture, or package evidence changed or is missing.')
    require(m.get('cold') is False and bool(m.get('cache')), 'Cache regime missing or unsupported.')
    cpu_preflight = m.get('cpu_preflight_average')
    require(type(cpu_preflight) in (int, float) and math.isfinite(cpu_preflight) and 0 <= cpu_preflight <= 10, 'CPU preflight missing or outside quiet-machine range.')
    require(m.get('monitor_unchanged') is True, 'Monitor changed or was not verified.')
    for key in ('dpi_awareness', 'monitor_width', 'monitor_height', 'monitor_nominal_refresh_hz', 'os', 'cpu'):
        require(bool(m.get(key)), 'Missing environment: ' + key)
    ctx = m.get('comparison_context', {})
    for key in ('renderer', 'profile', 'monitor_id', 'dpi_scale', 'animations'):
        x = ctx.get(key, {})
        require(isinstance(x, dict) and x.get('baseline') is not None and x.get('baseline') != '' and x.get('baseline') == x.get('optimized'), 'Missing or mismatched attested context: ' + key)
    before = m.get('before', {})
    apps = {x.get('name'): x for x in before.get('apps', [])}
    require(set(apps) in ({'baseline', 'optimized'}, {'baseline', 'optimized', 'xnview'}), 'Invalid planned application set.')
    require(valid_profile(ctx['profile']['baseline']) and valid_profile(ctx['profile']['optimized']), 'Invalid performance profile.')
    profiles = {x.get('name'): x for x in before.get('profiles', [])}
    for role in ('baseline', 'optimized'):
        profile = profiles.get(role, {})
        require(digest(profile.get('sha256')) and valid_profile(profile.get('settings')), 'Unverified initial profile: ' + role)
    fixtures = {x.get('name'): x.get('sha256') for x in before.get('fixtures', [])}
    require(all(digest(fixtures.get(f)) for f in FILES), 'Fixture hashes missing.')
    require(all(digest(apps.get(a, {}).get('sha256')) and apps[a].get('exists') is True for a in ('baseline', 'optimized')), 'Executable hashes missing.')
    runs = m.get('runs')
    require(type(runs) is int and runs >= 10, 'At least 10 paired samples required.')
    trials = report.get('trials', [])
    require(isinstance(trials, list), 'Missing trials.')
    rows = {}
    # Validate the full planned set, including XnView and warmups: partial checkpoints cannot pass.
    for t in trials:
        require(isinstance(t, dict), 'Invalid trial.')
        app, f, rnd = t.get('app'), t.get('file'), t.get('round')
        require(app in apps and f in FILES and type(rnd) is int and 0 <= rnd <= runs, 'Unexpected trial.')
        key = (app, f, rnd)
        require(key not in rows, 'Duplicate trial.')
        require(t.get('warmup') is (rnd == 0) and t.get('phase') == ('warmup' if rnd == 0 else 'repeated'), 'Invalid trial phase.')
        require(t.get('cache') == m['cache'] and t.get('cold') is False, 'Cache mismatch.')
        result = t.get('result', {})
        require(result.get('status') == 'valid', 'Invalid trial status.')
        for metric in METRICS:
            v = result.get(metric)
            require(type(v) in (int, float) and math.isfinite(v) and v >= 0, 'Missing or invalid metric: ' + metric)
        if app in ('baseline', 'optimized'):
            for phase in ('profile_before', 'profile_after'):
                profile = t.get(phase) or {}
                settings = profile.get('settings') or {}
                require(digest(profile.get('sha256')) and valid_profile(settings), 'Missing or changed trial performance profile: ' + phase)
            adapter = t.get('adapter') or {}
            renderer = '|'.join(str(adapter.get(k) or '') for k in ('name', 'backend', 'device_type'))
            require(all(adapter.get(k) for k in ('name', 'backend', 'device_type')) and renderer == ctx['renderer'][app], 'Missing or changed trial renderer.')
            require(type(result.get('windowDpi')) is int and result['windowDpi'] > 0 and result['windowDpi'] / 96 == ctx['dpi_scale'][app], 'Missing or changed window DPI.')
        rows[key] = result
    require(len(rows) == len(apps) * len(FILES) * (runs + 1), 'Incomplete trial set.')
    cases = []
    rng = random.Random(4711)
    for f in FILES:
        for metric in METRICS:
            b = [rows['baseline', f, i][metric] for i in range(1, runs + 1)]
            c = [rows['optimized', f, i][metric] for i in range(1, runs + 1)]
            diff = [y - x for x, y in zip(b, c)]
            # Bootstrap the median of paired differences, retaining each randomized round.
            boot = [statistics.median(rng.choices(diff, k=runs)) for _ in range(10000)]
            lo, hi = percentile(boot, .025), percentile(boot, .975)
            median_diff = statistics.median(diff)
            status = 'regressed' if lo > 0 else ('inconclusive' if statistics.median(c) > statistics.median(b) else 'pass')
            cases.append(dict(fixture=f, metric=metric, samples=runs, baseline_median_ms=statistics.median(b), candidate_median_ms=statistics.median(c), paired_median_difference_ms=median_diff, paired_bootstrap_95_ci_ms=[lo, hi], baseline_p95_ms=percentile(b, .95), candidate_p95_ms=percentile(c, .95), status=status))
    status = 'regressed' if any(x['status'] == 'regressed' for x in cases) else ('inconclusive' if any(x['status'] == 'inconclusive' for x in cases) else 'pass')
    return dict(status=status, baseline_exe_sha256=apps['baseline']['sha256'], candidate_exe_sha256=apps['optimized']['sha256'], fixture_sha256=fixtures, context=ctx, cases=cases, limitation='Pass is not proof of zero regression; confidence intervals and 10-sample P95 are noisy. Onscreen detector measures desktop composition, not physical photons. CPU-ready and upload are not present in this report and are not assessed.')

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--report-path', help='Single completed interleaved Measure report')
    p.add_argument('--baseline-report')
    p.add_argument('--candidate-report')
    p.add_argument('--output-path')
    args = p.parse_args()
    if args.report_path:
        if args.baseline_report or args.candidate_report:
            p.error('Use --report-path or both report arguments, not both forms.')
        args.baseline_report = args.candidate_report = args.report_path
    elif not args.baseline_report or not args.candidate_report:
        p.error('Provide --report-path or both report arguments.')
    b = c = None
    try:
        b = json.loads(Path(args.baseline_report).read_text(encoding='utf-8-sig'))
        c = json.loads(Path(args.candidate_report).read_text(encoding='utf-8-sig'))
        result = compare(b, c)
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as e:
        result = dict(status='incomparable', reason=str(e))
        for field, value in (('baseline_exe_sha256', known_hash(b, 'baseline')), ('candidate_exe_sha256', known_hash(c, 'optimized'))):
            if value is not None:
                result[field] = value
    payload = json.dumps(result, indent=2, allow_nan=False)
    if args.output_path:
        output = Path(args.output_path).resolve()
        if output in (Path(args.baseline_report).resolve(), Path(args.candidate_report).resolve()):
            print('Refusing to overwrite an input report.', file=sys.stderr)
            return 2
        output.write_text(payload + '\n', encoding='utf-8')
    print(payload)
    return {'pass': 0, 'regressed': 1, 'inconclusive': 1, 'incomparable': 2}[result['status']]

if __name__ == '__main__':
    sys.exit(main())

