# smithay-clipboard 0.7.3

Source: [crates.io release](https://crates.io/crates/smithay-clipboard/0.7.3).
Published SHA-256: `71704c03f739f7745053bde45fa203a46c58d25bc5c4efba1d9a60e9dba81226`.
Revision: `26c2f53f15f6bdc4f41a442d0ae2c2d63bbc617c`.

The local changes use the clipboard's existing Wayland data device for
incoming file drops and publishing an image alongside original-file URIs.
The existing selection and primary selection text handling stay on the
clipboard thread. File drops accept copy actions and local URI lists only.
The MIT notice and the original winit Apache-2.0 license are packaged with DEB.
