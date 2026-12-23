"""Package an already built native viewer on the target operating system."""

import argparse
import base64
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET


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
    build_version = os.environ.get("ATOM_BUILD_VERSION")
    if not build_version:
        manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        match = re.search(r'^version = "([^"]+)"$', manifest, re.MULTILINE)
        build_version = match.group(1) if match else ""
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-dev|-beta\.[1-9][0-9]*)?", build_version):
        raise ValueError("Expected a numeric application version with an optional dev or beta suffix")
    return build_version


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
        f"Version: {version().replace('-', '~', 1)}\n"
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
    run("dpkg-deb", "--root-owner-group", "--build", root, output)
    run("dpkg-deb", "--contents", output)


def package_macos(binary, output, stage, developer_id=None, notary_profile=None):
    bundle = stage / f"{BINARY}.app"
    contents = bundle / "Contents"
    install(binary, contents / "MacOS" / BINARY, 0o755)
    info = contents / "Info.plist"
    bundle_version = version().split("-", 1)[0]
    document_types = [uti for uti, _ in DOCUMENT_TYPES]
    properties = {
        "CFBundleDisplayName": NAME,
        "CFBundleName": NAME,
        "CFBundleIdentifier": MACOS_ID,
        "CFBundleExecutable": BINARY,
        "CFBundlePackageType": "APPL",
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en", "cs"],
        "CFBundleShortVersionString": bundle_version,
        "CFBundleVersion": bundle_version,
        "CFBundleIconFile": ICON,
        "NSHighResolutionCapable": True,
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": "Image",
            "CFBundleTypeRole": "Viewer",
            "LSHandlerRank": "Alternate",
            "LSItemContentTypes": document_types,
        }],
    }
    sparkle_tools = os.environ.get("ATOM_SPARKLE_TOOLS")
    sparkle_key = os.environ.get("ATOM_SPARKLE_PUBLIC_KEY")
    if sparkle_tools or sparkle_key:
        if not (sparkle_tools and sparkle_key):
            raise ValueError("Both the verified Sparkle tool directory and public key are required")
        if len(base64.b64decode(sparkle_key, validate=True)) != 32:
            raise ValueError("Invalid Sparkle public key")
        tool_dir = Path(sparkle_tools)
        helper = tool_dir / "AtomViewerUpdate.app"
        run("codesign", "--verify", "--deep", "--strict", helper)
        shutil.copytree(helper, contents / "Helpers" / helper.name, symlinks=True)
        properties.update(
            CFBundleVersion=str(int(os.environ["SOURCE_DATE_EPOCH"])),
            SUPublicEDKey=sparkle_key,
            SUEnableAutomaticChecks=False,
            SUVerifyUpdateBeforeExtraction=True,
        )
    info.write_bytes(plistlib.dumps(properties))
    run("plutil", "-lint", info)
    resources = contents / "Resources"
    install(ROOT / "LICENSE", resources / "LICENSE", 0o644)
    install(ROOT / "THIRD_PARTY_NOTICES.md", resources / "THIRD_PARTY_NOTICES.md", 0o644)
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
    if sparkle_tools:
        install(Path(sparkle_tools) / "LICENSE", resources / "SPARKLE-LICENSE", 0o644)
    if developer_id:
        notarize(bundle, output, stage, developer_id, notary_profile)
    else:
        # Keep a verifiable bundle before and after creating the Finder-ready ZIP.
        run("codesign", "--force", "--sign", "-", bundle)
        run("codesign", "--verify", "--strict", bundle)
        archive = stage / "application.zip"
        run("ditto", "-c", "-k", "--keepParent", bundle, archive)
        archive.replace(output)
    if sparkle_tools:
        write_appcast(output, Path(sparkle_tools), properties["CFBundleVersion"])


def write_appcast(output, tools, build_number):
    repository = "tprochazka/atom-image-viewer"
    tag = os.environ["GITHUB_REF_NAME"]
    current = version()
    if tag not in (current, f"v{current}"):
        raise ValueError("Sparkle appcasts are generated for the corresponding GitHub release tag")
    signer = tools / "sign_update"
    run("codesign", "--verify", "--strict", signer)
    environment = os.environ.copy()
    private_key = environment.pop("ATOM_SPARKLE_PRIVATE_KEY")
    if not private_key.strip():
        raise ValueError("The Sparkle signing key is missing")
    signed = subprocess.run(
        [signer, "-p", "--ed-key-file", "-", output],
        input=private_key + "\n", capture_output=True, check=True, text=True, env=environment,
    ).stdout.strip()
    if len(base64.b64decode(signed, validate=True)) != 64:
        raise ValueError("Sparkle did not produce an EdDSA signature")

    namespace = "http://www.andymatuschak.org/xml-namespaces/sparkle"
    ET.register_namespace("sparkle", namespace)
    rss = ET.Element("rss", {"version": "2.0"})
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = NAME
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = current
    ET.SubElement(item, f"{{{namespace}}}version").text = build_number
    ET.SubElement(item, f"{{{namespace}}}shortVersionString").text = current
    ET.SubElement(item, "enclosure", {
        "url": f"https://github.com/{repository}/releases/download/{tag}/{output.name}",
        "length": str(output.stat().st_size),
        "type": "application/octet-stream",
        f"{{{namespace}}}edSignature": signed,
    })
    ET.ElementTree(rss).write(output.with_suffix(".zip.xml"), encoding="utf-8", xml_declaration=True)


def notarize(bundle, output, stage, developer_id, notary_profile):
    run("codesign", "--force", "--options", "runtime", "--timestamp", "--sign", developer_id, bundle)
    run("codesign", "--verify", "--strict", bundle)
    submission = stage / "submission.zip"
    run("ditto", "-c", "-k", "--keepParent", bundle, submission)
    keychain = os.environ.get("ATOM_MACOS_NOTARY_KEYCHAIN")
    keychain_option = ["--keychain", keychain] if keychain else []
    result = subprocess.run(
        [
            "xcrun", "notarytool", "submit", submission,
            "--keychain-profile", notary_profile, *keychain_option, "--wait", "--output-format", "json",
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
    if args.platform == "macOS" and args.output.suffix.lower() != ".zip":
        parser.error("macOS bundles must use a .zip output")

    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(
        prefix="atomviewer-package-", dir=output.parent if args.platform == "macOS" else None
    ) as stage:
        if args.platform == "macOS":
            package_macos(args.binary, output, Path(stage), args.developer_id, args.notary_profile)
        else:
            package_linux(args.binary, output, Path(stage))


if __name__ == "__main__":
    main()
