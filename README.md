# ATomImageViewer

[Čeština](README.cs.md) · [Product website](https://www.atomsoft.cz/imageviewer/) · [Downloads](https://github.com/tprochazka/atom-image-viewer/releases) · [GitHub builds](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain)

A small, fast, and versatile image viewer for Windows, macOS, and Linux, built in Rust by ATomSoft. Browse a folder in the gallery, open a photo full screen, or play a slideshow across several folders.

![ATomImageViewer gallery with the folder tree open](web/assets/screenshots/en/folder-grid.webp)

## Features

- **Browse and organize.** Use the gallery or filmstrip, browse folders and subfolders, filter by filename, sort by path or EXIF capture date, and save favorite photos and folders.
- **Play slideshows.** Combine folders with adjustable weights and resume from saved positions. Choose manual or timed playback.
- **Inspect and edit.** View EXIF and file details, crop or rotate supported images, and rename, move, or delete files. When a move encounters an existing file, compare the two images side by side with synchronized zoom.
- **Share photos on Windows and macOS.** Use **Share** in the photo toolbar to open the system sharing menu. For a non-destructively cropped photo, **Share original** sends the original file.
- **Make it yours.** Switch between light and dark themes, choose an accent color, adjust text size and UI scale, and customize keyboard shortcuts. The interface is available in English and Czech.
- **Choose how the viewer starts.** Under **Settings → Browsing**, choose windowed or full-screen mode and whether the controls stay visible. You can also restore the last layout and optionally remember the window size, position, and maximized state.
- **Keep private folders out of view.** The app can hide protected folders behind a PIN and offer Windows Hello or Touch ID when available. This controls access inside the viewer. It does not encrypt files or change filesystem permissions. See [private folders](docs/privacy.md) for platform differences.

Supported formats include JPEG, PNG/APNG, GIF, WebP, BMP, TIFF, and ICO. Open **Supported formats** in the toolbar menu to see the built-in, system, and optional codecs available on your machine. Editing availability depends on the format.

## Get started

| Platform | Requirements and builds |
| --- | --- |
| Windows x64 | Windows 10 or 11. The executable requires APIs introduced in Windows 10 version 1607. The oldest Windows 10 release that runs the entire app has yet to be verified. Run the downloaded EXE to start the setup wizard. |
| macOS | macOS 15 is tested on Apple Silicon and Intel. Older releases have yet to be validated. Extract the ZIP for your processor and move ATomImageViewer.app to Applications. The app bundle uses an ad hoc signature unless built with an Apple Developer ID and notarization. |
| Linux x64 | The Debian package targets Ubuntu 24.04 LTS and requires glibc 2.39 or newer. Install it with `sudo apt install ./ATomImageViewer-linux-amd64.deb`. |

Public packages are published on [GitHub Releases](https://github.com/tprochazka/atom-image-viewer/releases). You can also download test builds from a successful [GitHub Actions run](https://github.com/tprochazka/atom-image-viewer/actions/workflows/multiplatform.yml?query=branch%3Amain) with a signed-in GitHub account. On Windows, the first-run wizard offers per-user, all-users, and portable setup. On all platforms you can open a file from the app or drag a photo or folder into the window.

| Default shortcut | Action |
| --- | --- |
| `G` | Toggle the gallery |
| `F4` or `Ctrl+B` | Toggle the folder sidebar in the gallery |
| `I` | Show photo information |
| `H` | Show or hide the controls |
| `F11` or `Alt+Enter` | Toggle full screen |
| `F1` | Open keyboard help |

## Optional Windows renderer

On Windows, **Settings → Performance** offers **DirectX 11**. Automatic can choose DirectX 11 on a single hardware adapter with an older Windows driver and a maximum Direct3D feature level of 11.0. Restart the viewer after changing the renderer. Panel translucency is available in this mode without background blur.

## Optional codecs

Optional codecs add Targa, Netpbm, JPEG XL, JPEG XR, HEIC/HEIF, AVIF, static SVG, and JPEG 2000 support. When a photo needs one of these codecs, the viewer can download the pack and reopen the photo. For manual installation, download the matching codec ZIP from the same GitHub release as the viewer and extract its complete `codecs` folder to the location below.

| Platform | Codec archive | Final location of the `codecs` folder |
| --- | --- | --- |
| Windows x64 | `ATomImageViewer-codecs-win-x64.zip` | Next to `ATomImageViewer.exe`. For a standard per-user installation, use `%LOCALAPPDATA%\Programs\ATomSoft\ImageViewer\codecs`. |
| Linux x64 | `ATomImageViewer-codecs-linux-amd64.zip` | `$XDG_DATA_HOME/atom-image-viewer/codecs`, or `~/.local/share/atom-image-viewer/codecs` when `XDG_DATA_HOME` is unset. For a system-wide installation with the DEB package, use `/usr/lib/atom-image-viewer/codecs`. |
| macOS | `ATomImageViewer-codecs-macos-arm64.zip` (Apple Silicon) or `ATomImageViewer-codecs-macos-x64.zip` (Intel) | `~/Library/Application Support/ATomSoft/ImageViewer/codecs`, outside the `.app` bundle. Open the location in Finder with `Cmd+Shift+G`. |

The viewer discovers new codecs when browsing. Restart it after replacing a loaded codec. [Codec details and build instructions](codecs/README.md)

## Build and test

Install Rust through rustup. The repository pins the toolchain in [rust-toolchain.toml](rust-toolchain.toml) and the dependencies in [Cargo.lock](Cargo.lock).

- **Windows x64:** install Visual Studio Build Tools with **Desktop development with C++**. The project test script also needs PowerShell and Python 3.
- **macOS:** install the Xcode Command Line Tools.
- **Ubuntu 24.04 x64:** install a C toolchain, `pkg-config`, `libwayland-dev`, `libxkbcommon-dev`, and `libglib2.0-dev`. The [multiplatform workflow](.github/workflows/multiplatform.yml) lists the additional packages used for system integration tests.

From the repository root, build and test with:

```sh
cargo build --locked --release --bin ATomImageViewer
cargo test --locked --all-targets
```

On Windows, `./scripts/Test.ps1` also runs rustfmt, strict Clippy, and offline PowerShell and Python tests. To build the Windows distribution ZIP from a clean Git checkout, run `./scripts/New-ReleasePackage.ps1 -Build` in PowerShell.

The [test tools](tests/tools/) include two macOS integration probes used by CI and a generator for a synthetic privacy and slideshow fixture. Cargo exposes these runnable tools as example targets.

Push a version tag such as `0.1.46` for a full release or `0.1.46-beta.1` for a prerelease. The [release workflow](.github/workflows/release.yml) builds and verifies all platforms before publishing their packages together. About shows the full tag version, including any beta suffix. Untagged builds use the higher of the Cargo baseline and the next patch after the highest release tag reachable from the commit, with a `-dev` suffix.

## Technical documentation

- [Application architecture](docs/architecture.md)
- [Image formats and decoding](docs/image-codecs.md)
- [Configuration, application files, and recovery](docs/configuration.md)
- [Application updates and release signing](docs/updates.md)

## License

The source code is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md) for the applicable terms and credits. The [demo photo credits](web/data/photo-credits.md) list each included photo's license and attribution.

Support is available at [support@atomsoft.cz](mailto:support@atomsoft.cz).
