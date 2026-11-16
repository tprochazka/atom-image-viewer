from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import update_product_videos as videos


def valid_rows():
    return [
        {
            'id': scene,
            'directory': scene,
            'captureMode': 'full',
            'width': 640,
            'height': 360,
            'fps': 60,
            'frameCount': 60,
            'posterFrame': 0,
            'photos': ['Krajina/photo.jpg'],
            'renderer': {'backend': 'dx12', 'adapter': 'test-adapter'},
        }
        for scene in videos.SCENES
    ]


def mp4_atom(kind, payload=b''):
    return (len(payload) + 8).to_bytes(4, 'big') + kind + payload


class ProductVideoTests(unittest.TestCase):
    def setUp(self):
        self.approved_photos = [{'demoPath': 'Krajina/photo.jpg'}]
        self.photo_patch = patch.object(videos, 'photo_identities', return_value=self.approved_photos)
        self.photo_patch.start()
        self.addCleanup(self.photo_patch.stop)

    def test_validate_rows_accepts_complete_approved_scenes(self):
        rows = valid_rows()
        self.assertEqual(videos.validate_rows(rows), rows)

    def test_pilot_output_cannot_be_published_even_if_old_frames_exist(self):
        rows = valid_rows()
        rows[0]['captureMode'] = 'pilot'
        with self.assertRaisesRegex(ValueError, 'only full captures'):
            videos.validate_rows(rows)

    def test_validate_rows_rejects_unsafe_scene_directory(self):
        rows = valid_rows()
        rows[0]['directory'] = '../transitions'
        with self.assertRaisesRegex(ValueError, 'scene directory must equal its ID'):
            videos.validate_rows(rows)

    def test_validate_rows_rejects_unapproved_photo(self):
        rows = valid_rows()
        rows[0]['photos'] = ['Private/hidden.jpg']
        with self.assertRaisesRegex(ValueError, 'unapproved demo photo'):
            videos.validate_rows(rows)

    def test_validate_rows_rejects_duplicate_scene(self):
        rows = valid_rows()
        rows[1]['id'] = rows[0]['id']
        rows[1]['directory'] = rows[0]['directory']
        with self.assertRaisesRegex(ValueError, 'each expected scene exactly once'):
            videos.validate_rows(rows)

    def test_validate_rows_rejects_odd_h264_dimensions(self):
        rows = valid_rows()
        rows[0]['width'] = 641
        with self.assertRaisesRegex(ValueError, 'dimensions must be even'):
            videos.validate_rows(rows)

    def test_faststart_accepts_moov_before_media_data(self):
        data = mp4_atom(b'ftyp', b'isom\x00\x00\x02\x00isom') + mp4_atom(b'moov') + mp4_atom(b'mdat', b'frame')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'faststart.mp4'
            path.write_bytes(data)
            self.assertTrue(videos.faststart(path))

    def test_faststart_rejects_media_data_before_moov(self):
        data = mp4_atom(b'ftyp', b'isom\x00\x00\x02\x00isom') + mp4_atom(b'mdat', b'frame') + mp4_atom(b'moov')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'not-faststart.mp4'
            path.write_bytes(data)
            self.assertFalse(videos.faststart(path))

    def test_faststart_rejects_truncated_atom(self):
        data = (16).to_bytes(4, 'big') + b'moov'
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'truncated.mp4'
            path.write_bytes(data)
            self.assertFalse(videos.faststart(path))


if __name__ == '__main__':
    unittest.main()
