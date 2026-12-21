# Configuration and application files

The viewer writes its profile to a per-user configuration directory. Some features also write files beside photos or in the root of a slideshow source. These files have different lifetimes. In particular, files used for Undo or recovery may contain original photo bytes.

## Profile location

An explicit `ATOMIMAGEVIEWER_CONFIG_DIR` takes precedence. The legacy `LUMENVIEW_CONFIG_DIR` is also accepted. A portable copy uses an existing `config` directory beside the executable. A managed Windows installation uses the per-user profile even if that directory exists beside the executable. For ordinary installations the [settings code](../src/settings.rs) selects these directories through the operating system.

| Platform | Default profile directory |
| --- | --- |
| Windows | `%APPDATA%\ATomSoft\ImageViewer\config` |
| macOS | `~/Library/Application Support/ATomSoft.ImageViewer` |
| Linux | `$XDG_CONFIG_HOME/imageviewer`, falling back to `~/.config/imageviewer` |

When platform directory discovery fails, the current profile fallback is `atomimageviewer` under the system temporary directory. Older LumenView profiles are recognized and their settings and slideshow cursors can be migrated without deleting the original files.

## Files inside the profile

| File or directory | Purpose and lifetime |
| --- | --- |
| `settings.json` | Preferences such as UI, language, shortcuts, protected folders, favorite folders, and slideshow sources. Normal writes stage and replace the file. The asynchronous writer coalesces updates, and concurrent windows merge changes under a lock. |
| `settings.json.lock` | A file used for an OS-level lock during settings writes. Its presence alone does not indicate an active writer. |
| `settings.json.backups/` | Recent and daily settings snapshots plus archived corrupt settings. The viewer keeps up to 8 recent and 30 daily snapshots and falls back to the newest valid one when the main file is unreadable. |
| `favorites.sqlite` | Persistent favorite-photo records. The app imports favorites from older JSON profiles and marks the migration in SQLite so an old settings backup cannot reimport them. |
| `favorites-metadata.json` | Rebuildable metadata cache for favorite photos. It allows known metadata to be used while slower or offline paths are checked in the background. |
| `cursor-<root-hash>.json` | Per-source slideshow position. For mixed presentations that use Random, the most recent cursor also records the weighted round so reopening preserves the next source. The filename is keyed to the source root, so a catalog moved to a different root does not automatically pick up this profile's old cursor. |
| `view-statistics.json`, `view-statistics.lock` | Cumulative photo-view count and the file used to synchronize updates. `view-statistics.json.backup` and `view-statistics-corrupt-*.bin` support recovery. |
| `session` | Optional remembered unlock. On Windows this contains DPAPI-protected data. On macOS and Linux the file contains a marker for a secret in the Keychain or Secret Service. Treat the marker and credential as profile-specific. See [private folders](privacy.md). |
| `deletions/<id>.json`, `deletions/<id>.lock` | Per-session delete journal and ownership lock. An empty lock file can be normal. The journal tracks staged photo paths and lets another launch recover an interrupted operation once the owning session is gone. |
| `moves/move-*.json` | Recovery journal for a move that replaces an existing photo. It tracks the operation and its staged backups so the viewer can recover without silently overwriting a file changed by another process. |
| `logs/diagnostics-YYYY-MM-DD.log` | Opt-in support log, rotated by UTC date with the last three days retained when logging runs. With a separate opt-in, it can record eligible photo basenames. Diagnostic logging can append a sanitized Rust panic entry to this log. The viewer implements no separate native crash-dump writer. |

## Files in photo folders

| File or directory | Purpose and lifetime |
| --- | --- |
| `photo.ext.atomviewer.json` | Non-destructive crop metadata tied to the source photo and its identity. The older suffix `.atomimage.json` is also recognized. Keep the sidecar with the photo to preserve the saved crop. |
| `.atomviewer-slideshow.sqlite` | Per-root slideshow catalog. A rescan can rebuild the index, but deleting it also discards its stored order and index state. The profile keeps a separate playback cursor. See [slideshow catalog](catalog.md). |
| `.atomviewer-slideshow.sqlite.tmp` | Staging database for an index rebuild. A successful scan replaces the catalog after commit. SQLite may create a transaction journal beside a database or staging file as it writes. Preserve journals with their database during recovery. |
| `.atomviewer-delete-<id>.pending` | A staged photo or backup beside the original location. The delete worker uses it for Undo, failure recovery, or finalization before using the OS Trash or permanently deleting the file. |
| `.atomviewer-move-source-*`, `.atomviewer-move-backup-*` | Staging directories beside the source and destination of a replacement move. They can hold original images and sidecars. Keep them with the move recovery journal until recovery is complete. |
| Temporary staging files with generated names | Settings, sidecars, image edits, copies, and recovery operations may write a temporary file in the same directory as the destination before publishing it. These files are normally cleaned up after success or handled through the relevant recovery path. |

Exporting a crop creates the photo file selected by the user. Destructive edits update the selected original. The sidecar, staged files, and recovery journals serve distinct purposes and are handled by [crop edits](../src/crop_edits.rs), [file operations](../src/files.rs), [deletion](../src/deletion.rs), and [move recovery](../src/move_recovery.rs).

## Installation, OS storage, and optional developer outputs

- The Windows installer places the executable under `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer` or `%ProgramFiles%\ATomSoft\ImageViewer`. It can create `ATomSoft\Atom Image Viewer.lnk` in the Start menu's Programs directory and `ATomImageViewer.lnk` on the desktop. It may keep an `.atomviewer-install.lock` file in the installation directory. The local release script additionally writes package files and `deployment.json` there. [Installer](../src/installation.rs) · [Local release script](../Build-Release.ps1)
- File associations, the system clipboard, the OS Trash or Recycle Bin, Keychain or Secret Service entries, and any Windows Shell thumbnail cache are managed by the platform. The application's own decoded-photo and thumbnail cache lives in memory.
- Developer input and startup diagnostics can create caller-selected files using `ATOMIMAGEVIEWER_INPUT_TRACE` and `ATOMIMAGEVIEWER_STARTUP_TRACE`. A motion benchmark build also accepts `ATOM_MOTION_BENCH`. See [benchmark tooling](../scripts/startup-bench/README.md).
- Cargo's `target/`, packaged output in `dist/`, local reports in `.benchmarks/`, and Python's `__pycache__/` are development outputs. They are separate from the viewer profile.

For a profile backup, close all viewer windows first. Preserve photo sidecars separately if you want to retain saved crops. Keep pending journals, their staged photo files, and their backup directories together until recovery finishes. Only use the [companion migration procedure](catalog.md#migrating-legacy-companions) for recognized legacy names.
