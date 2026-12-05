"""Package an already built native viewer on the target operating system."""

import argparse
import json
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile


ROOT = Path(__file__).resolve().parents[1]
APP = json.loads((ROOT / "app-identity.json").read_text(encoding="utf-8"))
NAME = APP["display_name"]
BINARY = APP["cargo_binary"]
LINUX_ID = APP["app_id"]
MACOS_ID = "cz." + APP["app_id"].lower()
ICON = "AppIcon"

DOCUMENT_TYPES = json.loads((ROOT / "image-document-types.json").read_text(encoding="utf-8"))


def run(*arguments):
    subprocess.run(arguments, check=True)


def version():
    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^version = "(\d+\.\d+\.\d+)"$', manifest, re.MULTILINE)
    if not match:
        raise ValueError("Cargo.toml must specify a numeric application version")
    return match.group(1)


def install(source, destination, mode):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    destination.chmod(mode)


def package_linux(binary, output, stage):
    root = stage / "linux"
    install(binary, root / "usr/bin" / BINARY, 0o755)
    install(
        ROOT / "assets/icons/app-64.png",
        root / f"usr/share/icons/hicolor/64x64/apps/{LINUX_ID}.png",
        0o644,
    )
    launcher = root / f"usr/share/applications/{LINUX_ID}.desktop"
    launcher.parent.mkdir(parents=True)
    mime_types = ";".join(mime for _, mime in DOCUMENT_TYPES)
    launcher.write_text(
        "[Desktop Entry]\n"
        "Type=Application\n"
        f"Name={NAME}\n"
        "Comment=Browse photos and play slideshows\n"
        "Comment[cs]=Prohlížení fotografií a prezentací\n"
        f"Exec={BINARY} %f\n"
        f"Icon={LINUX_ID}\n"
        "Terminal=false\n"
        "Categories=Graphics;Viewer;\n"
        f"MimeType={mime_types};image/x-icon;\n",
        encoding="utf-8",
    )
    run("desktop-file-validate", launcher)
    control = root / "DEBIAN/control"
    control.parent.mkdir()
    control.write_text(
        "Package: atom-image-viewer\n"
        f"Version: {version()}\n"
        "Architecture: amd64\n"
        "Maintainer: ATomSoft <support@atomsoft.cz>\n"
        "Section: graphics\n"
        "Priority: optional\n"
        "Depends: libc6 (>= 2.39), libglib2.0-0t64 | libglib2.0-0, libgcc-s1, libegl1, libgl1, libx11-6, "
        "libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0\n"
        "Recommends: libvulkan1, libgl1-mesa-dri, zenity\n"
        "Description: GPU photo viewer and persistent slideshows\n",
        encoding="utf-8",
    )
    # The source release includes this license. No change to a user's MIME preferences.
    docs = root / "usr/share/doc/atom-image-viewer"
    install(ROOT / "LICENSE", docs / "copyright", 0o644)
    install(ROOT / "THIRD_PARTY_NOTICES.md", docs / "THIRD_PARTY_NOTICES.md", 0o644)
    install(ROOT / "third_party/arboard/LICENSE-MIT.txt", docs / "arboard-MIT.txt", 0o644)
    install(ROOT / "third_party/winit/LICENSE", docs / "winit-LICENSE-APACHE", 0o644)
    install(ROOT / "third_party/smithay-clipboard/LICENSE", docs / "smithay-clipboard-MIT.txt", 0o644)
    for license_name in ("LICENSE-APACHE", "LICENSE-MIT"):
        install(ROOT / "third_party/egui-winit" / license_name, docs / f"egui-winit-{license_name}", 0o644)
        install(ROOT / "docs/licenses/libjpeg-turbo-rs" / license_name, docs / f"libjpeg-turbo-rs-{license_name}", 0o644)
    install(ROOT / "docs/licenses/ashpd/LICENSE", docs / "ashpd-MIT.txt", 0o644)
    run("dpkg-deb", "--root-owner-group", "--build", root, output)
    run("dpkg-deb", "--contents", output)


def package_macos(binary, output, stage, developer_id=None, notary_profile=None):
    bundle = stage / f"{NAME}.app"
    contents = bundle / "Contents"
    install(binary, contents / "MacOS" / BINARY, 0o755)
    info = contents / "Info.plist"
    document_types = [uti for uti, _ in DOCUMENT_TYPES]
    info.write_bytes(plistlib.dumps({
        "CFBundleDisplayName": NAME,
        "CFBundleName": NAME,
        "CFBundleIdentifier": MACOS_ID,
        "CFBundleExecutable": BINARY,
        "CFBundlePackageType": "APPL",
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en", "cs"],
        "CFBundleShortVersionString": version(),
        "CFBundleVersion": version(),
        "CFBundleIconFile": ICON,
        "NSHighResolutionCapable": True,
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": "Image",
            "CFBundleTypeRole": "Viewer",
            "LSHandlerRank": "Alternate",
            "LSItemContentTypes": document_types,
        }],
    }))
    run("plutil", "-lint", info)
    resources = contents / "Resources"
    install(ROOT / "LICENSE", resources / "LICENSE", 0o644)
    install(ROOT / "THIRD_PARTY_NOTICES.md", resources / "THIRD_PARTY_NOTICES.md", 0o644)
    install(ROOT / "third_party/arboard/LICENSE-MIT.txt", resources / "arboard-MIT.txt", 0o644)
    install(ROOT / "third_party/winit/LICENSE", resources / "winit-LICENSE-APACHE", 0o644)
    for license_name in ("LICENSE-APACHE", "LICENSE-MIT"):
        install(ROOT / "third_party/egui-winit" / license_name, resources / f"egui-winit-{license_name}", 0o644)
        install(ROOT / "docs/licenses/libjpeg-turbo-rs" / license_name, resources / f"libjpeg-turbo-rs-{license_name}", 0o644)
    iconset = stage / f"{ICON}.iconset"
    iconset.mkdir()
    for points in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            pixels = str(points * scale)
            run(
                "sips", "-z", pixels, pixels, ROOT / "assets/icons/app-master.png",
                "--out", iconset / f"icon_{points}x{points}{suffix}.png",
            )
    run("iconutil", "-c", "icns", iconset, "-o", resources / f"{ICON}.icns")
    if developer_id:
        notarize(bundle, output, stage, developer_id, notary_profile)
        return
    # Ad-hoc signing preserves a verifiable bundle for internal testing.
    run("codesign", "--force", "--sign", "-", bundle)
    run("codesign", "--verify", "--strict", bundle)
    with tarfile.open(output, "w:gz") as archive:
        archive.add(bundle, arcname=bundle.name)


def notarize(bundle, output, stage, developer_id, notary_profile):
    run("codesign", "--force", "--options", "runtime", "--timestamp", "--sign", developer_id, bundle)
    run("codesign", "--verify", "--strict", bundle)
    submission = stage / "submission.zip"
    run("ditto", "-c", "-k", "--keepParent", bundle, submission)
    result = subprocess.run(
        [
            "xcrun", "notarytool", "submit", submission,
            "--keychain-profile", notary_profile, "--wait", "--output-format", "json",
        ],
        check=True, capture_output=True, text=True, timeout=1200,
    )
    receipt = json.loads(result.stdout)
    if receipt.get("status") != "Accepted":
        raise RuntimeError(f"Apple notarization returned {receipt.get('status')}: {receipt.get('id')}")
    run("xcrun", "stapler", "staple", bundle)
    run("xcrun", "stapler", "validate", bundle)
    archive = stage / "notarized.zip"
    run("ditto", "-c", "-k", "--keepParent", bundle, archive)

    # Reopen the actual distribution archive to check packaging kept its ticket.
    extracted = stage / "verified"
    run("ditto", "-x", "-k", archive, extracted)
    restored = extracted / bundle.name
    run("codesign", "--verify", "--strict", restored)
    run("xcrun", "stapler", "validate", restored)
    run("spctl", "--assess", "--type", "execute", restored)
    archive.replace(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("Linux", "macOS"))
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--developer-id", help="macOS Developer ID Application signing identity")
    parser.add_argument("--notary-profile", help="profile already stored with notarytool")
    args = parser.parse_args()
    if args.developer_id or args.notary_profile:
        if args.platform != "macOS" or not args.developer_id or not args.notary_profile:
            parser.error("--developer-id and --notary-profile must be supplied together for macOS")
        if args.output.suffix.lower() != ".zip":
            parser.error("notarized macOS bundles must use a .zip output")

    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(
        prefix="atomviewer-package-", dir=output.parent if args.developer_id else None
    ) as stage:
        if args.platform == "macOS":
            package_macos(args.binary, output, Path(stage), args.developer_id, args.notary_profile)
        else:
            package_linux(args.binary, output, Path(stage))


if __name__ == "__main__":
    main()
