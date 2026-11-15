#!/usr/bin/env python3
"""Prepare the licensed photo tree described by web/data/demo-photos.json.

The downloader uses only Python's standard library. It is safe to rerun: files
with the expected digest are reused, missing files are downloaded, and existing
files with unknown content are reported and never replaced.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path, PurePosixPath
from typing import Any


REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_MANIFEST = REPO_ROOT / "web" / "data" / "demo-photos.json"
DEFAULT_ROOT = Path(r"D:\FotoDemo")
USER_AGENT = "ATomImageViewer-DemoPhotoPack/1.0 (licensed sample image downloader)"
LEGACY_SIDECAR_HASHES = {
    # Exact hashes of the first verified 28-photo pack written by this script.
    "demo-photos.json": "7821607f8a602d58cb9b41b038c31b56730c6bcf303647ee730e41f283830072",
    "photo-credits.csv": "8245ba7f6d5743fb9f9cf76f85ec15b4f231abd1494a9d1ea59c143216d7f474",
    "photo-credits.md": "a98f6294a36da87ba8557b03d09bb6d31fe0716b3bf0d6b8dcf5a2ed29373214",
    "photo-credits.html": "175ef2f5e826f108e660b0ca7fe464bda5da36b6a5e93b2d22c3b6453cc3dffc",
}
PACK_STATE = REPO_ROOT / ".local" / "demo-photo-pack-state.json"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def safe_relative_path(value: Any, label: str) -> PurePosixPath:
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{label} must be a non-empty relative path")
    path = PurePosixPath(value)
    if path.is_absolute() or any(part in ("", ".", "..") for part in path.parts):
        raise ValueError(f"{label} must not be absolute or contain traversal: {value!r}")
    if "\\" in value or re.match(r"^[A-Za-z]:", value):
        raise ValueError(f"{label} must use a portable relative path: {value!r}")
    return path


def load_manifest(path: Path) -> tuple[dict[str, Any], list[tuple[dict[str, Any], Path | None, Path]]]:
    with path.open("r", encoding="utf-8") as stream:
        manifest = json.load(stream)
    if manifest.get("schemaVersion") != 1:
        raise ValueError("unsupported or missing schemaVersion (expected 1)")
    categories = manifest.get("categories")
    if not isinstance(categories, list) or not categories:
        raise ValueError("manifest must contain a non-empty categories array")

    entries: list[tuple[dict[str, Any], Path | None, Path]] = []
    seen_paths: set[str] = set()
    for category in categories:
        if not isinstance(category, dict):
            raise ValueError("each category must be an object")
        folder = safe_relative_path(category.get("folder"), "category.folder")
        photos = category.get("photos")
        if not isinstance(photos, list):
            raise ValueError(f"category {category.get('id')!r} must contain a photos array")
        for photo in photos:
            if not isinstance(photo, dict):
                raise ValueError("each photo must be an object")
            for field in ("id", "title", "creator", "sourcePage", "imageUrl", "license", "licenseUrl"):
                if not isinstance(photo.get(field), str) or not photo[field].strip():
                    raise ValueError(f"photo {photo.get('id')!r} is missing {field}")
            demo_rel = safe_relative_path(photo.get("demoPath"), "photo.demoPath")
            if demo_rel.parts[: len(folder.parts)] != folder.parts:
                raise ValueError(f"photo {photo.get('id')!r} demoPath must stay inside {folder.as_posix()}")
            digest = photo.get("sha256")
            if digest is not None and digest != "" and (
                not isinstance(digest, str) or not re.fullmatch(r"[a-f0-9]{64}", digest)
            ):
                raise ValueError(f"photo {photo['id']!r} must have a lowercase SHA-256 digest")
            if photo.get("provisioned", True) and not digest:
                raise ValueError(f"provisioned photo {photo['id']!r} must have a SHA-256 digest")
            if not photo["imageUrl"].startswith("https://") or not photo["sourcePage"].startswith("https://"):
                raise ValueError(f"photo {photo['id']!r} URLs must use HTTPS")
            if photo.get("status", "active") not in ("active", "excluded"):
                raise ValueError(f"photo {photo['id']!r} status must be active or excluded")
            if not isinstance(photo.get("includeOnWeb", "assetPath" in photo), bool):
                raise ValueError(f"photo {photo['id']!r} includeOnWeb must be a boolean")
            asset_value = photo.get("assetPath")
            if photo.get("includeOnWeb", "assetPath" in photo):
                asset_rel = safe_relative_path(asset_value, "photo.assetPath")
            elif asset_value is not None:
                asset_rel = safe_relative_path(asset_value, "photo.assetPath")
            else:
                asset_rel = None
            for relative in ([asset_rel] if asset_rel else []) + [demo_rel]:
                key = relative.as_posix().casefold()
                if key in seen_paths:
                    raise ValueError(f"duplicate path in manifest: {relative.as_posix()}")
                seen_paths.add(key)
            asset_path = REPO_ROOT.joinpath(*asset_rel.parts) if asset_rel else None
            demo_root = Path(manifest.get("demoRootLabel", "FotoDemo"))
            if demo_root.is_absolute() or ".." in demo_root.parts:
                raise ValueError("demoRootLabel must be a simple relative folder label")
            entries.append((photo, asset_path, Path(*demo_rel.parts)))
    return manifest, entries


def atomic_download(url: str, destination: Path, expected_hash: str | None) -> str:
    destination.parent.mkdir(parents=True, exist_ok=True)
    temp_name: str | None = None
    try:
        for attempt in range(6):
            request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
            try:
                response_context = urllib.request.urlopen(request, timeout=60)
                break
            except urllib.error.HTTPError as error:
                if error.code != 429 or attempt == 5:
                    raise
                retry_after = error.headers.get("Retry-After")
                try:
                    delay = min(60.0, max(2.0, float(retry_after))) if retry_after else min(30.0, 2.0 ** (attempt + 1))
                except ValueError:
                    delay = min(30.0, 2.0 ** (attempt + 1))
                print(f"RATE LIMITED; retrying {destination.name} in {delay:g}s", file=sys.stderr)
                time.sleep(delay)
        else:  # pragma: no cover - loop always breaks or raises
            raise RuntimeError("download retry loop ended unexpectedly")

        with response_context as response:
            with tempfile.NamedTemporaryFile(prefix=".demo-photo-", dir=destination.parent, delete=False) as temp:
                temp_name = temp.name
                digest = hashlib.sha256()
                while True:
                    chunk = response.read(1024 * 256)
                    if not chunk:
                        break
                    digest.update(chunk)
                    temp.write(chunk)
        actual_hash = digest.hexdigest()
        if expected_hash and actual_hash != expected_hash:
            raise ValueError(f"download hash mismatch for {destination.name}: expected {expected_hash}, got {actual_hash}")
        os.replace(temp_name, destination)
        temp_name = None
        return actual_hash
    finally:
        if temp_name:
            try:
                os.unlink(temp_name)
            except FileNotFoundError:
                pass


def copy_sidecar(source: Path, destination: Path) -> bool:
    """Copy a metadata file without replacing content the user supplied."""
    expected_hash = sha256_file(source)
    if destination.exists() or destination.is_symlink():
        if destination.is_file() and not destination.is_symlink() and sha256_file(destination) == expected_hash:
            print(f"REUSE {destination}")
            return True
        print(f"SKIP existing sidecar does not match this pack (left untouched): {destination}", file=sys.stderr)
        return False
    destination.parent.mkdir(parents=True, exist_ok=True)
    temp_name: str | None = None
    try:
        with source.open("rb") as input_stream, tempfile.NamedTemporaryFile(
            prefix=".demo-photo-", dir=destination.parent, delete=False
        ) as output_stream:
            temp_name = output_stream.name
            for chunk in iter(lambda: input_stream.read(1024 * 256), b""):
                output_stream.write(chunk)
        os.replace(temp_name, destination)
        temp_name = None
        print(f"COPIED {destination}")
        return True
    except OSError as error:
        print(f"ERROR: {destination}: {error}", file=sys.stderr)
        return False
    finally:
        if temp_name:
            try:
                os.unlink(temp_name)
            except FileNotFoundError:
                pass


def replace_known_file(source: Path, destination: Path) -> bool:
    """Atomically replace destination after its prior content was verified and backed up."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    temp_name: str | None = None
    try:
        with source.open("rb") as input_stream, tempfile.NamedTemporaryFile(
            prefix=".demo-photo-", dir=destination.parent, delete=False
        ) as output_stream:
            temp_name = output_stream.name
            for chunk in iter(lambda: input_stream.read(1024 * 256), b""):
                output_stream.write(chunk)
        os.replace(temp_name, destination)
        temp_name = None
        print(f"UPDATED {destination}")
        return True
    except OSError as error:
        print(f"ERROR: {destination}: {error}", file=sys.stderr)
        return False
    finally:
        if temp_name:
            try:
                os.unlink(temp_name)
            except FileNotFoundError:
                pass


def update_pack_sidecar(source: Path, destination: Path, previous_hash: str | None) -> bool:
    """Update only a missing sidecar or content proven to be our prior output."""
    new_hash = sha256_file(source)
    current_hash = sha256_file(destination) if destination.is_file() and not destination.is_symlink() else None
    if current_hash == new_hash:
        print(f"REUSE {destination}")
        return True
    if destination.exists() or destination.is_symlink():
        if current_hash is None or current_hash != previous_hash:
            print(f"SKIP user-edited or unknown sidecar (left untouched): {destination}", file=sys.stderr)
            return False
        backup_dir = REPO_ROOT / ".local" / "demo-photo-pack-backups"
        backup_dir.mkdir(parents=True, exist_ok=True)
        backup = backup_dir / f"{destination.name}-{current_hash}.bak"
        if backup.exists():
            if sha256_file(backup) != current_hash:
                print(f"ERROR: sidecar backup path has unexpected content: {backup}", file=sys.stderr)
                return False
        else:
            if not copy_sidecar(destination, backup):
                return False
    return replace_known_file(source, destination)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT, help=r"photo tree root (default: D:\FotoDemo)")
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST, help="manifest JSON path")
    parser.add_argument("--check", action="store_true", help="validate manifest and packaged photo checksums without network access")
    parser.add_argument("--restore", action="append", default=[], metavar="PHOTO_ID", help="explicitly reactivate one excluded photo id")
    args = parser.parse_args()

    try:
        manifest, entries = load_manifest(args.manifest)
    except (OSError, json.JSONDecodeError, ValueError) as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 2

    problems = 0
    for photo, asset_path, _demo_rel in entries:
        if photo.get("status", "active") == "excluded" or not photo.get("includeOnWeb", asset_path is not None):
            continue
        if not photo.get("provisioned", True):
            continue
        if asset_path is None:
            print(f"ERROR: web photo {photo['id']!r} is missing assetPath", file=sys.stderr)
            problems += 1
            continue
        expected = photo["sha256"]
        if not asset_path.is_file():
            print(f"ERROR: packaged asset is missing: {asset_path}", file=sys.stderr)
            problems += 1
        elif sha256_file(asset_path) != expected:
            print(f"ERROR: packaged asset checksum mismatch: {asset_path}", file=sys.stderr)
            problems += 1

    if args.check:
        if not problems:
            active_count = sum(photo.get("status", "active") == "active" for photo, _, _ in entries)
            print(f"OK: {active_count} active photo checksums and {len(entries) - active_count} excluded source records verified (offline)")
        return 1 if problems else 0

    root = args.root.expanduser().resolve()
    errors = problems
    root.mkdir(parents=True, exist_ok=True)
    manifest_changed = False
    restore_ids = set(args.restore)
    known_ids = {photo["id"] for photo, _asset_path, _demo_rel in entries}
    unknown_restore_ids = restore_ids - known_ids
    if unknown_restore_ids:
        print(f"ERROR: unknown photo id(s) in --restore: {', '.join(sorted(unknown_restore_ids))}", file=sys.stderr)
        errors += 1

    for photo, _asset_path, demo_rel in entries:
        status = photo.get("status", "active")
        if photo["id"] in restore_ids and status == "excluded":
            photo["status"] = "active"
            photo["provisioned"] = False
            photo.pop("exclusionReason", None)
            manifest_changed = True
            status = "active"
            print(f"RESTORE requested by id: {photo['id']}")
        elif status == "excluded":
            print(f"EXCLUDED {photo['id']}")
            continue

        target = root / demo_rel
        parent = root
        for part in demo_rel.parts[:-1]:
            parent = parent / part
            if parent.is_symlink():
                print(f"SKIP symlink directory left untouched: {parent}", file=sys.stderr)
                errors += 1
                break
        else:
            parent = None
        if parent is not None:
            continue
        expected = photo.get("sha256") or None
        if target.exists() or target.is_symlink():
            existing_hash = sha256_file(target) if target.is_file() and not target.is_symlink() else None
            if existing_hash and (expected is None or existing_hash == expected):
                if expected is None:
                    print(f"SKIP unknown pre-existing file; leaving untouched: {target}", file=sys.stderr)
                    photo["status"] = "excluded"
                    photo["includeOnWeb"] = False
                    photo["exclusionReason"] = "A file existed before this pending entry was installed; left untouched."
                    manifest_changed = True
                    errors += 1
                    continue
                if not photo.get("provisioned", True):
                    photo["provisioned"] = True
                    manifest_changed = True
                print(f"REUSE {target}")
            else:
                print(f"SKIP existing file does not match this manifest (left untouched): {target}", file=sys.stderr)
                if photo.get("provisioned", True):
                    photo["status"] = "excluded"
                    photo["includeOnWeb"] = False
                    photo["exclusionReason"] = "Existing demo file differs from the manifest checksum; preserved."
                    manifest_changed = True
                errors += 1
            continue

        if photo.get("provisioned", True):
            print(f"EXCLUDED missing previously provisioned file; it will not be restored: {target}", file=sys.stderr)
            photo["status"] = "excluded"
            photo["includeOnWeb"] = False
            photo["exclusionReason"] = "Previously provisioned demo file was missing; presumed intentionally removed."
            manifest_changed = True
            continue
        try:
            actual_hash = atomic_download(photo["imageUrl"], target, expected)
            if expected is None:
                photo["sha256"] = actual_hash
            photo["provisioned"] = True
            manifest_changed = True
            if photo.get("includeOnWeb", False):
                asset_path = REPO_ROOT.joinpath(*safe_relative_path(photo.get("assetPath"), "photo.assetPath").parts)
                if asset_path.exists() or asset_path.is_symlink():
                    if not asset_path.is_file() or asset_path.is_symlink() or sha256_file(asset_path) != actual_hash:
                        raise ValueError(f"web asset already exists with unknown content; left untouched: {asset_path}")
                else:
                    if not copy_sidecar(target, asset_path):
                        raise ValueError(f"could not safely create web asset: {asset_path}")
            print(f"DOWNLOADED {target}")
        except (OSError, urllib.error.URLError, ValueError) as error:
            print(f"ERROR: {target}: {error}", file=sys.stderr)
            errors += 1

    if manifest_changed:
        args.manifest.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"UPDATED manifest state: {args.manifest}")

    if args.manifest.resolve() == DEFAULT_MANIFEST.resolve():
        credits_generator = REPO_ROOT / "scripts" / "generate_demo_photo_credits.py"
        try:
            subprocess.run(
                [sys.executable, str(credits_generator)],
                cwd=REPO_ROOT,
                check=True,
            )
        except (OSError, subprocess.CalledProcessError) as error:
            print(f"ERROR: could not regenerate default photo credits: {error}", file=sys.stderr)
            return 1

    state = {"version": 1, "roots": {}}
    if PACK_STATE.exists():
        try:
            loaded_state = json.loads(PACK_STATE.read_text(encoding="utf-8"))
            if loaded_state.get("version") == 1 and isinstance(loaded_state.get("roots"), dict):
                state = loaded_state
        except (OSError, json.JSONDecodeError):
            print(f"WARNING: ignoring unreadable pack state: {PACK_STATE}", file=sys.stderr)
    root_key = os.path.normcase(str(root))
    old_hashes = state["roots"].get(root_key, {})
    active_hashes = dict(old_hashes)
    all_sidecars_ok = True
    for filename in (
        "demo-photos.json",
        "photo-credits.csv",
        "photo-credits.md",
        "photo-credits.html",
    ):
        source = args.manifest.parent / filename
        if not source.is_file():
            print(f"ERROR: required pack metadata is missing: {source}", file=sys.stderr)
            errors += 1
            all_sidecars_ok = False
        elif not update_pack_sidecar(
            source,
            root / filename,
            old_hashes.get(filename, LEGACY_SIDECAR_HASHES.get(filename)),
        ):
            errors += 1
            all_sidecars_ok = False
        else:
            active_hashes[filename] = sha256_file(source)

    if all_sidecars_ok:
        # Drop records for temporary test roots that have since disappeared.
        state["roots"] = {
            key: value for key, value in state["roots"].items() if Path(key).exists() or key == root_key
        }
        state["roots"][root_key] = active_hashes
        PACK_STATE.parent.mkdir(parents=True, exist_ok=True)
        PACK_STATE.write_text(json.dumps(state, indent=2) + "\n", encoding="utf-8")

    print(f"Prepared {len(entries)} manifest images under {root}; {errors} issue(s)")
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
