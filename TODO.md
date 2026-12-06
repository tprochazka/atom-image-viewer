# TODO

## Image rendering

- [ ] **Rasterize SVG detail to the display size.** Size the initial raster using the displayed bounds in physical pixels. When zoom or a resize outgrows that raster, use the existing background image worker to render a sharper version with a short debounce. Swap it in without changing the zoom or pan, discard results for photos that are no longer active, and keep the raster memory bounded.

## Replace vendored desktop dependencies

- [ ] **winit.** Switch to upstream 0.31 once eframe supports that series. Use the per-event scroll source from winit for macOS photo navigation. Run the existing AppKit input probe on Apple Silicon and Intel, then run Windows and Linux integration checks. [Fork notes](third_party/winit/UPSTREAM.md) · [egui migration](https://github.com/emilk/egui/pull/7731)
- [ ] **egui-winit.** Replace the fork when the upstream event path can distinguish physical keypad multiply from text input, preserve Linux Play/Pause behavior, and deliver Wayland file drops and clipboard access with the required formats. Recheck the input patches independently during the winit upgrade. [Fork notes](third_party/egui-winit/UPSTREAM.md)
- [ ] **smithay-clipboard.** After native Wayland drops reach egui through winit, test the winit 0.31 multi-format clipboard API as a replacement for the active-window publisher. Verify PNG and file paste on Mutter and run the existing Wayland clipboard and drag-and-drop checks before removing the fork. [Fork notes](third_party/smithay-clipboard/ATomSoft-UPSTREAM.md) · [winit clipboard API release](https://github.com/rust-windowing/winit/releases/tag/v0.31.0-beta.4)
- [ ] **arboard.** Switch to the crates.io release when the Linux copy command can publish PNG, the source URI list and the GNOME file-copy format in one selection through a supported API or application-owned backend. Verify external paste on X11 and Wayland, including large images and clipboard lifetime. [Fork notes](third_party/arboard/UPSTREAM.md) · [Upstream format API issue](https://github.com/1Password/arboard/issues/11)
