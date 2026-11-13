# Offscreen UI checks

The test renders the actual `Viewer::side_panel` with `egui_wgpu` on DX12. It does not create a native window, activate an application, move the pointer or send keyboard input to Windows.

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

The checked-in HTML preview is a selected, compressed subset of the PNGs. It includes the complete parameter/bounds manifest. No private photographs are used.
