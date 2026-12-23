# Optional image codecs

Extract the archive for your operating system and CPU. Copy its complete
`codecs` directory to the location below. Optional codecs require a viewer
build that supports external codecs on that platform. The viewer discovers
new files when browsing. Restart it after replacing a loaded module.

| Platform | Where to put the `codecs` directory |
| --- | --- |
| Windows x64 | Next to `ATomImageViewer.exe` |
| Linux x64 | `$XDG_DATA_HOME/atom-image-viewer`, usually `~/.local/share/atom-image-viewer`. An administrator can also install it under `/usr/lib/atom-image-viewer` for the packaged viewer. |
| macOS, Apple Silicon or Intel | `~/Library/Application Support/ATomSoft/ImageViewer`. Install the viewer by extracting the application ZIP and dragging `ATomImageViewer.app` to Applications. Use Finder → Go → Go to Folder to open or create the codec location. |

The macOS codecs are separate from the signed app bundle. GitHub's test build
uses ad-hoc signing. A hardened-runtime app with library validation enabled
requires codecs signed by the same Apple Developer Team. Pass the same
`--developer-id` to the macOS codec packer and the app packer, or configure
the tagged workflow as described in [Application updates](../docs/updates.md).

| Module name stem | Additional formats |
| --- | --- |
| `aiv_codec_tga` | Targa (`.tga`) |
| `aiv_codec_pnm` | Netpbm (`.pbm`, `.pgm`, `.ppm`, `.pam`, `.pnm`) |
| `aiv_codec_jxr` | JPEG XR and HD Photo (`.jxr`, `.wdp`, `.hdp`), via jxrlib |
| `aiv_codec_jxl` | JPEG XL (`.jxl`), first frame via jxl-oxide |
| `aiv_codec_heif` | Primary image in HEIC/HEIF (`.heic`, `.heif`, `.hif`) and AVIF (`.avif`), via Heifer |
| `aiv_codec_svg` | Static SVG (`.svg`), rendered with resvg |
| `aiv_codec_jp2` | JPEG 2000 containers (`.jp2`) and raw codestreams (`.j2k`), via hayro-jpeg2000 |

The modules use `.dll` on Windows, `.so` on Linux, and `.dylib` on macOS.

The SVG renderer uses local system fonts for text and can render raster images embedded in the SVG. It ignores external resources. It rasterizes at the requested thumbnail resolution or at up to 4096 pixels on the longest side for full view.

Install modules only from trusted sources. They execute with the viewer's
permissions. The loader uses the expected filenames from the installation
directories. It never searches the photo folder or the current working
directory. It loads modules on demand and keeps them loaded until exit.
The viewer prefers the optional SVG renderer where available. Other formats
try the operating system first.

The modules expose a versioned C ABI with a synchronous decode function. Modules that can render at a requested resolution may also export the size-aware entry point. The viewer supplies bounded encoded input and an allocator for straight RGBA8 output. It owns the output buffer. Rust types and allocator ownership stay on their original side of the ABI. To add another module, use a distinct filename, register its extensions in the app, and build it separately.

The JPEG 2000 module requests a coarser resolution level for thumbnails when available. It serializes its decode work and rejects images above its working-memory estimate. Hayro still manages its own allocations within the viewer process.

On Windows, run [Build-CodecBundle.ps1](../scripts/Build-CodecBundle.ps1).
On Linux and macOS, run [build_codec_bundle.py](../scripts/build_codec_bundle.py)
with `--target` set to the native Rust target. The workflow builds each
archive on the matching operating system and architecture. The build loads
all six libraries and checks the ABI before packaging.

JPEG XR uses reduced-resolution decoding when possible. Floating-point scRGB
uses the same fixed SDR exposure and highlight roll-off for both views.
Supported layouts include common 8-bit RGB/gray and floating-point RGB/RGBA.
Unsupported files fall back to the installed system decoder when available.
