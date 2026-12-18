import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import publish_product_site as product
from update_product_web import emit, sha


class ProductPublicationTests(unittest.TestCase):
    def fixture(self, source):
        for name in product.SITE_FILES:
            path = source / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b'file')
        (source / 'index.html').write_text(
            '<link href="styles.css?v=1"><a href="#features">Features</a>'
            '<a href="#download">Download</a><a href="https://example.org/">External</a>'
            '<img src="assets/screenshots/photo-strip.webp">'
            '<script src="app.js"></script>',
            encoding='utf-8',
        )
        for manifest, global_name, assets in product.MANIFESTS:
            row = {}
            for key, hash_key in assets:
                name = 'photo-strip.webp' if (manifest, key) == ('screenshots', 'src') else key + '.bin'
                path = source / 'assets' / manifest / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b'first ' + key.encode())
                row[key], row[hash_key] = path.relative_to(source).as_posix(), sha(path)
            emit(manifest, [row], global_name, source / 'data')

    def test_all_localized_screenshots_and_thumbnails_are_verified_before_switch(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            source, output = base / 'web', base / 'output'
            self.fixture(source)
            rows = product.read_json(source / 'data/screenshots.json')
            variants = rows[0]['localizedAssets'] = {}
            for language in ('en', 'fr'):
                variant = variants[language] = {}
                for key, digest in (('src', 'sha256'), ('thumbnail', 'thumbnailSha256')):
                    path = source / 'assets' / 'screenshots' / language / f'{key}.webp'
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(f'{language} {key}'.encode())
                    variant[key], variant[digest] = path.relative_to(source).as_posix(), sha(path)
            emit('screenshots', rows, 'ATOM_SCREENSHOTS', source / 'data')
            release = product.publish(source, output)
            entry = (output / 'index.html').read_bytes()
            for variant in variants.values():
                for key in ('src', 'thumbnail'):
                    path = source / variant[key]
                    saved = path.read_bytes()
                    self.assertEqual((release / variant[key]).read_bytes(), saved)
                    path.write_bytes(b'changed')
                    with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
                        product.publish(source, output)
                    path.write_bytes(saved)
            self.assertEqual((output / 'index.html').read_bytes(), entry)
            self.assertEqual(list((output / 'releases').iterdir()), [release])

    def test_old_media_remains_after_canonical_entry_switch(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            source, output = base / 'web', base / 'output'
            self.fixture(source)
            archived_preview = source / 'preview-install-move'
            archived_preview.mkdir()
            (archived_preview / 'index.html').write_text('Old preview', encoding='utf-8')
            old = product.publish(source, output)
            path = 'assets/screenshots/photo-strip.webp'
            (source / path).write_bytes(b'new image')
            manifest = product.read_json(source / 'data/screenshots.json')
            manifest[0]['sha256'] = sha(source / path)
            emit('screenshots', manifest, 'ATOM_SCREENSHOTS', source / 'data')
            new = product.publish(source, output)
            self.assertNotEqual(new, old)
            self.assertFalse((new / archived_preview.name).exists())
            self.assertEqual((old / path).read_bytes(), b'first src')
            self.assertEqual((new / path).read_bytes(), b'new image')
            index = (output / 'index.html').read_text(encoding='utf-8')
            prefix = new.relative_to(output).as_posix()
            self.assertIn(f'href="{prefix}/styles.css?v=1"', index)
            self.assertIn(f'src="{prefix}/app.js"', index)
            self.assertIn('href="#features"', index)
            self.assertIn('href="#download"', index)
            self.assertIn('href="https://example.org/"', index)
            self.assertNotIn('<base', index)
            self.assertNotIn(old.name, index)

    def test_failed_validation_or_entry_switch_keeps_previous_site(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            source, output = base / 'web', base / 'output'
            self.fixture(source)
            old = product.publish(source, output)
            entry = output / 'index.html'
            original = entry.read_bytes()
            path = 'assets/screenshots/photo-strip.webp'
            (source / path).write_bytes(b'inconsistent image')
            with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
                product.publish(source, output)
            self.assertEqual(entry.read_bytes(), original)
            self.assertEqual(list((output / 'releases').iterdir()), [old])

            self.fixture(source)
            with patch.object(Path, 'replace', side_effect=PermissionError('entry held open')):
                with self.assertRaisesRegex(PermissionError, 'entry held open'):
                    product.publish(source, output)
            self.assertEqual(entry.read_bytes(), original)
            self.assertEqual((old / path).read_bytes(), b'first src')
            self.assertFalse(list(output.glob('.product-publish-*')))


if __name__ == '__main__':
    unittest.main()
