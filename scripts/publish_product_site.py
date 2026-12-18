#!/usr/bin/env python3
"""Publish one complete snapshot of the static product site."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import tempfile
from urllib.parse import unquote, urlsplit
from uuid import uuid4

from update_product_web import ROOT, WEB, inside, read_json, sha

MANIFESTS = (
    ('screenshots', 'ATOM_SCREENSHOTS', (('src', 'sha256'), ('thumbnail', 'thumbnailSha256'))),
    ('demo-photos-flat', 'ATOM_DEMO_PHOTOS', (('src', 'sha256'),)),
    ('videos', 'ATOM_VIDEOS', (('src', 'sha256'), ('poster', 'posterSha256'))),
)
SITE_FILES = (
    'index.html', 'app.js', 'styles.css', 'LICENSES.md',
    'data/photo-credits.html', 'data/photo-credits.csv', 'data/photo-credits.md',
    'assets/brand/app-64.png', 'assets/brand/app-master.png',
)


def copy_file(source: Path, snapshot: Path, name: str) -> Path:
    destination = inside(snapshot, name)
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(inside(source, name), destination)
    return destination


def stage_site(source: Path, snapshot: Path):
    for name in SITE_FILES:
        copy_file(source, snapshot, name)

    # Copy only the media referenced by the captured manifests. Verify the
    # staged bytes because regeneration may also be running in the checkout.
    asset_hashes = {}
    for name, global_name, assets in MANIFESTS:
        manifest = copy_file(source, snapshot, f'data/{name}.json')
        rows = read_json(manifest)
        script = f'window.{global_name} = ' + json.dumps(rows, ensure_ascii=False, indent=2) + ';\n'
        script_file = copy_file(source, snapshot, f'data/{name}.js')
        if script_file.read_text(encoding='utf-8') != script:
            raise ValueError(f'{name}.js differs from its JSON manifest')
        for row in rows:
            if 'photoCreditsUrl' in row:
                inside(snapshot, row['photoCreditsUrl']).stat()
            localized = row.get('localizedAssets', {})
            if not isinstance(localized, dict):
                raise ValueError(f'{name} invalid localizedAssets')
            for variant in (row, *localized.values()):
                for path_key, hash_key in assets:
                    path = variant[path_key]
                    if not path.startswith('assets/'):
                        raise ValueError(f'invalid media path: {path}')
                    if path not in asset_hashes:
                        asset_hashes[path] = sha(copy_file(source, snapshot, path))
                    if asset_hashes[path] != variant[hash_key]:
                        raise ValueError(f'{name} checksum mismatch: {path}')

    # The static hero uses the filmstrip capture before app.js is loaded.
    inside(snapshot, 'assets/screenshots/photo-strip.webp').stat()


def entry_document(snapshot: Path, prefix: str) -> str:
    html = (snapshot / 'index.html').read_text(encoding='utf-8')

    def namespace(match):
        url = match[2]
        parsed = urlsplit(url)
        # Leave fragment navigation on the canonical entry document and keep
        # external URLs as written. Local file references belong to the release.
        if not parsed.path or parsed.scheme or parsed.netloc:
            return match[0]
        inside(snapshot, unquote(parsed.path)).stat()
        return match[1] + prefix + url + match[3]

    return re.sub(r'(\s(?:src|href)=")([^"]*)(")', namespace, html)


def publish(source: Path, output: Path) -> Path:
    source, output = source.resolve(), output.resolve()
    if output.is_relative_to(source) or source.is_relative_to(output):
        raise ValueError('publication and source directories must be separate')
    output.mkdir(parents=True, exist_ok=True)
    releases = output / 'releases'
    releases.mkdir(exist_ok=True)
    if releases.resolve() != releases:
        raise ValueError('publication releases directory must not be redirected')
    release = releases / uuid4().hex

    # The entry document is the only file replaced in the served tree. Keep
    # older releases, including assets requested by browsers already on them.
    with tempfile.TemporaryDirectory(prefix='.product-publish-', dir=output) as directory:
        stage = Path(directory)
        snapshot = stage / 'site'
        stage_site(source, snapshot)
        entry = stage / 'index.html'
        entry.write_text(
            entry_document(snapshot, release.relative_to(output).as_posix() + '/'),
            encoding='utf-8',
        )
        snapshot.rename(release)
        entry.replace(output / 'index.html')
    return release


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT / '.local' / 'product-site')
    args = parser.parse_args()
    try:
        print(f'Prepared {publish(WEB, args.output)}')
    except (OSError, ValueError, TypeError, KeyError) as error:
        parser.exit(1, f'ERROR: {error}\n')


if __name__ == '__main__':
    main()
