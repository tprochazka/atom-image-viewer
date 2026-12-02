import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT = REPO_ROOT / "scripts" / "prepare_demo_photos.py"
spec = importlib.util.spec_from_file_location("prepare_demo_photos", SCRIPT)
photos = importlib.util.module_from_spec(spec)
spec.loader.exec_module(photos)


class DemoPhotoSafetyTests(unittest.TestCase):
    def setUp(self):
        fixture_root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(photos, "REPO_ROOT", fixture_root))
        self.enterContext(patch.object(photos, "PACK_STATE", fixture_root / "pack-state.json"))
        # The downloader checks the bytes, so this fixture needs no image decoder.
        self.asset_path = "web/assets/photos/Krajina/sample.jpg"
        asset = fixture_root / self.asset_path
        asset.parent.mkdir(parents=True)
        asset.write_bytes(b"synthetic packaged fixture")
        self.digest = photos.sha256_file(asset)

    def make_manifest(self, directory, demo_path="Krajina/sample.jpg"):
        directory = Path(directory)
        payload = {
            "schemaVersion": 1,
            "demoRootLabel": "FotoDemo",
            "categories": [
                {
                    "id": "Krajina",
                    "name": "Krajina",
                    "folder": "Krajina",
                    "photos": [
                        {
                            "id": "sample",
                            "title": "Synthetic fixture",
                            "creator": "Test creator",
                            "sourcePage": "https://example.invalid/file",
                            "imageUrl": "https://example.invalid/image.jpg",
                            "license": "CC0",
                            "licenseUrl": "https://creativecommons.org/publicdomain/zero/1.0/",
                            "assetPath": self.asset_path,
                            "status": "active",
                            "includeOnWeb": True,
                            "provisioned": True,
                            "demoPath": demo_path,
                            "sha256": self.digest,
                            "orientation": "landscape",
                            "description": "Test fixture",
                        }
                    ],
                }
            ],
        }
        manifest_path = directory / "demo-photos.json"
        manifest_path.write_text(json.dumps(payload), encoding="utf-8")
        for name in ("photo-credits.csv", "photo-credits.md", "photo-credits.html"):
            (directory / name).write_text(f"synthetic {name}\n", encoding="utf-8")
        return manifest_path

    def run_prepare(self, manifest_path, root):
        with patch.object(sys, "argv", [str(SCRIPT), "--manifest", str(manifest_path), "--root", str(root)]):
            return photos.main()

    def test_manifest_rejects_parent_traversal_before_writing(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            manifest = self.make_manifest(temp, "../escape.jpg")
            with self.assertRaisesRegex(ValueError, "must not be absolute or contain traversal"):
                photos.load_manifest(manifest)
            self.assertEqual({path.name for path in temp.iterdir()}, {
                "demo-photos.json", "photo-credits.csv", "photo-credits.md", "photo-credits.html"
            })

    def test_symlink_category_directory_cannot_escape_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            root = temp / "FotoDemo"
            outside = temp / "outside"
            root.mkdir()
            outside.mkdir()
            category_link = root / "Krajina"
            try:
                category_link.symlink_to(outside, target_is_directory=True)
            except (OSError, NotImplementedError) as error:
                self.skipTest(f"directory symlinks unavailable: {error}")

            manifest = self.make_manifest(temp)
            with patch("urllib.request.urlopen") as urlopen:
                status = self.run_prepare(manifest, root)
            urlopen.assert_not_called()
            self.assertEqual(status, 1)
            self.assertEqual(list(outside.iterdir()), [])
            self.assertTrue(category_link.is_symlink())

    def test_existing_mismatched_file_is_preserved_without_network(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            root = temp / "FotoDemo"
            target = root / "Krajina" / "sample.jpg"
            target.parent.mkdir(parents=True)
            original = b"user supplied unknown content"
            target.write_bytes(original)
            manifest = self.make_manifest(temp)

            with patch("urllib.request.urlopen") as urlopen:
                status = self.run_prepare(manifest, root)

            urlopen.assert_not_called()
            self.assertEqual(status, 1)
            self.assertEqual(target.read_bytes(), original)

    def test_missing_previously_installed_photo_is_archived_and_not_restored(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            root = temp / "FotoDemo"
            manifest = self.make_manifest(temp)

            with patch("urllib.request.urlopen") as urlopen:
                self.assertEqual(self.run_prepare(manifest, root), 0)
                urlopen.assert_not_called()
            stored = json.loads(manifest.read_text(encoding="utf-8"))
            photo = stored["categories"][0]["photos"][0]
            self.assertEqual(photo["status"], "excluded")
            self.assertFalse(photo["includeOnWeb"])

            with patch("urllib.request.urlopen") as urlopen:
                self.assertEqual(self.run_prepare(manifest, root), 0)
                urlopen.assert_not_called()
            self.assertFalse((root / "Krajina" / "sample.jpg").exists())

    def test_sidecar_update_requires_known_hash_and_keeps_a_verified_backup(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            source = temp / "generated.txt"
            destination = temp / "FotoDemo" / "photo-credits.md"
            source.write_text("new generated credits\n", encoding="utf-8")
            destination.parent.mkdir(parents=True)
            destination.write_text("previous generated credits\n", encoding="utf-8")
            previous_hash = photos.sha256_file(destination)

            with patch.object(photos, "REPO_ROOT", temp):
                self.assertTrue(photos.update_pack_sidecar(source, destination, previous_hash))

            self.assertEqual(destination.read_text(encoding="utf-8"), "new generated credits\n")
            backup = temp / ".local" / "demo-photo-pack-backups" / f"photo-credits.md-{previous_hash}.bak"
            self.assertEqual(photos.sha256_file(backup), previous_hash)
            self.assertEqual(backup.read_text(encoding="utf-8"), "previous generated credits\n")

    def test_sidecar_update_preserves_user_edited_unknown_content(self):
        with tempfile.TemporaryDirectory() as temporary:
            temp = Path(temporary)
            source = temp / "generated.txt"
            destination = temp / "FotoDemo" / "photo-credits.html"
            source.write_text("new generated credits\n", encoding="utf-8")
            destination.parent.mkdir(parents=True)
            original = "user edited credits; preserve this\n"
            destination.write_text(original, encoding="utf-8")
            wrong_prior_hash = "0" * 64

            with patch.object(photos, "REPO_ROOT", temp):
                self.assertFalse(photos.update_pack_sidecar(source, destination, wrong_prior_hash))

            self.assertEqual(destination.read_text(encoding="utf-8"), original)
            self.assertFalse((temp / ".local" / "demo-photo-pack-backups").exists())


if __name__ == "__main__":
    unittest.main()
