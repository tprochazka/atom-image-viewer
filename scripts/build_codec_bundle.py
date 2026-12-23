"""Build one optional image codec bundle with the native target toolchain."""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "codecs" / "Cargo.toml"
TARGET_DIR = Path(os.environ.get("ATOM_CODEC_TARGET_DIR", ROOT / "target" / "optional-codecs")).resolve()
CODECS = ("tga", "pnm", "jxl", "heif", "svg", "jp2", "jxr")
TARGETS = {
    "x86_64-pc-windows-msvc": ("win-x64", "atomcodec.dll", ".dll"),
    "x86_64-unknown-linux-gnu": ("linux-amd64", "libatomcodec.so", ".so"),
    "aarch64-apple-darwin": ("macos-arm64", "libatomcodec.dylib", ".dylib"),
    "x86_64-apple-darwin": ("macos-x64", "libatomcodec.dylib", ".dylib"),
}


def copy_licenses(packages, destination):
    destination.mkdir()
    entries = []
    pattern = re.compile(r"^(LICENSE|COPYING|NOTICE)([._-]|$)", re.IGNORECASE)
    for package in packages:
        if not (package["source"] or "").startswith("registry+"):
            continue
        registry = Path(package["manifest_path"]).parent
        files = sorted(path for path in registry.iterdir() if path.is_file() and pattern.match(path.name))
        # The alloc-stdlib crate omits the shared BSD terms included by its sibling.
        if not files and (package["name"], package["version"]) == ("alloc-stdlib", "0.2.4"):
            sibling = next(p for p in packages if p["name"] == "alloc-no-stdlib"
                           and p["repository"] == package["repository"])
            files = [Path(sibling["manifest_path"]).with_name("LICENSE")]
        if not files:
            raise RuntimeError(f"No license files for {package['name']} {package['version']}")
        folder = destination / f"{package['name']}-{package['version']}"
        folder.mkdir()
        for file in files:
            shutil.copy2(file, folder)
        entries.append(f"{package['name']} {package['version']} | {package['license']} | {package['repository']}")
    jxr = destination / "jxrlib-1.4.8"
    jxr.mkdir()
    shutil.copy2(ROOT / "codecs" / "vendor" / "jxrlib" / "LICENSE", jxr)
    entries.append("jxrlib 1.4.8 | BSD-2-Clause | https://github.com/mircomir/jxrlib")
    (destination / "dependencies.txt").write_text("\n".join(entries) + "\n", encoding="utf-8")


def smoke_test(modules):
    """Load each module and test the public ABI against bounded synthetic images."""
    fixtures = ROOT / "codecs" / "tests" / "fixtures"
    allocate_type = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32)
    arg_types = (ctypes.c_char_p, ctypes.c_size_t, ctypes.c_void_p, allocate_type)
    ppm = b"P6\n2 2\n255\n" + bytes([90, 30, 180]) * 4
    svg = b'<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="red"/></svg>'
    for codec, module in zip(CODECS, modules, strict=True):
        library = ctypes.CDLL(str(module))
        full = library.atomviewer_decode_rgba_v1
        full.argtypes, full.restype = arg_types, ctypes.c_int
        result = []

        @allocate_type
        def allocate(_, width, height):
            if not 0 < width * height <= 256 * 256:
                return None
            buffer = ctypes.create_string_buffer(width * height * 4)
            result.append((width, height, buffer))
            return ctypes.addressof(buffer)

        if full(b"invalid", 7, 1, allocate) == 0:
            raise RuntimeError(f"{module.name} accepted invalid data")
        if codec == "svg":
            sized = library.atomviewer_decode_rgba_at_size_v1
            sized.argtypes, sized.restype = (*arg_types, ctypes.c_uint32), ctypes.c_int
            status = sized(svg, len(svg), 1, allocate, 40)
            expected = (40, 20)
        elif codec == "jxr":
            input_bytes = (fixtures / "synthetic.jxr").read_bytes()
            status = full(input_bytes, len(input_bytes), 1, allocate)
            if status != 0 or len(result) != 1 or result[0][:2] != (192, 128):
                raise RuntimeError(f"{module.name} failed its full image decode smoke test")
            result.clear()
            sized = library.atomviewer_decode_rgba_at_size_v1
            sized.argtypes, sized.restype = (*arg_types, ctypes.c_uint32), ctypes.c_int
            status = sized(input_bytes, len(input_bytes), 1, allocate, 40)
            expected = (48, 32)
        elif codec in ("pnm", "jp2", "heif"):
            input_bytes, expected = {
                "pnm": (ppm, (2, 2)),
                "jp2": ((fixtures / "synthetic.jp2").read_bytes(), (256, 160)),
                "heif": ((fixtures / "synthetic.heic").read_bytes(), (32, 24)),
            }[codec]
            status = full(input_bytes, len(input_bytes), 1, allocate)
        else:
            continue
        if status != 0 or len(result) != 1 or result[0][:2] != expected:
            raise RuntimeError(f"{module.name} failed its image decode smoke test")
        if codec == "svg" and result[0][2].raw[:4] != bytes([255, 0, 0, 255]):
            raise RuntimeError(f"{module.name} returned unexpected pixels")


def bundle_revision(target, developer_id=None):
    # Compare codec inputs, independently of timestamps, signatures and ZIP bytes.
    codec = ROOT / "codecs"
    files = [
        MANIFEST, codec / "Cargo.lock", codec / "build.rs",
        ROOT / "rust-toolchain.toml", Path(__file__).resolve(),
    ]
    for directory in (codec / "src", codec / "vendor"):
        files.extend(path for path in directory.rglob("*") if path.is_file())
    digest = hashlib.sha256(f"{target}\0{developer_id or ''}".encode())
    for file in sorted(files):
        digest.update(file.relative_to(ROOT).as_posix().encode() + b"\0")
        digest.update(hashlib.sha256(file.read_bytes()).digest())
    return digest.hexdigest()


def build(target, jobs, developer_id=None):
    platform, artifact, suffix = TARGETS[target]
    env = os.environ.copy()
    if target.endswith("windows-msvc"):
        env["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"] = "-C target-feature=+crt-static"
    if target.endswith("apple-darwin"):
        env.setdefault("MACOSX_DEPLOYMENT_TARGET", "12.0")
    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    stage = dist / ("optional-codecs" if platform == "win-x64" else f"optional-codecs-{platform}")
    (stage / "codecs").mkdir(parents=True, exist_ok=True)
    archive = dist / f"ATomImageViewer-codecs-{platform}.zip"
    with TemporaryDirectory(prefix="atomcodec-", dir=dist) as temp:
        bundle = Path(temp)
        modules = []
        for codec in CODECS:
            # Keep full optimization for JPEG XL while eliminating cross-crate dead code.
            profile = "jpeg-xl-release" if codec == "jxl" else "release"
            args = ["cargo", "build", "--locked", "--profile", profile, "--manifest-path", str(MANIFEST),
                    "--target-dir", str(TARGET_DIR), "--target", target, "--features", codec]
            if jobs:
                args += ["--jobs", str(jobs)]
            subprocess.run(args, cwd=ROOT, env=env, check=True)
            module = bundle / "codecs" / f"aiv_codec_{codec}{suffix}"
            module.parent.mkdir(exist_ok=True)
            shutil.copy2(TARGET_DIR / target / profile / artifact, module)
            if target.endswith("apple-darwin"):
                options = ["--timestamp", "--options", "runtime"] if developer_id else []
                subprocess.run(
                    ["codesign", "--force", *options, "--sign", developer_id or "-", str(module)],
                    check=True,
                )
                subprocess.run(["codesign", "--verify", "--strict", str(module)], check=True)
            modules.append(module)
        # Windows keeps loaded DLLs mapped until the verifier exits.
        subprocess.run(
            [sys.executable, str(Path(__file__).resolve()), "--target", target,
             "--smoke-directory", str(bundle / "codecs")],
            cwd=ROOT, check=True,
        )
        data = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1",
             "--manifest-path", str(MANIFEST), "--features", ",".join(CODECS),
             "--filter-platform", target], cwd=ROOT, env=env, text=True,
        )
        copy_licenses(json.loads(data)["packages"], bundle / "codec-dependency-licenses")
        for file in (ROOT / "LICENSE", ROOT / "THIRD_PARTY_NOTICES.md", ROOT / "codecs" / "README.md"):
            shutil.copy2(file, bundle)
        revision = bundle_revision(target, developer_id)
        (bundle / "codecs" / "bundle-revision").write_text(revision + "\n", encoding="ascii")
        zip_path = bundle / "bundle.zip"
        with ZipFile(zip_path, "w", ZIP_DEFLATED, compresslevel=6, strict_timestamps=False) as output:
            for file in sorted(bundle.rglob("*")):
                if file.is_file() and file != zip_path:
                    output.write(file, file.relative_to(bundle).as_posix())
        installed = [stage / "codecs" / module.name for module in modules]
        for module, destination in zip(modules, installed, strict=True):
            shutil.copy2(module, destination)
        shutil.copy2(bundle / "codecs" / "bundle-revision", stage / "codecs")
        zip_path.replace(archive)
        archive.with_suffix(".zip.revision").write_text(revision + "\n", encoding="ascii")
    return {"Archive": str(archive), "Modules": list(map(str, installed))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=TARGETS, required=True)
    parser.add_argument("--jobs", type=int)
    parser.add_argument("--developer-id", help="Sign macOS codecs with the same Developer ID as the viewer")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--smoke-directory", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.developer_id and not args.target.endswith("apple-darwin"):
        parser.error("--developer-id is only supported for macOS")
    host = next(line[6:] for line in subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True).splitlines()
                if line.startswith("host: "))
    if host != args.target:
        parser.error(f"the codec smoke test needs a native {args.target} host (current host: {host})")
    if args.smoke_directory is not None:
        suffix = TARGETS[args.target][2]
        smoke_test([args.smoke_directory.resolve() / f"aiv_codec_{codec}{suffix}" for codec in CODECS])
        return
    result = build(args.target, args.jobs, args.developer_id)
    print(json.dumps(result) if args.json else result["Archive"])


if __name__ == "__main__":
    main()
