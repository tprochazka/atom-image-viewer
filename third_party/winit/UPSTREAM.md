# winit 0.30.13

Source: [crates.io release](https://crates.io/crates/winit/0.30.13).
Published SHA-256: `a6755fa58a9f8350bd1e472d4c3fcc25f824ec358933bba33306d0b63df5978d`.
The upstream Apache-2.0 license is retained in `LICENSE`.

Local changes add incoming, copy-only `text/uri-list` drops to the Wayland
backend. The implementation uses winit's existing Wayland event queue so no
second reader competes for compositor messages. The file payload is read on a
bounded worker, then sent back as existing `DroppedFile` events. Existing
backends and the application clipboard still use their original interfaces.

Remove the patch once eframe uses a winit version that provides native Wayland
file drops. The replacement needs to pass the same picture and folder tests.
