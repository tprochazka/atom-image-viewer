# winit 0.30.13

Source: [crates.io release](https://crates.io/crates/winit/0.30.13).
Revision: [`e9809ef54b18499bb4f2cac945719ecc2a61061b`](https://github.com/rust-windowing/winit/tree/e9809ef54b18499bb4f2cac945719ecc2a61061b).
Published SHA-256: `a6755fa58a9f8350bd1e472d4c3fcc25f824ec358933bba33306d0b63df5978d`.
The upstream Apache-2.0 license is retained in `LICENSE`.

The macOS AppKit backend adds a `momentum` flag to each `WindowEvent::MouseWheel`.
The viewer uses it to keep a horizontal trackpad gesture from advancing another
photo as it coasts. Upstream 0.30 folds AppKit's direct and inertial phases into
the same touch phase.

[Upstream 0.31 exposes a scroll source for each event](https://github.com/rust-windowing/winit/pull/4732).
The published beta passed the standalone AppKit burst probe on both Apple
architectures. Switch to it when eframe supports 0.31 and repeat the integrated
input probe. [Test run](https://github.com/tprochazka/atom-image-viewer/actions/runs/47468783310)

The Wayland file-drop URI parser now lives in the smithay-clipboard fork. This
Apache-2.0 notice also covers the parser adapted from the previous winit patch.
