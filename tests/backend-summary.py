"""Offline PresentMon schema, PID, QPC and phase boundary checks."""
import csv
import importlib.util
import json
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location('summarize_backends', root / 'scripts/startup-bench/summarize_backends.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
with tempfile.TemporaryDirectory() as directory:
    p = Path(directory)
    (p / 'motion.json').write_text(json.dumps({'qpc_frequency': 1000, 'frames': [
        {'phase': 'zoom', 'qpc_ticks': 100}, {'phase': 'crossfade', 'qpc_ticks': 200},
        {'phase': 'complete', 'qpc_ticks': 300}]}))
    with (p / 'capture.csv').open('w', newline='') as f:
        w = csv.DictWriter(f, fieldnames=['ProcessID', 'SwapChainAddress', 'CPUStartQPC', 'DisplayLatency', 'DisplayedTime'])
        w.writeheader()
        for pid, swap, qpc, latency, duration in [(7, 'a', 110, 1, 10), (8, 'a', 110, 1, 10),
                                                  (7, 'a', 195, 1, 10), (7, 'b', 120, 1, 10),
                                                  (7, 'a', 130, 1, 10)]:
            w.writerow(dict(ProcessID=pid, SwapChainAddress=swap, CPUStartQPC=qpc,
                            DisplayLatency=latency, DisplayedTime=duration))
    trial = {'status': 'valid', 'presentmon_csv': 'capture.csv', 'presentmon_exit': 0,
             'motion': 'motion.json', 'process_id': 7}
    result = module.motion_summary(p, trial, 60)
    assert result['dominant_swapchain'] == 'a' and result['phases']['zoom']['n'] == 2, result
    assert module.percentiles([1, 2, 3])['p95_ms'] == 3
    trial['presentmon_exit'] = 1
    assert module.motion_summary(p, trial, 60)['status'] == 'unavailable_or_invalid_capture'
print('backend summary offline checks passed')
