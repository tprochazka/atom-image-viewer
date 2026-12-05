# arboard 3.7.0

This directory contains the crates.io release of arboard 3.7.0 from
[upstream commit 5f5c863](https://github.com/1Password/arboard/tree/5f5c8637911ba219edee619105a19b4f74e66a9f).
Registry checksum of the upstream archive
`aeb9553e62312c8756a5979254fc6d7da8bbeb5986a1e17037fab932f7037917`.

The patch adds `SetExtLinux::png_with_file_uri` so one clipboard selection can
offer the encoded PNG, the source's `text/uri-list` entry, and the GNOME
`x-special/gnome-copied-files` format on X11 and Wayland. The receiving
application chooses whether to paste the pixels or the source file. The
published `image` and `file_list` methods each complete a separate write.
On Wayland, the viewer prefers the active-window publisher from the
smithay-clipboard fork and uses arboard when that publisher is unavailable.
The Windows dependency is pinned to the same windows-sys version as the
original application lockfile. The upstream MIT and Apache 2.0 licenses are included.

When updating this dependency, compare upstream multi-format Linux support,
recheck advisories for the upstream crate and run the cross-process clipboard
test. Remove the local override when a supported API can preserve the same
selection formats, large-image transfers and clipboard lifetime.
