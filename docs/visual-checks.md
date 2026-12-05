# Offscreen UI checks

These optional checks run on Windows with a DirectX 12 (DX12) adapter. The test renders the actual `Viewer::side_panel` with `egui_wgpu` without creating a native window or sending any desktop input.

Run from the repository root in PowerShell:

```powershell
$env:ATOMIMAGEVIEWER_CONFIG_DIR = Join-Path $PWD '.local/offscreen-config'
$env:ATOMIMAGEVIEWER_VISUAL_DIR = Join-Path $PWD '.local/settings-visual'
cargo test --locked render_settings_and_slideshow_offscreen -- --ignored --nocapture
python -m pip install -r scripts/visual-requirements.txt
python scripts/render_ui_report.py
```

The test creates PNG files and `manifest.json` in `.local/settings-visual`. The report is `.local/settings-visual/report/index.html`. Click a preview to enlarge it; arrow keys move between images. To change the report destination, pass `--input` and `--output` to the Python script.

The current matrix contains 126 cases: six Settings categories and Slideshow, Light/Dark themes, font sizes 14/18/24, windows 1280×820 and 760×520, plus DPI 1.5/2 and UI zoom 1.25 variants. The test saves all images and the manifest before asserting that every panel fits its viewport. Normal tests separately check numeric control alignment and footer overlap.

Each run uses temporary settings and synthetic paths/backgrounds. Glass is disabled in this form-rendering harness. It proves neither native dialog behavior nor Windows focus, title bars, fullscreen, startup time or animation smoothness. Those require separate native or performance checks. Offscreen renders must be reported separately from native observations.

The locally generated HTML report displays a selected, compressed subset of the PNGs and includes the complete parameter and bounds manifest. It uses synthetic data.

To exercise Settings placement between a synthetic path box and filmstrip:

```powershell
$env:ATOMIMAGEVIEWER_VISUAL_ANCHORS = '1'
$env:ATOMIMAGEVIEWER_VISUAL_DIR = Join-Path $PWD '.local/settings-placement'
cargo test --locked render_settings_and_slideshow_offscreen -- --ignored --nocapture
Remove-Item Env:ATOMIMAGEVIEWER_VISUAL_ANCHORS
```

This variant also checks raster pixels in the two 12-point gaps when the preferred band fits. Small viewports instead check the minimum useful height and expansion. Native fullscreen and window-system behavior are outside this fixture.

The logical screen size accounts for both DPI and UI zoom: physical target size divided by `(DPI × zoom)`. Earlier 1.25× fixture runs used an oversized logical rectangle; those old runs did not establish the correct visible viewport for that variant.

The header/drawer regression has a separate explicit test:

```powershell
$env:ATOMIMAGEVIEWER_VISUAL_DIR = Join-Path $PWD '.local/header-visual'
cargo test --locked render_header_and_folder_tree_offscreen -- --ignored --nocapture
```

It renders photo → gallery → photo transitions and an open folder drawer using synthetic data, including a populated photo glass cache. A normal unit test separately verifies the photo texture is absent from gallery-header meshes and returns in photo view.
