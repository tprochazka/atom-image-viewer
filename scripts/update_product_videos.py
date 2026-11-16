#!/usr/bin/env python3
"""Encode and verify scripted offscreen app captures for the local product web."""
from __future__ import annotations
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from PIL import Image
from update_product_web import ROOT, WEB, emit, inside, photo_identities, read_json, sha, source_hash, source_state

SCENES = {
    'transitions': ('Přechody fotografií', 'Photo transitions',
                    'Prolnutí, prolnutí s přiblížením a posun mezi fotografií na šířku a portrétem.',
                    'Crossfade, fade with zoom and slide between landscape and portrait photos.'),
    'gallery-detail': ('Z galerie do detailu', 'From gallery to detail',
                       'Vybraná fotografie se zvětší z karty galerie do detailu s filmovým pásem.',
                       'The selected gallery card expands into the photo view with its filmstrip.'),
    'folder-sidebar': ('Panel složek', 'Folder sidebar',
                       'Animované otevření panelu složek v galerii.',
                       'Animated opening of the folder sidebar in the gallery.'),
    'launch': ('Ilustrace spuštění aplikace', 'Illustrative app launch',
               'Ilustrační kliknutí na ikonu a zobrazení aplikace; nejde o měření rychlosti spuštění.',
               'Illustrative icon click and app reveal; this is not a startup performance measurement.'),
    'controls': ('Oblíbené a přehrávání', 'Favourites and playback',
                 'Vizuální odezva při přidání do oblíbených, spuštění a pozastavení přehrávání.',
                 'Visual feedback for adding a favourite, starting and pausing playback.'),
}
SCENE_ORDER = ('launch', 'transitions', 'gallery-detail', 'controls', 'folder-sidebar')
POSTERS = {'transitions': 150, 'gallery-detail': 60, 'controls': 75, 'folder-sidebar': 150, 'launch': 30}


def ffmpeg_path():
    explicit = os.environ.get('ATOMIMAGEVIEWER_FFMPEG') or shutil.which('ffmpeg')
    if explicit:
        return explicit
    local = ROOT / '.local/video-tools'
    if local.is_dir():
        sys.path.insert(0, str(local))
    try:
        import imageio_ffmpeg
        return imageio_ffmpeg.get_ffmpeg_exe()
    except ImportError as error:
        raise RuntimeError('Install local encoder: python -m pip install --target .local/video-tools imageio-ffmpeg==0.8.1') from error


def validate_rows(rows):
    if not isinstance(rows, list) or len(rows) != len(SCENES) or {r.get('id') for r in rows} != set(SCENES):
        raise ValueError('video manifest must contain each expected scene exactly once')
    allowed_photos = {p['demoPath'].replace('\\', '/') for p in photo_identities()}
    for row in rows:
        if row.get('captureMode') != 'full':
            raise ValueError('only full captures may be published; pilot output is incomplete')
        if row.get('directory') != row['id']:
            raise ValueError('scene directory must equal its ID')
        for key, low, high in [('width', 320, 3840), ('height', 180, 2160), ('fps', 24, 60), ('frameCount', 24, 1800)]:
            value = row.get(key)
            if type(value) is not int or not low <= value <= high:
                raise ValueError(f'invalid {key}')
        if row['width'] % 2 or row['height'] % 2:
            raise ValueError('H.264 dimensions must be even')
        if type(row.get('posterFrame')) is not int or not 0 <= row['posterFrame'] < row['frameCount']:
            raise ValueError('invalid poster frame')
        if not row.get('photos') or not set(row['photos']).issubset(allowed_photos):
            raise ValueError('video references an unapproved demo photo')
        if not row.get('renderer', {}).get('backend') or not row.get('renderer', {}).get('adapter'):
            raise ValueError('renderer evidence missing')
    return rows


def raw_frames(raw_dir, rows):
    result = {}
    for row in rows:
        directory = inside(raw_dir, row['directory'])
        frames = [inside(directory, f'frame-{n:05}.png') for n in range(row['frameCount'])]
        if set(directory.glob('frame-*.png')) != set(frames):
            raise ValueError(f'incomplete or unexpected frame sequence: {row["id"]}')
        for frame in frames:
            result[frame.relative_to(raw_dir).as_posix()] = sha(frame)
    return result


def record_capture(raw_dir, expected_file):
    expected = read_json(expected_file)
    if expected != source_state():
        raise ValueError('source or demo identities changed during capture')
    rows = validate_rows(read_json(raw_dir / 'manifest.json'))
    evidence = {'gitHeadAtCapture': expected['gitHead'], 'rustSourceSha256AtCapture': expected['rustSourceSha256'],
                'photoIdentitiesAtCapture': expected['photoIdentities'],
                'capturedAtUtc': datetime.now(timezone.utc).isoformat(),
                'rawManifestSha256': sha(raw_dir / 'manifest.json'), 'rawFrameSha256': raw_frames(raw_dir, rows)}
    (raw_dir / 'capture-provenance.json').write_text(json.dumps(evidence, indent=2) + '\n', encoding='utf-8')


def faststart(path):
    """Check actual top-level MP4 atoms rather than trusting the encode flag."""
    atoms = []
    with path.open('rb') as stream:
        length = path.stat().st_size
        while stream.tell() < length:
            head = stream.read(8)
            if len(head) != 8:
                return False
            size = int.from_bytes(head[:4], 'big')
            header = 8
            if size == 1:
                size = int.from_bytes(stream.read(8), 'big')
                header = 16
            if size == 0:
                size = length - (stream.tell() - header)
            if size < header or stream.tell() + size - header > length:
                return False
            atoms.append(head[4:])
            stream.seek(size - header, 1)
    return b'moov' in atoms and b'mdat' in atoms and atoms.index(b'moov') < atoms.index(b'mdat')


def verify_video(encoder, path, row):
    checked = subprocess.run([encoder, '-hide_banner', '-i', str(path), '-an', '-progress', 'pipe:1', '-f', 'null', '-'],
                             capture_output=True, text=True, check=True)
    counts = re.findall(r'^frame=(\d+)$', checked.stdout, re.M)
    if not counts or int(counts[-1]) != row['frameCount']:
        raise ValueError('decoded video frame count differs from capture')
    if 'Video: h264' not in checked.stderr or 'yuv420p' not in checked.stderr or f'{row["width"]}x{row["height"]}' not in checked.stderr:
        raise ValueError('video codec/pixel format/dimensions differ from web encoding contract')
    if not faststart(path):
        raise ValueError('MP4 moov atom must precede media data')


def encode(raw_dir):
    rows = validate_rows(read_json(raw_dir / 'manifest.json'))
    proof = read_json(raw_dir / 'capture-provenance.json')
    if proof['rustSourceSha256AtCapture'] != source_hash() or proof['photoIdentitiesAtCapture'] != photo_identities():
        raise ValueError('source or demo identities differ; recapture required')
    if proof['rawManifestSha256'] != sha(raw_dir / 'manifest.json') or proof['rawFrameSha256'] != raw_frames(raw_dir, rows):
        raise ValueError('raw capture bytes changed after provenance was recorded')
    encoder = ffmpeg_path()
    version = subprocess.run([encoder, '-version'], capture_output=True, text=True, check=True).stdout.splitlines()[0]
    target = WEB / 'assets/videos'
    target.mkdir(parents=True, exist_ok=True)
    output = []
    for row in sorted(rows, key=lambda item: SCENE_ORDER.index(item['id'])):
        video = target / f'{row["id"]}.mp4'
        pending = target / f'{row["id"]}.pending.mp4'
        subprocess.run([encoder, '-hide_banner', '-loglevel', 'error', '-y', '-framerate', str(row['fps']),
                        '-start_number', '0', '-i', str(inside(raw_dir, row['directory']) / 'frame-%05d.png'),
                        '-frames:v', str(row['frameCount']), '-an', '-c:v', 'libx264', '-preset', 'medium',
                        '-crf', '20', '-pix_fmt', 'yuv420p', '-threads', '2', '-movflags', '+faststart', str(pending)], check=True)
        verify_video(encoder, pending, row)
        pending.replace(video)
        poster = target / f'{row["id"]}-poster.webp'
        poster_frame = POSTERS[row['id']]
        source = inside(raw_dir, f'{row["directory"]}/frame-{poster_frame:05}.png')
        with Image.open(source) as image:
            image.convert('RGB').save(poster, 'WEBP', quality=87, method=6)
        cs, en, cs_body, en_body = SCENES[row['id']]
        provenance = {k: v for k, v in proof.items() if k != 'rawFrameSha256'}
        provenance.update(captureSourceVerified=True, renderer=row['renderer'], encoder=version,
                          note='Scripted production UI rendered offscreen at a fixed animation clock; not a native input recording or a performance measurement.')
        output.append({'id': row['id'], 'src': video.relative_to(WEB).as_posix(), 'poster': poster.relative_to(WEB).as_posix(),
                       'width': row['width'], 'height': row['height'], 'fps': row['fps'], 'posterFrame': poster_frame,
                       'durationSeconds': row['frameCount'] / row['fps'], 'frameCount': row['frameCount'],
                       'title': {'cs': cs, 'en': en}, 'description': {'cs': cs_body, 'en': en_body},
                       'sha256': sha(video), 'posterSha256': sha(poster), 'bytes': video.stat().st_size,
                       'captureMethod': ('illustrative icon and simulated click, followed by scripted offscreen production egui/wgpu' if row['id'] == 'launch' else 'scripted offscreen production egui/wgpu'), 'actions': row['actions'],
                       'photos': row['photos'], 'photoCreditsUrl': 'data/photo-credits.html', 'provenance': provenance})
    emit('videos', output, 'ATOM_VIDEOS')
    print('Encoded and decoded', len(output), 'verified H.264 video clips')


def verify():
    rows = read_json(WEB / 'data/videos.json')
    if len(rows) != len(SCENES) or {r['id'] for r in rows} != set(SCENES):
        raise ValueError('incomplete published video manifest')
    encoder = ffmpeg_path()
    for row in rows:
        video, poster = inside(WEB, row['src']), inside(WEB, row['poster'])
        if sha(video) != row['sha256'] or sha(poster) != row['posterSha256']:
            raise ValueError('video or poster hash mismatch')
        if row['provenance']['rustSourceSha256AtCapture'] != source_hash():
            raise ValueError('published video source is outdated')
        if row['provenance']['photoIdentitiesAtCapture'] != photo_identities():
            raise ValueError('published video demo identities are outdated')
        verify_video(encoder, video, row)
    print('Verified', len(rows), 'video assets, all frames, codecs and faststart')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--raw-dir', type=Path, default=ROOT / '.local/product-video-raw')
    parser.add_argument('--record-capture', type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.record_capture:
        record_capture(args.raw_dir.resolve(), args.record_capture)
    elif args.check:
        verify()
    else:
        encode(args.raw_dir.resolve())
