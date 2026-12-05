# ATomImageViewer

[Čeština](README.cs.md) · [Product website and Windows beta](https://www.atomsoft.cz/imageviewer/)

A small, fast, and versatile image viewer for Windows, built in Rust by ATomSoft. Browse a folder in the gallery, open a photo full screen, or play a slideshow across several folders.

![ATomImageViewer gallery with the folder tree open](web/assets/screenshots/en/folder-grid.webp)

## Features

- **Browse and organize.** Use the gallery or filmstrip, browse folders and subfolders, filter by filename, sort by path or EXIF capture date, and save favorite photos and folders.
- **Play slideshows.** Combine folders with adjustable weights and resume from saved positions. Choose manual or timed playback.
- **Inspect and edit.** View EXIF and file details, crop or rotate supported images, and rename, move, or delete files. When a move encounters an existing file, compare the two images side by side with synchronized zoom.
- **Make it yours.** Switch between light and dark themes, choose an accent color, adjust text size and UI scale, and customize keyboard shortcuts. The interface is available in English and Czech.
- **Keep private folders out of view.** The app can hide protected folders behind a PIN and offer Windows Hello when available. This controls access inside the viewer. It does not encrypt files or change filesystem permissions.

Supported formats include JPEG, PNG/APNG, GIF, WebP, BMP, TIFF, and ICO. Editing availability depends on the format.

## Get started

Download the [Windows x64 beta](https://www.atomsoft.cz/imageviewer/#download). On first run you can install the app for your account or for all users, or use it in portable mode. Open a file from Explorer or drag a photo or folder into the window.

| Default shortcut | Action |
| --- | --- |
| `G` | Toggle the gallery |
| `F4` or `Ctrl+B` | Toggle the folder sidebar in the gallery |
| `I` | Show photo information |
| `H` | Show or hide the controls |
| `F11` or `Alt+Enter` | Toggle full screen |
| `F1` | Open keyboard help |

This branch also builds and tests packages for Ubuntu 24.04 x64 and macOS 15 on Apple Silicon and Intel. The [port status and platform checks](docs/multiplatform.md) link to the verified builds and list the remaining checks on physical hardware.

## Build and test

On Windows x64, install Rust through rustup and install the Visual Studio Build Tools with the **Desktop development with C++** workload. The repository pins the Rust toolchain in [rust-toolchain.toml](rust-toolchain.toml) and the dependencies in [Cargo.lock](Cargo.lock). The shared test script also needs PowerShell and Python 3.

From the repository root:

```powershell
cargo build --locked --release --bin ATomImageViewer
cargo run --locked --release --bin ATomImageViewer -- "C:\Photos\example.jpg"
.\scripts\Test.ps1
```

The test script runs rustfmt, strict Clippy, Rust tests, and offline tests for the PowerShell and Python tools. To build the Windows distribution ZIP from a clean Git checkout, run `.\scripts\New-ReleasePackage.ps1 -Build`.

## License

The source code is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md) for the applicable terms and credits. The [demo photo credits](web/data/photo-credits.md) list each included photo's license and attribution.

Support is available at [support@atomsoft.cz](mailto:support@atomsoft.cz).
