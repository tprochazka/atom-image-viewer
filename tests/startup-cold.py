"""Offline provenance tests: no process launch, cache change, or desktop access."""
import copy
import importlib.util
import json
import sys
import tempfile
from pathlib import Path

SCRIPTS=Path(__file__).resolve().parents[1]/'scripts/startup-bench'
sys.path.insert(0,str(SCRIPTS))
spec=importlib.util.spec_from_file_location('cold',SCRIPTS/'summarize_cold.py')
cold=importlib.util.module_from_spec(spec)
spec.loader.exec_module(cold)

def make_record(file,state,base,pid):
    purged=state=='standby-purged-attempt'
    end=350 if purged else 330
    result=dict(status='valid',launchQpc=base,qpcFrequency=1000,processId=pid,
                beforeLaunchBeginQpc=base-100 if purged else 0,beforeLaunchEndQpc=base-10 if purged else 0,
                readyStartMs=end-50,readyEndMs=end)
    purge=None
    if purged:
        purge=dict(success=True,steps=[dict(argument='-Es',exit_code=0,begin_qpc=base-90,end_qpc=base-80),
                                      dict(argument='-Et',exit_code=0,begin_qpc=base-70,end_qpc=base-60)],
                   standby_purge_end_qpc=base-60,image_prewarm=dict(bytes=100,begin_qpc=base-50,end_qpc=base-20))
    trial=dict(app='current',file=file,round=1,cache_state=state,result=result,purge=purge,
               trace=f'{pid}.json',purge_to_launch_ms=60 if purged else None,prepared_action_to_launch_ms=10 if purged else None)
    main=9 if purged else 4
    events=[]
    def event(name,time,phase='i',scope=0):
        events.append(dict(name=name,target='application',phase=phase,scope_id=scope,thread='worker',request_id=0,qpc_ticks=base+time))
    event('main_entry',main)
    event('framework_run_begin',10)
    event('creation_context_ready',300)
    event('first_photo_paint_enqueued',320)
    event('media_load',10,'B',1)
    event('media_load',60,'E',1)
    return trial,dict(pid=pid,qpc_frequency=1000,main_qpc_ticks=base+main,framework_scopes_enabled=False,dropped_count=0,events=events)

with tempfile.TemporaryDirectory() as temporary:
    directory=Path(temporary)
    raw=dict(metadata=dict(mode='Measure',runs=1,artifacts_unchanged=True,cold_verified=False,
                           controller_and_viewer_elevated=True,plan=dict(cache_scope='ApplicationOnly',apps=[dict(name='current')],
                           fixtures=[dict(path='fixture.jpg',bytes=100),dict(path='fixture.png',bytes=100)])),trials=[])
    for index,(file,state) in enumerate((file,state) for file in ('fixture.jpg','fixture.png') for state in ('standby-purged-attempt','warm-after-purge')):
        trial,trace=make_record(file,state,1000+index*1000,100+index)
        raw['trials'].append(trial)
        (directory/trial['trace']).write_text(json.dumps(trace),encoding='utf-8')
    def analyze(value):
        (directory/'results.json').write_text(json.dumps(value),encoding='utf-8')
        return cold.analyze(directory)
    actual=analyze(raw)
    assert actual['cold_verified'] is False
    assert actual['paired'][0]['purged_minus_warm_median_ms']['launch_to_main_ms']==5
    assert actual['summary'][0]['n']==1
    for mutation in ('failed_purge','reversed_flags','missing_image_control','changed_files','warm_callback','incomplete','wrong_scope'):
        invalid=copy.deepcopy(raw)
        if mutation=='failed_purge': invalid['trials'][0]['purge']['success']=False
        if mutation=='reversed_flags': invalid['trials'][0]['purge']['steps'].reverse()
        if mutation=='missing_image_control': del invalid['trials'][0]['purge']['image_prewarm']
        if mutation=='changed_files': invalid['metadata']['artifacts_unchanged']=False
        if mutation=='warm_callback': invalid['trials'][1]['result']['beforeLaunchEndQpc']=1999
        if mutation=='incomplete': invalid['trials'].pop()
        if mutation=='wrong_scope': invalid['metadata']['plan']['cache_scope']='ApplicationAndImage'
        try: analyze(invalid)
        except ValueError: pass
        else: raise AssertionError(f'Invalid cold evidence accepted: {mutation}')
    both=copy.deepcopy(raw)
    both['metadata']['plan']['cache_scope']='ApplicationAndImage'
    for t in both['trials']:
        if t['purge']: del t['purge']['image_prewarm']
    assert analyze(both)['cache_scope']=='ApplicationAndImage'
    external=copy.deepcopy(raw)
    external['metadata']['plan']['apps']=[dict(name='xnview',supports_trace=False)]
    for t in external['trials']:
        t['app']='xnview';t['trace']=None
    measured=analyze(external)
    assert measured['summary'][0]['medians']['launch_to_main_ms'] is None
    assert measured['paired'][0]['purged_minus_warm_median_ms']['visibility_upper_ms']==20
    external['trials'][0]['trace']='fabricated.json'
    try: analyze(external)
    except ValueError: pass
    else: raise AssertionError('Fabricated external application instrumentation accepted')
print('Cold pair timing, purge/prewarm provenance, refusal of false cold/warm claims: passed.')
