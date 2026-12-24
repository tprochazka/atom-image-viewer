"""Assemble the attributions for the locked Windows QA executable."""

from html import unescape
import json
from pathlib import Path
import re
import subprocess
import sys


TARGET = "x86_64-pc-windows-msvc"
ROOT = Path(__file__).resolve().parents[1]
NOTICES = ROOT / "THIRD_PARTY_NOTICES.md"
UPSTREAM_REVISIONS = {
    "accesskit": ("0.25.2", "f3026222559c7f5f46d8f25cb7404de68eb149f0"),
    "accesskit_consumer": ("0.39.2", "f3026222559c7f5f46d8f25cb7404de68eb149f0"),
    "accesskit_windows": ("0.35.2", "f3026222559c7f5f46d8f25cb7404de68eb149f0"),
    "accesskit_winit": ("0.34.2", "f3026222559c7f5f46d8f25cb7404de68eb149f0"),
    "clipboard-win": ("5.4.3", "ed27008ae5d1f10cfbb266de039f0fb35fd05a56"),
    "fluent-langneg": ("0.13.1", "7fdc590466ea63ca2367ac10fb1b881fe561f1a8"),
    "intl_pluralrules": ("7.0.2", "d0715d5b7cca72e228d6e6c4de154bd30dfdd06a"),
    "profiling": ("1.0.18", "8271551172eb6fa4cba47369aedd93790c623df9"),
}
VENDORED = {
    name: ROOT / "third_party" / name / "Cargo.toml"
    for name in ("arboard", "egui-winit", "glutin-winit", "smithay-clipboard", "winit")
}
EGUI = {"ecolor", "eframe", "egui", "egui-wgpu", "egui-winit", "emath", "epaint", "epaint_default_fonts"}
NOTICE_FILE = re.compile(r"^(licen[sc]e|notice|copying|unlicense|copyright)([._-]|$)", re.I)
LICENSE_BLOCK = re.compile(r"^### `([^/`\n]+/[^/`\n]+)`\n\n~~~~text\n(.*?)\n~~~~$", re.M | re.S)


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")


def rust_library_notices():
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT, encoding="utf-8")
    docs = Path(sysroot.strip()) / "share/doc/rust"
    copyright_html = (docs / "COPYRIGHT-library.html").read_text(encoding="utf-8")
    copyright_text = unescape(re.sub(r"<[^>]+>", "", copyright_html))
    licenses = ("Apache-2.0.txt", "MIT.txt", "BSD-2-Clause.txt", "Unicode-3.0.txt", "LLVM-exception.txt")
    return [copyright_text.strip()] + [
        f"{name}\n{(docs / 'licenses' / name).read_text(encoding='utf-8').strip()}"
        for name in licenses
    ]


def upstream_notices():
    sections = {}
    for key, text in LICENSE_BLOCK.findall(NOTICES.read_text(encoding="utf-8")):
        family, filename = key.split("/")
        files = sections.setdefault(family, {})
        if filename in files:
            raise ValueError(f"Duplicate license section: {key}")
        files[filename] = text
    return sections


def files_for(package, location, supplements):
    name, version = package["name"], package["version"]
    paths = sorted(p for p in location.iterdir() if p.is_file() and NOTICE_FILE.match(p.name))
    if package["license_file"]:
        paths.append(location / package["license_file"])
    if name == "epaint_default_fonts":
        paths += sorted((location / "fonts").glob("*.txt"))
    family = None
    if not paths or name == "epaint_default_fonts":
        if name in EGUI and version == "0.37.0":
            family = "egui"
        elif name in UPSTREAM_REVISIONS:
            expected_version, expected_revision = UPSTREAM_REVISIONS[name]
            revision = json.loads((location / ".cargo_vcs_info.json").read_text())["git"]["sha1"]
            if (version, revision) != (expected_version, expected_revision):
                raise ValueError(f"Review upstream notices for {name} {version}")
            family = "accesskit" if name.startswith("accesskit") else name
    if not paths and family is None:
        raise ValueError(f"No verified license files for {name} {version}")
    for path in dict.fromkeys(paths):
        yield path.name, path.read_text(encoding="utf-8-sig")
    if family is not None:
        yield from sorted(supplements[family].items())


def main(destination):
    supplements = upstream_notices()
    package_ids = {
        line.split(" (", 1)[0]
        for line in cargo(
            "tree", "--locked", "--offline", "--target", TARGET, "--features",
            "qa-distribution", "--edges", "normal", "--prefix", "none", "--format", "{p}"
        ).splitlines()
    }
    packages = json.loads(cargo(
        "metadata", "--format-version", "1", "--locked", "--offline",
        "--filter-platform", TARGET, "--features", "qa-distribution"
    ))["packages"]
    selected = [
        p for p in packages
        if (p["source"] or p["name"] in VENDORED) and f'{p["name"]} v{p["version"]}' in package_ids
    ]
    if len(selected) + 1 != len(package_ids):
        raise ValueError("Cargo's dependency list did not match its package metadata")
    chunks = [
        "ATom Image Viewer · Third-party notices",
        "This software is based in part on the work of the Independent JPEG Group.",
        "SQLite is in the public domain. https://sqlite.org/copyright.html",
        "Google Material Symbols Outlined, first_page and last_page, adapted to egui vectors. "
        "Copyright Google LLC. Apache-2.0. https://github.com/google/material-design-icons",
        supplements["material-symbols"]["LICENSE"].strip(),
    ]
    chunks.extend(rust_library_notices())
    for package in sorted(selected, key=lambda p: (p["name"], p["version"])):
        name, version = package["name"], package["version"]
        location = Path(package["manifest_path"]).parent
        if name in VENDORED:
            if Path(package["manifest_path"]).resolve() != VENDORED[name].resolve():
                raise ValueError(f"Unexpected local checkout for {name} {version}")
        elif not package["source"].startswith("registry+https://github.com/rust-lang/crates.io-index"):
            raise ValueError(f"Review source and licence for {name} {version}")
        section = f'{name} {version}\nDeclared license: {package["license"]}'
        if name == "self_cell":
            section += "\nThis distribution uses the Apache-2.0 option."
        if package["license"] == "MPL-2.0":
            section += (
                "\nOriginal, unmodified source is available at "
                f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
            )
        chunks.append(section)
        for filename, license_text in files_for(package, location, supplements):
            chunks.append(f"{filename}\n{license_text.strip()}")
    destination.write_text("\n\n".join(chunks) + "\n", encoding="utf-8")
    print(f"Included notices for {len(selected)} Cargo packages and bundled icons.")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
