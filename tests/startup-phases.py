"""Offline validation of nested/re-entered scope matching and launch alignment."""
import importlib.util
from pathlib import Path

path = Path(__file__).resolve().parents[1] / 'scripts/startup-bench/summarize_phases.py'
spec = importlib.util.spec_from_file_location('phases', path)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

def event(time, phase, scope, thread='main'):
    return dict(qpc_ticks=time, phase=phase, scope_id=scope, thread=thread,
                name=str(scope), target='test', request_id=0)

trace = dict(qpc_frequency=1000, events=[
    event(110, 'B', 1), event(120, 'B', 2), event(125, 'B', 3, 'worker'),
    event(130, 'E', 2), event(135, 'E', 3, 'worker'), event(140, 'E', 1),
    event(150, 'B', 1), event(160, 'E', 1), event(170, 'B', 4)
])
actual = module.intervals(trace, 100)
assert [(s['name'], s['start_ms'], s['duration_ms']) for s in actual] == [
    ('1', 10, 30), ('2', 20, 10), ('3', 25, 10), ('1', 50, 10)]
diagnostics = {}
module.intervals(trace, 100, diagnostics)
assert diagnostics['unclosed_at_shutdown'] == ['4']
for events in ([event(110, 'E', 1)], [event(110, 'B', 1), dict(event(120, 'E', 1), name='different')]):
    try:
        module.intervals(dict(qpc_frequency=1000, events=events), 100)
    except ValueError:
        pass
    else:
        raise AssertionError('Malformed scope accepted')
print('QPC alignment, overlapping threads, nested/re-entered scopes and incomplete shutdown scope: passed.')
