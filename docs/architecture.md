# Architecture

ATomImageViewer is a native Rust desktop photo viewer. The executable starts an eframe application, builds its interface with egui, and renders through wgpu. The shared viewer runs on Windows, macOS, and Linux. Platform modules provide the operating-system services that each version needs.

## Startup and state

[`main.rs`](../src/main.rs) first handles internal commands for the Windows installer and the Linux file picker. In a regular session it initializes optional diagnostics, runs the viewer, and shuts down clipboard and logging resources when the viewer exits. [`viewer.rs`](../src/viewer.rs) loads the profile, initializes privacy policy, starts workers, and owns the displayed photo, collection, selection, and user-interface state. Opening a photo gives its decode request priority over folder indexing.

## Main components

| Area | Responsibility |
| --- | --- |
| [Viewer](../src/viewer.rs), [viewer panels and chrome](../src/viewer/), [gallery](../src/gallery.rs) | Detail, filmstrip, grid, navigation, dialogs, photo actions, GPU texture updates, and transitions. Gallery and filmstrip draw the visible slice of a collection. |
| [Media](../src/media.rs), [animation decoding](../src/animation.rs), [photo information](../src/photo_info.rs) | Decode the current photo, apply orientation and crop metadata, supply animation frames, and read image and file metadata. The media worker prioritizes the latest requested photo and prefetches nearby ones separately. Windows uses a native JPEG preview path where available. Linux and macOS have a scaled JPEG preview path. |
| [Library](../src/library.rs), [folder tree](../src/folder_tree.rs), [thumbnails](../src/thumbnails.rs) | Scan and sort local or network folders, supply pages and previews, and request only thumbnails needed by the current view. Thumbnail workers distinguish local and network paths. Request generations prevent outdated work from replacing the current view. |
| [Favorites](../src/photo_favorites.rs), [favorites metadata](../src/favorites_metadata.rs), [catalog](catalog.md), [slideshow](../src/slideshow.rs) | Store favorites in SQLite, reuse cached metadata for sorting, and maintain per-folder slideshow indexes. The mixed slideshow scheduler combines the enabled sources by weight, maintains playback order, and saves each source's position. |
| [File operations](../src/files.rs), [crop edits](../src/crop_edits.rs), [rotation](../src/rotation.rs), [deletion](../src/deletion.rs), [move recovery](../src/move_recovery.rs) | Rename, move, crop, rotate, and delete photos. Sidecars follow photos through supported operations. Staged originals, journals, and source checks support Undo and recovery after interruption. |
| [Settings](../src/settings.rs), [settings writer](../src/settings_writer.rs), [privacy](privacy.md), [support log](../src/support_log.rs) | Persist preferences, merge changes from separate windows, enforce protected-folder access, and write opt-in diagnostics. Workers check the current privacy policy before accessing or publishing protected data. |
| [Localization](../src/localization.rs), [locales](../locales/), [theme](../src/theme.rs), [shared widgets](../src/widgets.rs) | Fluent translations, locale-aware display, themes, and common controls. The shared design contract is in [AGENTS.md](../AGENTS.md). |

Folder scans, photo and thumbnail decoding, and other disk work publish results back to the UI. The viewer applies results to the relevant request and registers textures for display. CPU decode, GPU upload, and the moment a photo becomes visible are separate stages. The app keeps decoded images and thumbnail textures in bounded memory caches. The Windows Shell can also supply thumbnails for public photos through its own system cache. Protected photos use the application's decoder even while unlocked.

## Platform integrations

| Platform | Native services |
| --- | --- |
| Windows | Explorer file associations, first-run installation and shortcuts, native file dialogs and window controls, the Windows clipboard and Recycle Bin, and Windows Hello when available. |
| macOS | Finder and Launch Services file opens, AppKit dialogs and clipboard, native Trash and media input, Touch ID when available, and Keychain for remembered unlock. |
| Linux | Wayland and X11 window/input integration, desktop MIME handlers, native file choosers, copy and drag-and-drop, GIO Trash, and an available Secret Service for remembered unlock. |

[Cargo.toml](../Cargo.toml) selects the platform dependencies and lists the local replacements for winit, egui-winit, arboard, and smithay-clipboard. Their upstream revisions and local changes are recorded with their sources in [third_party](../third_party/). Conditions for moving back to upstream are listed in [TODO.md](../TODO.md).

See [application files and recovery](configuration.md) for what the viewer writes to disk. The [automated pipeline](../scripts/Test.ps1), [native build and test matrix](../.github/workflows/multiplatform.yml), and [offscreen UI checks](visual-checks.md) cover different layers of the application.
