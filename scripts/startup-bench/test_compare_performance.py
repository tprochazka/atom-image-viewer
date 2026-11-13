import copy
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
import unittest
from compare_performance import compare, Incomparable, PROFILE

def report(delta=0):
    sha = 'A' * 64
    snapshot = {'apps': [{'name': a, 'exists': True, 'sha256': sha} for a in ('baseline', 'optimized', 'xnview')], 'fixtures': [{'name': f, 'sha256': sha} for f in ('fixture.jpg', 'fixture.png')], 'packages': [], 'profiles': [{'name': a, 'sha256': sha, 'settings': copy.deepcopy(PROFILE)} for a in ('baseline', 'optimized')]}
    ctx = {k: {'baseline': v, 'optimized': v} for k, v in {'renderer': 'GPU|Vulkan|DiscreteGpu', 'profile': copy.deepcopy(PROFILE), 'monitor_id': 'primary', 'dpi_scale': 1, 'animations': False}.items()}
    m = dict(cpu_preflight_average=3, mode='Measure', operator_asserts_pilot_verified=True, artifacts_unchanged=True, monitor_unchanged=True, before=snapshot, after=copy.deepcopy(snapshot), cold=False, cache='warm', dpi_awareness='per-monitor-v2', monitor_width=1920, monitor_height=1080, monitor_nominal_refresh_hz=60, os='Windows', cpu='CPU', runs=10, comparison_context=ctx)
    trials = []
    for a in ('baseline', 'optimized', 'xnview'):
        for f in ('fixture.jpg', 'fixture.png'):
            for n in range(11):
                value = 100 + n + (delta if a == 'optimized' else 0)
                trials.append(dict(app=a, file=f, round=n, warmup=n == 0, phase='warmup' if n == 0 else 'repeated', cache='warm', cold=False, adapter=dict(name='GPU', backend='Vulkan', device_type='DiscreteGpu'), profile_before=dict(sha256=sha, settings=copy.deepcopy(PROFILE)), profile_after=dict(sha256=sha, settings=copy.deepcopy(PROFILE)), result=dict(status='valid', windowDpi=96, recognizableEndMs=value, readyEndMs=value)))
    return dict(metadata=m, trials=trials)

class Tests(unittest.TestCase):
    def test_pass(self):
        r = report(-3)
        self.assertEqual(compare(r, r)['status'], 'pass')
    def test_regression(self):
        r = report(3)
        self.assertEqual(compare(r, r)['status'], 'regressed')
    def test_missing(self):
        r = report(); r['trials'].pop()
        with self.assertRaises(Incomparable): compare(r, r)
    def test_mismatch(self):
        r = report(); r['metadata']['comparison_context']['renderer']['optimized'] = 'software'
        with self.assertRaises(Incomparable): compare(r, r)
    def test_nan(self):
        r = report(); r['trials'][0]['result']['readyEndMs'] = float('nan')
        with self.assertRaises(Incomparable): compare(r, r)
    def test_benign_saved_profile_changes(self):
        r = report(-3)
        for t in r['trials']:
            if t['app'] != 'xnview':
                t['profile_after']['sha256'] = 'B' * 64
                t['profile_after']['settings']['favorites'] = ['example']
        r['metadata']['after']['profiles'][0]['sha256'] = 'B' * 64
        r['metadata']['after']['profiles'][0]['settings']['favorites'] = ['example']
        self.assertEqual(compare(r, r)['status'], 'pass')
    def test_critical_profile_change(self):
        r = report()
        r['trials'][0]['profile_after']['settings']['ui_zoom'] = 1.5
        with self.assertRaises(Incomparable): compare(r, r)
    def test_missing_legacy_profile_key(self):
        r = report()
        del r['trials'][0]['profile_after']['settings']['auto_reveal_panels']
        with self.assertRaises(Incomparable): compare(r, r)
    def test_two_app_complete(self):
        r = report(-3)
        r['metadata']['before']['apps'] = [x for x in r['metadata']['before']['apps'] if x['name'] != 'xnview']
        r['metadata']['after'] = copy.deepcopy(r['metadata']['before'])
        r['trials'] = [x for x in r['trials'] if x['app'] != 'xnview']
        self.assertEqual(compare(r, r)['status'], 'pass')
    def test_missing_adapter(self):
        r = report(); r['trials'][0]['adapter'] = None
        with self.assertRaises(Incomparable): compare(r, r)
    def test_distinct_reports(self):
        r = report(); s = report(); s['metadata']['runs'] = 11
        with self.assertRaises(Incomparable): compare(r, s)
    def test_invalid_cpu_and_boolean_numeric(self):
        for value in (None, True, float('nan'), -1, 11):
            r = report(); r['metadata']['cpu_preflight_average'] = value
            with self.assertRaises(Incomparable): compare(r, r)
        r = report(); r['trials'][0]['profile_after']['settings']['ui_zoom'] = True
        with self.assertRaises(Incomparable): compare(r, r)
    def test_cli_incomparable_preserves_hashes(self):
        r = report(); del r['metadata']['comparison_context']
        r['metadata']['before']['apps'][1]['sha256'] = 'B' * 64
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / 'input.json'
            output = Path(directory) / 'result.json'
            source.write_text(json.dumps(r), encoding='utf-8')
            process = subprocess.run([sys.executable, str(Path(__file__).with_name('compare_performance.py')), '--report-path', str(source), '--output-path', str(output)], capture_output=True, text=True)
            self.assertEqual(process.returncode, 2)
            data = json.loads(output.read_text(encoding='utf-8'))
            self.assertEqual(data['baseline_exe_sha256'], 'A' * 64)
            self.assertEqual(data['candidate_exe_sha256'], 'B' * 64)
    def test_wrapper_default_report_in_isolated_root(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            scripts = root / 'scripts'
            helper = scripts / 'startup-bench'
            helper.mkdir(parents=True)
            actual_scripts = Path(__file__).resolve().parent.parent
            shutil.copy2(actual_scripts / 'Compare-Performance.ps1', scripts)
            shutil.copy2(Path(__file__).with_name('compare_performance.py'), helper)
            source = root / 'input.json'
            r = report(); del r['metadata']['comparison_context']
            source.write_text(json.dumps(r), encoding='utf-8')
            process = subprocess.run(['powershell', '-NoProfile', '-File', str(scripts / 'Compare-Performance.ps1'), '-ReportPath', str(source)], capture_output=True, text=True)
            self.assertEqual(process.returncode, 2, process.stderr)
            result = root / '.local' / 'performance' / 'latest-comparison.json'
            self.assertEqual(json.loads(result.read_text(encoding='utf-8'))['status'], 'incomparable')
    def test_inconclusive(self):
        r = report()
        for t in r['trials']:
            if t['app'] == 'optimized' and t['round'] > 0:
                v = 100 + t['round'] + (3 if t['round'] <= 6 else -2)
                t['result']['readyEndMs'] = t['result']['recognizableEndMs'] = v
        self.assertEqual(compare(r, r)['status'], 'inconclusive')

if __name__ == '__main__': unittest.main()
