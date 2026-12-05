# smithay-clipboard 0.7.3

Source: [crates.io release](https://crates.io/crates/smithay-clipboard/0.7.3).
Published SHA-256: `71704c03f739f7745053bde45fa203a46c58d25bc5c4efba1d9a60e9dba81226`.
Revision: [`26c2f53f15f6bdc4f41a442d0ae2c2d63bbc617c`](https://github.com/Smithay/smithay-clipboard/tree/26c2f53f15f6bdc4f41a442d0ae2c2d63bbc617c).

The upstream API handles regular and primary text selections. This fork uses
the existing Wayland data device and the active window's input serial to
publish PNG, URI list and GNOME file-copy data in one selection. It also
receives file drops from other programs. Those drops accept copy actions and
local URI lists. The clipboard worker keeps the selection alive and releases
cancelled or superseded data sources.

Native drops from winit 0.31 can replace the drop handler once eframe forwards
them. Removing the fork also requires preserving multi-format publication on
compositors such as Mutter, where the application uses the core Wayland
selection path instead of a separate data-control client.

The MIT license and the Apache-2.0 notice for the adapted winit URI parser are
included in the project's `THIRD_PARTY_NOTICES.md`.
