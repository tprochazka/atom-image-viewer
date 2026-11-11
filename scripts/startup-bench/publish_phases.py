"""Create a compact, path-sanitized project record from a completed phase summary."""
import json
import statistics as stats
import sys
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def publish(directory):
    source = json.loads((Path(directory) / 'summary.json').read_text(encoding='utf-8'))
    raw = json.loads((Path(directory) / 'results.json').read_text(encoding='utf-8-sig'))
    metadata = source['metadata']
    for app in metadata['apps']:
        app.pop('config', None)
        app['exe'] = app['name'] + '/ATomImageViewer.exe'
    measurements = []
    for trial in source['trials']:
        spans, marks = trial['spans'], trial['marks_ms']

        def first(name):
            return next(s for s in spans if s['name'] == name)

        paint = marks['first_photo_paint_enqueued']
        present = next(s for s in spans if s['name'] == 'present' and s['start_ms'] >= paint)
        uploads = [s for s in spans if s['name'] == 'write_texture' and paint <= s['start_ms'] <= present['end_ms']]
        fields = dict(
            launch_to_main=marks['main_entry'],
            main_to_framework=marks['framework_run_begin']-marks['main_entry'],
            framework_to_context=marks['creation_context_ready']-marks['framework_run_begin'],
            context_to_photo=paint-marks['creation_context_ready'],
            first_ui_to_photo=paint-marks['first_ui_begin'],
            paint_to_present=present['end_ms']-paint,
            present_from_launch=present['end_ms'],
            present_to_capture_upper=trial['result']['readyEndMs']-present['end_ms'],
            texture_write_cpu=sum(s['duration_ms'] for s in uploads),
            decode_ready=marks['photo_ready_channel_send'],
            decode_headroom=marks['creation_context_ready']-marks['photo_ready_channel_send'],
            restore_after_paint=marks['first_ui_restore_paint']-paint,
        )
        for name in ('settings_load', 'viewer_construct', 'media_load', 'pixel_decode',
                     'rgba_conversion', 'colorimage_conversion', 'metadata_read',
                     'RenderState::create', 'ID3D12Device::create_device', 'request_device',
                     'create_render_pipeline', 'texture_register_cpu'):
            fields[name] = first(name)['duration_ms']
        retained = {key for key in fields if any(s['name'] == key for s in spans)}
        compact = [s for s in spans if s['name'] in retained and s['start_ms'] < present['end_ms']]
        raw_trial = next(t for t in raw['trials'] if t['app'] == 'profiled_on' and t['round'] == trial['round'] and t['file'] == trial['file'])
        trace = json.loads((Path(directory) / raw_trial['trace']).read_text(encoding='utf-8'))
        request_events = [dict(name=e['name'], request_id=e['request_id'], time_ms=(e['qpc_ticks']-trial['result']['launchQpc'])*1000/trace['qpc_frequency'])
                          for e in sorted(trace['events'], key=lambda event: event['qpc_ticks'])
                          if e['phase'] == 'i' and e['name'] in ('cache_hit','photo_ready_channel_send','media_ready_accepted','first_ui_begin','first_photo_paint_enqueued')]
        measurements.append(dict(file=trial['file'], round=trial['round'], metrics_ms=fields, request_events=request_events,
                                 marks_ms=marks, selected_scopes=compact, photo_present=present,
                                 texture_writes=uploads, result=trial['result'], diagnostics=trial['diagnostics']))
    labels = [
        ('Spuštění procesu → main', 'launch_to_main'),
        ('main → zahájení eframe', 'main_to_framework'),
        ('eframe → hotový kontext okna a rendereru', 'framework_to_context'),
        ('↳ RenderState::create (součást předchozího úseku)', 'RenderState::create'),
        ('↳ Vytvoření zařízení D3D12 při enumeraci', 'ID3D12Device::create_device'),
        ('↳ request_device: fronta, paměť, interní prostředky', 'request_device'),
        ('↳ Vytvoření render pipeline', 'create_render_pipeline'),
        ('Konstrukce Viewer / nastavení stylů a workerů', 'viewer_construct'),
        ('Hotový kontext → příprava prvního snímku s fotkou', 'context_to_photo'),
        ('↳ První UI snímek → převzetí fotky v dalším snímku', 'first_ui_to_photo'),
        ('Příprava fotky → konec CPU volání present', 'paint_to_present'),
        ('↳ CPU write_texture ve snímku s fotkou', 'texture_write_cpu'),
        ('CPU present → horní mez desktop detekce (obsahuje měřicí prodlevu)', 'present_to_capture_upper'),
        ('Souběžně: kompletní načtení a příprava obrázku', 'media_load'),
        ('↳ Dekódování pixelů', 'pixel_decode'),
        ('↳ Převod do RGBA', 'rgba_conversion'),
        ('↳ Převod do egui ColorImage', 'colorimage_conversion'),
        ('↳ Načtení metadat', 'metadata_read'),
        ('Načtení nastavení', 'settings_load'),
        ('Zpoždění tlačítka H od přípravy fotky', 'restore_after_paint'),
    ]
    report = []
    for label, key in labels:
        row = dict(label=label, key=key)
        for file, prefix in [('fixture.jpg', 'jpeg'), ('fixture.png', 'png')]:
            row[prefix+'_ms'] = stats.median(t['metrics_ms'][key] for t in measurements if t['file'] == file)
        report.append(row)
    result = dict(metadata=metadata, visibility=source['visibility'], report_phases=report,
                  trials=measurements, all_trace_scopes_balanced=all(not t['diagnostics']['unclosed_at_shutdown'] for t in measurements),
                  all_requested_photo_ready_before_context=all(t['metrics_ms']['decode_headroom'] > 0 for t in measurements),
                  visibility_trials=[dict(app=t['app'],file=t['file'],round=t['round'],warmup=t['warmup'],result=t['result']) for t in raw['trials']],
                  interpretation='Hlavní kritická cesta vede přes vytvoření okna a DX12 rendereru. Požadovaná první fotka 12 MP JPEG/PNG je připravená ve všech 20 profilovaných bězích před dokončením grafického kontextu; oddělený prefetch další fotky pokračuje i potom. Běžný aktuální release měl medián horní meze zobrazení 362,34 ms JPEG a 363,82 ms PNG. Jde o měření při nekontrolované, zahřáté OS cache a vypnutých animacích.',
                  recommendations='První malá optimalizace k ověření: drain zpracovává knihovnu před media výsledky a při photo.is_none() znovu požádá o stejnou fotku. Připravený výsledek request 1 se tím stane zastaralý a request 2 se převezme až v dalším snímku, přibližně o 11 ms později. Zamezení duplicitě je konkrétní kandidát, ale jeho úspora ještě není změřena. Největší výzkumný prostor je příprava grafického backendu, zejména vytvoření D3D12 zařízení (~149–152 ms), request_device (~57–58 ms) a render pipeline (~39 ms). Změna DLL/dekodérů nebo další odkládání menu zde nemá doložený přínos: nastavení i konstrukce Viewer zabírají zlomky ms, dekódování už běží souběžně. Pro výrazně dřívější první fotku dává smysl samostatný prototyp náhledu před dokončením DX12, případně porovnání jiného lehkého rendereru; úspora zatím není změřena. Náhled podle rozlišení okna zůstává důležitý pro velké fotografie, ale samotné CPU předání této 48 MB textury trvalo jen přibližně 3 ms. Rozdíl skupinových mediánů horní meze mezi profilováním a stejným EXE bez záznamu byl +5,0 ms JPEG / +11,9 ms PNG; interval detekce je přibližně 50–60 ms, nelze z něj doložit malou přesnou regresi. Běžný release se proti předchozímu lišil +7,4 ms JPEG / −1,2 ms PNG, rovněž pod rozlišením detektoru.',
                  limitations=['CPU scope durations are inclusive wall intervals, not CPU utilization or GPU execution times.',
                               'External capture brackets are conservative software observation intervals, not physical photon timing.',
                               'Frozen control source 2038df3; current sources identified by hashes, built before the final documentation commit.',
                               '80 repeated valid trials plus 8 warmups; earlier failed never_foreground pilot excluded.',
                               'Isolated synthetic settings and images; no NAS or large real-user settings benchmark.'])
    output = ROOT / 'benchmarks/startup-phases-2026-11-11.json'
    output.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding='utf-8')
    jpeg = [t for t in measurements if t['file'] == 'fixture.jpg']
    median = stats.median(t['result']['readyEndMs'] for t in jpeg)
    sample = min(jpeg, key=lambda t: abs(t['result']['readyEndMs']-median))
    marks = sample['marks_ms']
    rows = [('Proces → main', 0, marks['main_entry'], '#8294b6'),
            ('Dekódování + příprava ∥', next(s['start_ms'] for s in sample['selected_scopes'] if s['name']=='media_load'), marks['photo_ready_channel_send'], '#42d6ae'),
            ('Okno a renderer', marks['framework_run_begin'], marks['creation_context_ready'], '#667eea')]
    for name, label in [('ID3D12Device::create_device','D3D12 zařízení'),('request_device','Fronta / prostředky'),('create_render_pipeline','Render pipeline')]:
        span = next(s for s in sample['selected_scopes'] if s['name']==name)
        rows.append((label,span['start_ms'],span['end_ms'],'#a38bea'))
    rows.extend([('Kontext → fotka do snímku', marks['creation_context_ready'], marks['first_photo_paint_enqueued'], '#f6bf5a'),
                 ('Fotka → CPU present',marks['first_photo_paint_enqueued'],sample['photo_present']['end_ms'],'#f59b68'),
                 ('Interval desktop detekce',sample['result']['readyStartMs'],sample['result']['readyEndMs'],'#4ebbea'),
                 ('Příprava tlačítka H',marks['first_ui_restore_paint'],marks['first_ui_restore_paint'],'#a0adbd')])
    svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 445" role="img"><title>Časová osa startu JPEG</title><desc>Jeden reprezentativní běh, souběžné a vnořené fáze se nesčítají. Desktop detekce je interval, ne okamžik fyzického zobrazení.</desc><rect width="1000" height="445" rx="12" fill="#101827"/><g font-family="Segoe UI,Arial,sans-serif" font-size="14" fill="#e6edf7">']
    svg.append(f'<text x="20" y="28" font-size="18">JPEG 12 MP · skutečný běh {sample["round"]} · animace vypnutá</text>')
    for tick in range(0,601,100):
        x=260+tick*1.15
        svg.append(f'<path d="M{x},46V402" stroke="#29364b"/><text x="{x}" y="65">{tick} ms</text>')
    for i,(label,start,end,color) in enumerate(rows):
        y=88+i*30
        svg.append(f'<text x="20" y="{y+14}">{escape(label)}</text><rect x="{260+start*1.15:.2f}" y="{y}" width="{max(3,(end-start)*1.15):.2f}" height="20" rx="3" fill="{color}"><title>{start:.2f}–{end:.2f} ms</title></rect>')
    svg.append('<text x="20" y="425" fill="#a8b8cf">Souběh decode / renderer je záměrný. Modrý interval zahrnuje nejistotu desktop capture.</text></g></svg>')
    (ROOT/'benchmarks/startup-phases-timeline-2026-11-11.svg').write_text(''.join(svg),encoding='utf-8')
    print(output, output.stat().st_size, 'bytes')
    print(json.dumps(report, ensure_ascii=True, indent=2))


if __name__ == '__main__':
    publish(sys.argv[1])
