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

DOCUMENT_TYPES = (
    ("public.jpeg", "image/jpeg"),
    ("public.png", "image/png"),
    ("com.compuserve.gif", "image/gif"),
    ("org.webmproject.webp", "image/webp"),
    ("com.microsoft.bmp", "image/bmp"),
    ("public.tiff", "image/tiff"),
    ("com.microsoft.ico", "image/vnd.microsoft.icon"),
)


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
    run("dpkg-deb", "--root-owner-group", "--build", root, output)
    run("dpkg-deb", "--contents", output)


def package_macos(binary, output, stage):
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
    # Ad-hoc signing preserves a verifiable bundle for internal testing.
    run("codesign", "--force", "--sign", "-", bundle)
    run("codesign", "--verify", "--strict", bundle)
    with tarfile.open(output, "w:gz") as archive:
        archive.add(bundle, arcname=bundle.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("Linux", "macOS"))
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="atomviewer-package-") as stage:
        package = package_macos if args.platform == "macOS" else package_linux
        package(args.binary, output, Path(stage))


if __name__ == "__main__":
    main()
