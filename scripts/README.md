# Development scripts

PowerShell scripts use `Verb-Noun.ps1`. Python modules and command-line scripts use `snake_case.py`. Run the following commands from the repository root unless noted.

## Build and verification

| Script | Purpose |
| --- | --- |
| `Test.ps1` | Runs rustfmt, strict Clippy, Rust tests, and offline tool tests. |
| `check_markdown_links.py` | Checks relative file links in first-party Markdown. Run by the test pipeline. |
| `build_codec_bundle.py` | Builds and smoke-tests the optional native codec ZIP for the selected desktop target. |
| `test_codec_install.py` | Runs the native download, install, and image reload smoke test in an isolated Linux or macOS profile. |
| `configure_macos_signing.sh` | Imports the Developer ID in a disposable macOS release runner and prepares the application's notarization profile. |
| `Build-CodecBundle.ps1` | Builds the optional Windows x64 codec ZIP for JPEG XL, HEIC/HEIF, AVIF, SVG, JPEG 2000, Targa, and Netpbm. |
| `New-ReleasePackage.ps1` | Creates the Windows ZIP and its matching source archive. Use `-Build` to build first. |
| `Build-ReleaseBinary.ps1` | Builds the release executable from a Git source archive and records its provenance. Called by the packaging and installation scripts. |
| `resolve_build_version.rs` | Command-line entry point for the shared Git-tag version resolver used by Cargo and platform packaging. |
| `Install-Shortcut.ps1` | Creates the Windows Start menu shortcut during installation. |
| `verify_static_crt.py` | Checks Windows executable imports for a dynamic Visual C++ runtime. |
| `Build-QA.ps1`, `qa_notices.py` | Build the Windows evaluation executable and generate its dependency notices. |

## Website and UI evidence

| Script | Purpose |
| --- | --- |
| `Update-ProductWeb.ps1`, `update_product_web.py` | Capture both languages, prepare web photos from the demo collection, and validate generated media. Python also supports photo-only preparation. |
| `Update-ProductVideos.ps1`, `update_product_videos.py` | Record and encode demo videos, posters, and metadata. |
| `prepare_demo_photos.py`, `generate_demo_photo_credits.py` | Maintain the licensed demo collection and generate its attribution tables. |
| `publish_product_site.py` | Stage a versioned snapshot of the web files and validate their assets before switching the entry page. |
| `render_ui_report.py`, `visual-requirements.txt` | Render local UI evidence reports and list Python dependencies for visual tools. |

## Benchmarks and migrations

| Script | Purpose |
| --- | --- |
| `Measure-Startup.ps1`, `Measure-ColdStartup.ps1`, `Measure-StartupPhases.ps1` | Measure startup, controlled cold-cache startup, and instrumented startup phases. |
| `Measure-Backends.ps1`, `Measure-NativeDevice.ps1` | Compare renderer configurations and probe native graphics device setup. |
| `Compare-Performance.ps1` | Compare paired performance reports and check their measurement conditions. |
| [`startup-bench/`](startup-bench/README.md) | Benchmark harness, summaries, artifact generators, and offline tool tests. |
| `Rename-PhotoCompanions.ps1` | Migrate older index and sidecar filenames. Supports `-WhatIf`. |

For local developer installation use [`Build-Release.ps1`](../Build-Release.ps1) at the repository root. It stages the executable in `dist/ATomImageViewer-local` and installs the Windows codec modules in the `codecs` subdirectory of the installation. Use `./Build-Release.ps1 -AllowDirty -StopRunning` to install a development build from the current working tree, including untracked files that Git does not ignore. This uses a temporary index and does not change the staging area or require a commit or separate worktree. Only the local package accepts this build. `-SkipBuild` reuses the viewer executable and still refreshes the modules. The distribution package produced by [`New-ReleasePackage.ps1`](New-ReleasePackage.ps1) includes its matching source archive. See the [website instructions](../web/README.md) for capture and publication prerequisites.
