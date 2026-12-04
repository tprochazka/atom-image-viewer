import hashlib
import importlib.util
import json
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / 'update_product_web.py'
spec = importlib.util.spec_from_file_location('update_product_web', SCRIPT)
product = importlib.util.module_from_spec(spec)
spec.loader.exec_module(product)


class ProductWebTests(unittest.TestCase):
    def test_paths_reject_escape_and_absolute(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            self.assertEqual(product.inside(root, 'folder/photo.jpg'), root / 'folder/photo.jpg')
            for invalid in ('../photo.jpg', '/photo.jpg', 'C:/photo.jpg', 'folder\\photo.jpg'):
                with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                    product.inside(root, invalid)

    def test_release_records_actual_archive_and_executable_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            web = root / 'web'
            (root / 'Cargo.toml').write_text('[package]\nversion = "1.2.3"\n', encoding='utf-8')
            (root / 'dist').mkdir()
            package = root / 'dist' / 'ATomImageViewer-win-x64.zip'
            with zipfile.ZipFile(package, 'w') as archive:
                archive.writestr('ATomImageViewer/ATomImageViewer.exe', b'executable bytes')
            with patch.object(product, 'ROOT', root), patch.object(product, 'WEB', web):
                release = product.release_data(False)
                self.assertEqual(release['exeSha256'], hashlib.sha256(b'executable bytes').hexdigest())
                self.assertEqual(release['sha256'], product.sha(package))
                self.assertEqual(release['bytes'], package.stat().st_size)
                self.assertEqual(product.release_data(True), release)

    def test_raw_manifest_must_have_all_unique_scenes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'manifest.json').write_text('[]', encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'each expected scene'):
                product.screenshot_data(root)

    def test_product_screenshots_reject_mixed_window_sizes(self):
        rows = [{'width': 1440, 'height': 900}, {'width': 900, 'height': 1000}]
        with self.assertRaisesRegex(ValueError, 'share one window size'):
            product.validate_capture_dimensions(rows)

    def test_product_screenshots_must_not_reuse_photos(self):
        rows = [
            {'id': 'installer', 'photoIds': []},
            {'id': 'photo-strip', 'photoIds': ['nepal-chola-valley']},
            {'id': 'moving', 'photoIds': ['automated-machinery']},
        ]
        product.validate_photo_ids(rows)
        rows[-1]['photoIds'] = ['nepal-chola-valley']
        with self.assertRaisesRegex(ValueError, 'reused'):
            product.validate_photo_ids(rows)

    def test_only_active_curated_photos_export_and_unknowns_are_untouched(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = root / 'web' / 'data'
            data.mkdir(parents=True)
            demo = root / 'demo'
            demo.mkdir()
            (demo / 'active.jpg').write_bytes(b'active')
            (demo / 'other.jpg').write_bytes(b'unknown')
            digest = hashlib.sha256(b'active').hexdigest()
            asset = root / 'web' / 'active.jpg'
            entry = {'id': 'active', 'status': 'active', 'includeOnWeb': True,
                     'demoPath': 'active.jpg', 'assetPath': 'web/active.jpg', 'sha256': digest,
                     'title': 'Title', 'creator': 'Creator', 'sourcePage': 'https://example.org',
                     'license': 'CC0', 'licenseUrl': 'https://example.org/license'}
            manifest = {'categories': [{'id': 'example', 'photos': [entry,
                        {'id': 'excluded', 'status': 'excluded', 'demoPath': 'other.jpg'},
                        dict(entry, id='deleted', demoPath='missing.jpg', assetPath='web/missing.jpg')]}]}
            (data / 'demo-photos.json').write_text(json.dumps(manifest), encoding='utf-8')
            with patch.object(product, 'ROOT', root), patch.object(product, 'WEB', root / 'web'), patch.object(product, 'DATA', data):
                result = product.prepare_web_photos(demo)
                self.assertEqual(product.photo_data(demo), result)
            self.assertEqual([p['id'] for p in result], ['active'])
            self.assertEqual(asset.read_bytes(), b'active')
            self.assertEqual((demo / 'other.jpg').read_bytes(), b'unknown')

    def test_capture_provenance_binds_each_raw_image(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            photos = [{'id': 'one', 'demoPath': 'folder/photo.jpg', 'sha256': 'a' * 64}]
            state = {'gitHead': 'abc', 'rustSourceSha256': '123', 'photoIdentities': photos}
            state_file = root / 'state.json'
            state_file.write_text(json.dumps(state), encoding='utf-8')
            rows = [{'scene': scene, 'file': scene + '.png'} for scene in product.SCENES]
            (root / 'manifest.json').write_text(json.dumps(rows), encoding='utf-8')
            for row in rows:
                (root / row['file']).write_bytes(b'original')
            with patch.object(product, 'source_state', return_value=state), patch.object(product, 'photo_identities', return_value=photos) as current_photos, patch.object(product, 'source_hash', return_value='123'), patch.object(product.subprocess, 'run') as git:
                git.return_value.stdout = 'abc\n'
                product.record_capture(root, state_file)
                self.assertTrue(product.provenance(root / 'manifest.json')['captureSourceVerified'])
                current_photos.return_value = []
                with self.assertRaisesRegex(ValueError, 'active manifest'):
                    product.provenance(root / 'manifest.json')
                current_photos.return_value = photos
                (root / rows[0]['file']).write_bytes(b'changed')
                with self.assertRaisesRegex(ValueError, 'raw image'):
                    product.provenance(root / 'manifest.json')

    def test_check_rejects_excluded_demo_only_photo_and_changed_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            web = root / 'web'
            data = web / 'data'
            data.mkdir(parents=True)
            (web / 'image.webp').write_bytes(b'image')
            (data / 'photo-credits.html').write_text('credits', encoding='utf-8')
            demo_photo = {'id': 'demo-only', 'status': 'active', 'includeOnWeb': False,
                          'demoPath': 'folder/demo.jpg', 'sha256': 'a' * 64}
            manifest = {'categories': [{'id': 'category', 'photos': [demo_photo]}]}
            manifest_file = data / 'demo-photos.json'
            manifest_file.write_text(json.dumps(manifest), encoding='utf-8')
            curated = [{'id': 'curated'}]
            release = {'available': False}
            with patch.object(product, 'DATA', data), patch.object(product, 'WEB', web), \
                 patch.object(product, 'photo_data', return_value=curated), \
                 patch.object(product, 'source_hash', return_value='source') as source_hash, \
                 patch.object(product, 'release_data', return_value=release):
                provenance = {'captureSourceVerified': True, 'rustSourceSha256AtCapture': 'source',
                              'photoIdentitiesAtCapture': product.photo_identities()}
                digest = hashlib.sha256(b'image').hexdigest()
                rows = [{'id': scene, 'width': 1440, 'height': 900,
                         'provenance': provenance, 'photoCreditsUrl': 'data/photo-credits.html',
                         'src': 'image.webp', 'thumbnail': 'image.webp', 'photoIds': [], 'sha256': digest,
                         'thumbnailSha256': digest,
                         'localizedAssets': {'en': {'src': 'image.webp', 'thumbnail': 'image.webp',
                                                     'sha256': digest, 'thumbnailSha256': digest,
                                                     'provenance': provenance}}}
                        for scene in product.SCENES]
                product.emit('demo-photos-flat', curated, 'ATOM_DEMO_PHOTOS')
                product.emit('screenshots', rows, 'ATOM_SCREENSHOTS')
                product.emit('release', release, 'ATOM_RELEASE')
                product.verify_data(root / 'demo')
                english_assets = rows[0].pop('localizedAssets')
                product.emit('screenshots', rows, 'ATOM_SCREENSHOTS')
                with self.assertRaisesRegex(ValueError, 'English screenshot is missing'):
                    product.verify_data(root / 'demo')
                rows[0]['localizedAssets'] = english_assets
                product.emit('screenshots', rows, 'ATOM_SCREENSHOTS')
                demo_photo['status'] = 'excluded'
                manifest_file.write_text(json.dumps(manifest), encoding='utf-8')
                with self.assertRaisesRegex(ValueError, 'active photo provenance'):
                    product.verify_data(root / 'demo')
                demo_photo['status'] = 'active'
                manifest_file.write_text(json.dumps(manifest), encoding='utf-8')
                source_hash.return_value = 'changed'
                with self.assertRaisesRegex(ValueError, 'current Rust source'):
                    product.verify_data(root / 'demo')


if __name__ == '__main__':
    unittest.main()
