#!/usr/bin/env python3
"""Create and verify offline product-web assets from real offscreen captures."""
from __future__ import annotations
import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path, PurePosixPath
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
WEB = ROOT / 'web'
DATA = WEB / 'data'
SCENES = {
    'photo-strip': ('browse', 'Fotografie a filmový pás', 'Photo and filmstrip', 'Procházejte snímky s náhledy po ruce.', 'Browse your photos with thumbnails close at hand.'),
    'folder-grid': ('organize', 'Složky a galerie', 'Folders and gallery', 'Procházejte fotografie ve složkách a podsložkách.', 'Browse photos in folders and subfolders.'),
    'favorites-grid': ('organize', 'Oblíbené fotografie', 'Favorite photos', 'Mějte výběr fotografií pohromadě.', 'Keep a selection of photos together.'),
    'slideshow-mix': ('slideshow', 'Prezentace z více složek', 'Slideshow from multiple folders', 'Nastavte váhy zdrojů prezentace.', 'Set the weights of slideshow sources.'),
    'crop': ('edit', 'Ořez fotografie', 'Crop a photo', 'Upravte výřez přímo v prohlížeči.', 'Adjust the crop in the viewer.'),
    'settings-dark': ('customize', 'Tmavý vzhled', 'Dark appearance', 'Přizpůsobte si prostředí prohlížeče.', 'Customize the viewer.'),
    'settings-light': ('customize', 'Světlý vzhled', 'Light appearance', 'Vyberte vzhled podle svých potřeb.', 'Choose the appearance that suits you.'),
    'settings-ocean': ('customize', 'Tmavý motiv s modrým akcentem', 'Dark theme with a blue accent', 'Nastavte barvu tmavého rozhraní.', 'Choose an accent for the dark interface.'),
    'settings-amber': ('customize', 'Světlý motiv s jantarovým akcentem', 'Light theme with an amber accent', 'Vyberte vlastní barvu světlého rozhraní.', 'Choose a custom accent for the light interface.'),
    'settings-privacy': ('privacy', 'Soukromí', 'Privacy', 'Chráněné složky a časové odemčení.', 'Protected folders and timed unlock.'),
    'settings-performance': ('customize', 'Výkon', 'Performance', 'Nastavení grafického rozhraní a cache.', 'Graphics and cache settings.'),
    'settings-shortcuts': ('customize', 'Klávesové zkratky', 'Keyboard shortcuts', 'Vyhledejte akci a nastavte si vlastní zkratky.', 'Find an action and assign your own shortcuts.'),
    'fullscreen-landscape': ('browse', 'Fotografie na celé obrazovce', 'Full-screen landscape', 'Prohlížejte fotografii bez rušivých prvků.', 'View a photo without distractions.'),
    'fullscreen-portrait': ('browse', 'Portrét na celé obrazovce', 'Full-screen portrait', 'Prohlížejte snímky na výšku.', 'View portrait photos.'),
    'installer': ('customize', 'Instalace aplikace', 'Install the application', 'Zvolte umístění a nastavení instalace.', 'Choose the installation location and options.'),
    'moving': ('organize', 'Přesun fotografie', 'Move a photo', 'Vyberte cílovou složku z posledních umístění.', 'Choose a destination from recent folders.'),
    'compare': ('organize', 'Porovnání při kolizi', 'Compare before replacing', 'Prohlédněte zdrojovou i cílovou fotografii před rozhodnutím.', 'Review both photos before choosing what to do.'),
}

def sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()

def inside(root: Path, value: str) -> Path:
    if not isinstance(value, str) or not value or '\\' in value or re.match(r'^[A-Za-z]:', value):
        raise ValueError(f'invalid relative path: {value!r}')
    rel = PurePosixPath(value)
    if rel.is_absolute() or any(p in ('.', '..') for p in rel.parts):
        raise ValueError(f'unsafe relative path: {value!r}')
    root = root.resolve()
    target = root.joinpath(*rel.parts).resolve()
    if not target.is_relative_to(root):
        raise ValueError(f'path escapes root: {value!r}')
    return target

def read_json(path: Path):
    return json.loads(path.read_text(encoding='utf-8'))

def emit(name: str, value, global_name: str, target=None):
    target = DATA if target is None else target
    target.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(value, ensure_ascii=False, indent=2) + '\n'
    (target / f'{name}.json').write_text(payload, encoding='utf-8')
    (target / f'{name}.js').write_text(f'window.{global_name} = {payload.rstrip()};\n', encoding='utf-8')

def photo_data(demo_root: Path, *, web_stage: Path | None = None, curated_only: bool = False):
    manifest = read_json(DATA / 'demo-photos.json')
    result = []
    known_demo_paths = set()
    for category in manifest['categories']:
        for photo in category['photos']:
            if photo.get('status') not in {'active', 'pending', 'excluded'}:
                raise ValueError(f'invalid photo status: {photo.get("id")}')
            if photo.get('status') != 'active':
                continue
            include_on_web = photo.get('includeOnWeb', False)
            if curated_only and not include_on_web:
                continue
            asset = photo.get('assetPath') or photo.get('localPath')
            asset_path = None
            web_path = None
            if asset:
                if asset.startswith('web/'):
                    asset_path = inside(ROOT, asset)
                    web_path = asset[4:]
                else:
                    asset_path = inside(WEB, asset)
                    web_path = asset
            demo = photo.get('demoPath') or photo.get('demoFolderPath')
            demo_path = inside(demo_root, demo)
            if demo_path in known_demo_paths:
                raise ValueError(f'duplicate demo path: {demo}')
            known_demo_paths.add(demo_path)
            expected = photo['sha256']
            if not re.fullmatch(r'[a-f0-9]{64}', expected):
                raise ValueError(f'invalid SHA-256: {photo["id"]}')
            try:
                actual = sha(demo_path)
            except FileNotFoundError:
                continue
            if actual != expected:
                raise ValueError(f'photo checksum mismatch: {photo["id"]}')
            if asset_path is not None and (web_stage is None or asset_path.exists()):
                if sha(asset_path) != expected:
                    raise ValueError(f'web photo checksum mismatch: {photo["id"]}')
            if not include_on_web:
                continue
            if web_path is None:
                raise ValueError(f'web photo lacks assetPath: {photo["id"]}')
            if web_stage is not None:
                staged_asset = inside(web_stage, web_path)
                staged_asset.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(demo_path, staged_asset)
                if sha(staged_asset) != expected:
                    raise ValueError(f'photo changed while copying: {photo["id"]}')
            title = photo['title']
            result.append({'id': photo['id'], 'category': category['id'], 'src': web_path,
                           'title': title if isinstance(title, dict) else {'cs': title, 'en': title},
                           'creator': photo['creator'], 'sourcePage': photo['sourcePage'],
                           'license': photo['license'], 'licenseUrl': photo['licenseUrl'], 'sha256': expected})
    return result


def prepare_web_photos(demo_root: Path):
    with tempfile.TemporaryDirectory(prefix='.web-photos-', dir=WEB) as directory:
        stage = Path(directory)
        photos = photo_data(demo_root, web_stage=stage, curated_only=True)
        for photo in photos:
            relative = photo['src']
            destination = inside(WEB, relative)
            destination.parent.mkdir(parents=True, exist_ok=True)
            inside(stage, relative).replace(destination)
        return photos

def source_hash():
    h = hashlib.sha256()
    source_files = list((ROOT / 'src').rglob('*.rs')) + list((ROOT / 'locales').rglob('*.ftl'))
    for path in sorted(source_files):
        relative = path.relative_to(ROOT).as_posix()
        h.update(relative.encode('utf-8') + b'\0')
        h.update(bytes.fromhex(sha(path)))
    return h.hexdigest()

def source_state():
    git = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    return {'gitHead': git, 'rustSourceSha256': source_hash(), 'photoIdentities': photo_identities()}

def photo_identities():
    manifest = read_json(DATA / 'demo-photos.json')
    return sorted([{'id': photo['id'], 'demoPath': photo['demoPath'], 'sha256': photo['sha256']}
                   for category in manifest['categories'] for photo in category['photos']
                   if photo.get('status') == 'active'], key=lambda photo: photo['id'])

def record_capture(raw_dir, expected_file):
    expected = read_json(expected_file)
    if source_state() != expected:
        raise ValueError('Git HEAD or Rust source changed during capture')
    manifest = raw_dir / 'manifest.json'
    rows = read_json(manifest)
    if len(rows) != len(SCENES) or {r['scene'] for r in rows} != set(SCENES):
        raise ValueError('capture manifest is incomplete')
    captures = {row['file']: sha(inside(raw_dir, row['file'])) for row in rows}
    record = {'gitHeadAtCapture': expected['gitHead'], 'rustSourceSha256AtCapture': expected['rustSourceSha256'],
              'photoIdentitiesAtCapture': expected['photoIdentities'],
              'capturedAtUtc': __import__('datetime').datetime.now(__import__('datetime').timezone.utc).isoformat(),
              'rawManifestSha256': sha(manifest), 'rawCaptureSha256': captures}
    (raw_dir / 'capture-provenance.json').write_text(json.dumps(record, indent=2) + '\n', encoding='utf-8')

def validate_photo_ids(rows):
    used = set()
    for row in rows:
        scene = row['scene'] if 'scene' in row else row['id']
        photo_ids = row.get('photoIds')
        if not isinstance(photo_ids, list) or any(not isinstance(photo_id, str) for photo_id in photo_ids):
            raise ValueError(f'capture photoIds must be a string array: {scene}')
        if len(photo_ids) != len(set(photo_ids)) or used.intersection(photo_ids):
            raise ValueError(f'photo is reused across product screenshots: {scene}')
        used.update(photo_ids)

def provenance(raw_manifest):
    git = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    result = {'gitHeadAtProcessing': git, 'rustSourceSha256AtProcessing': source_hash(),
              'rawManifestMtimeUtc': __import__('datetime').datetime.fromtimestamp(raw_manifest.stat().st_mtime, __import__('datetime').timezone.utc).isoformat(),
              'captureSourceVerified': False,
              'note': 'Processing-time source state does not establish which source produced this capture.'}
    sidecar = raw_manifest.with_name('capture-provenance.json')
    if sidecar.exists():
        captured = read_json(sidecar)
        if captured.get('photoIdentitiesAtCapture') != photo_identities():
            raise ValueError('capture photo identities differ from the active manifest; recapture required')
        if captured.get('rawManifestSha256') != sha(raw_manifest):
            raise ValueError('capture provenance does not match raw manifest')
        for name, digest in captured.get('rawCaptureSha256', {}).items():
            if sha(inside(raw_manifest.parent, name)) != digest:
                raise ValueError(f'capture provenance does not match raw image: {name}')
        if set(captured.get('rawCaptureSha256', {})) != {row['file'] for row in read_json(raw_manifest)}:
            raise ValueError('capture provenance is incomplete')
        result.update(captured)
        result['captureSourceVerified'] = True
        result['note'] = 'Source state was identical immediately before and after the capture command.'
    return result

def validate_capture_dimensions(rows):
    sizes = {(row['width'], row['height']) for row in rows}
    if len(sizes) != 1:
        raise ValueError(f'product screenshots must share one window size: {sorted(sizes)}')

def screenshot_data(raw_dir: Path, output_root: Path | None = None, english_raw_dir: Path | None = None):
    output_root = WEB if output_root is None else output_root
    raw_manifest = raw_dir / 'manifest.json'
    rows = read_json(raw_manifest)
    if not isinstance(rows, list) or {r['scene'] for r in rows} != set(SCENES) or len(rows) != len(SCENES):
        raise ValueError('raw manifest must contain each expected scene exactly once')
    validate_capture_dimensions(rows)
    captures = []
    prov = provenance(raw_manifest)
    if not prov['captureSourceVerified']:
        raise ValueError('capture lacks source and photo provenance; recapture required')
    validate_photo_ids(rows)
    english_rows = None
    english_prov = None
    if english_raw_dir is not None:
        english_manifest = english_raw_dir / 'manifest.json'
        english_rows = read_json(english_manifest)
        if not isinstance(english_rows, list) or {r['scene'] for r in english_rows} != set(SCENES) or len(english_rows) != len(SCENES):
            raise ValueError('English raw manifest must contain each expected scene exactly once')
        validate_capture_dimensions(english_rows)
        validate_photo_ids(english_rows)
        english_prov = provenance(english_manifest)
        if not english_prov['captureSourceVerified']:
            raise ValueError('English capture lacks source and photo provenance; recapture required')
        english_by_scene = {r['scene']: r for r in english_rows}
    for row in rows:
        scene = row['scene']
        photo_ids = row.get('photoIds')
        src = inside(raw_dir, row['file'])
        category, cs, en, dcs, den = SCENES[scene]
        output = output_root / 'assets' / 'screenshots' / f'{scene}.webp'
        thumb = output.with_name(f'{scene}-thumb.webp')
        output.parent.mkdir(parents=True, exist_ok=True)
        with Image.open(src) as original:
            if original.size != (row['width'], row['height']):
                raise ValueError(f'capture dimensions differ from manifest: {scene}')
            image = original.convert('RGB')
            image.thumbnail((1440, 1440), Image.Resampling.LANCZOS)
            image.save(output, 'WEBP', quality=88, method=6)
            image.thumbnail((480, 480), Image.Resampling.LANCZOS)
            image.save(thumb, 'WEBP', quality=82, method=6)
        capture = {'id': scene, 'src': output.relative_to(output_root).as_posix(), 'thumbnail': thumb.relative_to(output_root).as_posix(),
                         'sha256': sha(output), 'thumbnailSha256': sha(thumb), 'category': category,
                         'title': {'cs': cs, 'en': en}, 'description': {'cs': dcs, 'en': den},
                         'alt': {'cs': cs, 'en': en}, 'theme': row['theme'], 'width': row['width'], 'height': row['height'],
                         'photo': row.get('photo'), 'photoIds': photo_ids, 'photoCreditsUrl': 'data/photo-credits.html',
                         'captureMethod': 'offscreen production egui/wgpu', 'provenance': prov}
        if english_rows is not None:
            en_row = english_by_scene[scene]
            if en_row.get('photoIds') != photo_ids or en_row.get('theme') != row.get('theme') or (en_row['width'], en_row['height']) != (row['width'], row['height']):
                raise ValueError(f'English capture does not match Czech scene inputs: {scene}')
            en_src = inside(english_raw_dir, en_row['file'])
            if Image.open(en_src).size != (en_row['width'], en_row['height']):
                raise ValueError(f'English capture dimensions differ from manifest: {scene}')
            en_output = output_root / 'assets' / 'screenshots' / 'en' / f'{scene}.webp'
            en_thumb = en_output.with_name(f'{scene}-thumb.webp')
            en_output.parent.mkdir(parents=True, exist_ok=True)
            with Image.open(en_src) as original:
                image = original.convert('RGB')
                image.thumbnail((1440, 1440), Image.Resampling.LANCZOS)
                image.save(en_output, 'WEBP', quality=88, method=6)
                image.thumbnail((480, 480), Image.Resampling.LANCZOS)
                image.save(en_thumb, 'WEBP', quality=82, method=6)
            capture['localizedAssets'] = {'en': {
                'src': en_output.relative_to(output_root).as_posix(), 'thumbnail': en_thumb.relative_to(output_root).as_posix(),
                'sha256': sha(en_output), 'thumbnailSha256': sha(en_thumb), 'provenance': english_prov}}
        captures.append(capture)
    return captures

def release_data(skip_download, output_root: Path | None = None):
    output_root = WEB if output_root is None else output_root
    version = re.search(r'^version\s*=\s*"([^"]+)"', (ROOT / 'Cargo.toml').read_text(encoding='utf-8'), re.M).group(1)
    filename = f'ATomImageViewer-{version}-win-x64.zip'
    dest = (WEB if skip_download else output_root) / 'downloads' / filename
    package = ROOT / 'dist' / 'ATomImageViewer-win-x64.zip'
    if not skip_download:
        if not package.is_file():
            raise ValueError(f'release package missing: {package}')
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(package, dest)
        if sha(package) != sha(dest):
            raise ValueError('copied release checksum mismatch')
    if not dest.is_file():
        return {'version': version, 'filename': filename, 'available': False}
    with zipfile.ZipFile(dest) as archive:
        matches = [n for n in archive.namelist() if PurePosixPath(n.replace('\\', '/')).name.lower() == 'atomimageviewer.exe']
        if len(matches) != 1:
            raise ValueError('release ZIP must contain exactly one ATomImageViewer.exe')
        h = hashlib.sha256()
        with archive.open(matches[0]) as exe:
            for block in iter(lambda: exe.read(1024 * 1024), b''):
                h.update(block)
    return {'version': version, 'filename': filename, 'bytes': dest.stat().st_size, 'sha256': sha(dest), 'exeSha256': h.hexdigest(), 'available': True}

def verify_data(demo_root: Path):
    expected_photos = photo_data(demo_root)
    if read_json(DATA / 'demo-photos-flat.json') != expected_photos:
        raise ValueError('flat demo-photo data is stale')
    rows = read_json(DATA / 'screenshots.json')
    if len(rows) != len(SCENES) or {r['id'] for r in rows} != set(SCENES):
        raise ValueError('screenshot data is incomplete')
    validate_capture_dimensions(rows)
    expected_identities = photo_identities()
    current_source = source_hash()
    validate_photo_ids(rows)
    capture_provenance = rows[0].get('provenance', {})
    for row in rows:
        provenance_data = row.get('provenance', {})
        if provenance_data != capture_provenance:
            raise ValueError('published screenshots have inconsistent capture provenance')
        if not provenance_data.get('captureSourceVerified') or provenance_data.get('photoIdentitiesAtCapture') != expected_identities:
            raise ValueError('published capture lacks matching active photo provenance; recapture required')
        if provenance_data.get('rustSourceSha256AtCapture') != current_source:
            raise ValueError('published captures do not match current Rust source; recapture required')
        localized = row.get('localizedAssets', {}).get('en')
        if not localized:
            raise ValueError(f'English screenshot is missing: {row["id"]}')
        english_provenance = localized.get('provenance', {})
        if not english_provenance.get('captureSourceVerified') or english_provenance.get('photoIdentitiesAtCapture') != expected_identities:
            raise ValueError(f'English capture lacks matching photo provenance: {row["id"]}')
        if english_provenance.get('rustSourceSha256AtCapture') != current_source:
            raise ValueError('English captures do not match current Rust source; recapture required')
        inside(WEB, row['photoCreditsUrl']).stat()
        for path_key, hash_key in [('src', 'sha256'), ('thumbnail', 'thumbnailSha256')]:
            if sha(inside(WEB, row[path_key])) != row[hash_key]:
                raise ValueError(f'screenshot checksum mismatch: {row["id"]}')
        for language, assets in row.get('localizedAssets', {}).items():
            for path_key, hash_key in [('src', 'sha256'), ('thumbnail', 'thumbnailSha256')]:
                if sha(inside(WEB, assets[path_key])) != assets[hash_key]:
                    raise ValueError(f'{language} screenshot checksum mismatch: {row["id"]}')
    release = read_json(DATA / 'release.json')
    actual = release_data(True)
    if release != actual:
        raise ValueError('release data does not match available ZIP')
    for name, global_name in [('screenshots', 'ATOM_SCREENSHOTS'), ('demo-photos-flat', 'ATOM_DEMO_PHOTOS'), ('release', 'ATOM_RELEASE')]:
        expected = f'window.{global_name} = ' + json.dumps(read_json(DATA / f'{name}.json'), ensure_ascii=False, indent=2) + ';\n'
        if (DATA / f'{name}.js').read_text(encoding='utf-8') != expected:
            raise ValueError(f'{name}.js differs from JSON')
    print(f'OK: {len(expected_photos)} licensed photos, {len(rows)} captures and release data verified offline')

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--raw-dir', type=Path, default=ROOT / '.local' / 'product-web-raw')
    parser.add_argument('--english-raw-dir', type=Path, help='raw captures rendered with English UI')
    parser.add_argument('--demo-root', type=Path, default=Path(r'D:\FotoDemo'))
    parser.add_argument('--skip-download', action='store_true', help='reuse an existing web ZIP, if present')
    parser.add_argument('--check', action='store_true', help='verify existing data without changes or network access')
    parser.add_argument('--check-photos', action='store_true', help='verify demo inputs before capturing')
    parser.add_argument('--source-state', action='store_true', help='print current Git HEAD and Rust source digest')
    parser.add_argument('--record-capture', type=Path, metavar='EXPECTED_STATE_FILE', help='record capture after checking source state')
    parser.add_argument('--prepare-web-photos', action='store_true', help='copy verified demo photos into the ignored web assets')
    args = parser.parse_args()
    try:
        if args.source_state:
            print(json.dumps(source_state(), sort_keys=True))
        elif args.record_capture:
            record_capture(args.raw_dir, args.record_capture)
        elif args.check_photos:
            print(f'OK: active demo photos verified; {len(photo_data(args.demo_root))} curated web photos')
        elif args.prepare_web_photos:
            print(f'OK: {len(prepare_web_photos(args.demo_root))} curated web photos prepared')
        elif args.check:
            verify_data(args.demo_root)
        else:
            # Decode and validate all inputs before replacing files in the
            # product tree. Staging on the same volume makes each replacement atomic.
            with tempfile.TemporaryDirectory(prefix='.product-update-', dir=WEB.parent) as directory:
                stage = Path(directory)
                photos = photo_data(args.demo_root, web_stage=stage)
                screenshots = screenshot_data(args.raw_dir, stage, args.english_raw_dir)
                release = release_data(args.skip_download, stage)
                emit('demo-photos-flat', photos, 'ATOM_DEMO_PHOTOS', stage / 'data')
                emit('screenshots', screenshots, 'ATOM_SCREENSHOTS', stage / 'data')
                emit('release', release, 'ATOM_RELEASE', stage / 'data')
                for section in ('assets', 'downloads', 'data'):
                    for staged in (stage / section).rglob('*'):
                        if staged.is_file():
                            destination = WEB / staged.relative_to(stage)
                            destination.parent.mkdir(parents=True, exist_ok=True)
                            staged.replace(destination)
            verify_data(args.demo_root)
        return 0
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError, zipfile.BadZipFile, subprocess.CalledProcessError) as error:
        print(f'ERROR: {error}', file=sys.stderr)
        return 1

if __name__ == '__main__':
    raise SystemExit(main())
