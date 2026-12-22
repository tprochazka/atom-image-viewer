import base64
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package_platform as packaging


class MacNotarizationTest(unittest.TestCase):
    def test_test_build_zip_contains_versioned_bundle(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stage = root / "stage"
            stage.mkdir()
            binary = root / packaging.BINARY
            binary.write_bytes(b"fixture")
            output = root / "ATomImageViewer-macos-arm64.zip"

            def run(*args):
                if args[:4] == ("ditto", "-c", "-k", "--keepParent"):
                    bundle, archive = args[-2:]
                    self.assertEqual(bundle.name, "ATomImageViewer.app")
                    info = plistlib.loads((bundle / "Contents" / "Info.plist").read_bytes())
                    self.assertEqual(info["CFBundleShortVersionString"], "0.1.46")
                    self.assertEqual(info["CFBundleVersion"], "0.1.46")
                    archive.write_bytes(b"fixture zip")

            with patch.dict(os.environ, {"ATOM_BUILD_VERSION": "0.1.46-beta.1"}):
                with patch.object(packaging, "run", side_effect=run):
                    packaging.package_macos(binary, output, stage)
            self.assertEqual(output.read_bytes(), b"fixture zip")

    def test_sparkle_appcast_refers_to_the_exact_archive_and_tag(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / "ATomImageViewer-macos-arm64.zip"
            archive.write_bytes(b"fixture zip")
            sample_signature = base64.b64encode(bytes(64)).decode()
            environment = {
                "ATOM_BUILD_VERSION": "0.9.2-beta.2",
                "ATOM_SPARKLE_PRIVATE_KEY": "test-key-not-for-signing",
                "GITHUB_REF_NAME": "v0.9.2-beta.2",
            }
            with patch.dict(os.environ, environment), patch.object(packaging, "run"), patch.object(
                packaging.subprocess, "run",
                return_value=subprocess.CompletedProcess([], 0, stdout=sample_signature),
            ) as signer:
                packaging.write_appcast(archive, root, "1797900000")
            self.assertNotIn("ATOM_SPARKLE_PRIVATE_KEY", signer.call_args.kwargs["env"])
            xml = ET.parse(archive.with_suffix(".zip.xml"))
            enclosure = xml.find("./channel/item/enclosure")
            self.assertEqual(enclosure.attrib["length"], str(archive.stat().st_size))
            self.assertTrue(enclosure.attrib["url"].endswith("/v0.9.2-beta.2/" + archive.name))
            self.assertEqual(xml.findtext(".//{http://www.andymatuschak.org/xml-namespaces/sparkle}version"), "1797900000")

    def notary(self, status, reject_gatekeeper=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stage = root / "stage"
            stage.mkdir()
            bundle = stage / "ATomImageViewer.app"
            bundle.mkdir()
            output = root / "final.zip"
            output.write_bytes(b"previous")
            calls = []

            def run(args, **kwargs):
                args = tuple(args)
                calls.append(args)
                if args[:4] == ("ditto", "-c", "-k", "--keepParent"):
                    args[-1].write_bytes(b"stapled" if args[-1].name == "notarized.zip" else b"upload")
                if args[:3] == ("xcrun", "notarytool", "submit"):
                    self.assertEqual(args[4:6], ("--keychain-profile", "probe-profile"))
                    self.assertTrue(kwargs["capture_output"])
                    return subprocess.CompletedProcess(args, 0, stdout=json.dumps({
                        "id": "test-submission", "status": status,
                    }))
                if args[0] == "spctl":
                    self.assertEqual(output.read_bytes(), b"previous")
                    if reject_gatekeeper:
                        raise subprocess.CalledProcessError(1, args)
                return subprocess.CompletedProcess(args, 0)

            with patch.object(packaging.subprocess, "run", side_effect=run):
                if status != "Accepted":
                    with self.assertRaisesRegex(RuntimeError, "test-submission"):
                        packaging.notarize(bundle, output, stage, "Developer ID", "probe-profile")
                elif reject_gatekeeper:
                    with self.assertRaises(subprocess.CalledProcessError):
                        packaging.notarize(bundle, output, stage, "Developer ID", "probe-profile")
                else:
                    packaging.notarize(bundle, output, stage, "Developer ID", "probe-profile")
            return calls, output.read_bytes()

    def test_only_verified_archive_replaces_previous_output(self):
        calls, result = self.notary("Accepted")
        self.assertEqual(result, b"stapled")
        self.assertEqual(calls[-1][:4], ("spctl", "--assess", "--type", "execute"))
        self.assertEqual(calls[-2][:3], ("xcrun", "stapler", "validate"))
        self.assertEqual(calls[-2][-1], calls[-1][-1])
        self.assertEqual(calls[-1][-1].parent.name, "verified")

    def test_notary_rejection_does_not_replace_previous_output(self):
        calls, result = self.notary("Invalid")
        self.assertEqual(result, b"previous")
        self.assertFalse(any(args[:2] == ("xcrun", "stapler") for args in calls))

    def test_gatekeeper_rejection_does_not_replace_previous_output(self):
        calls, result = self.notary("Accepted", reject_gatekeeper=True)
        self.assertEqual(result, b"previous")
        self.assertEqual(calls[-1][0], "spctl")


if __name__ == "__main__":
    unittest.main()
