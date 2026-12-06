# Optional image codecs

The Windows x64 download is a separate ZIP. Extract its `codecs` directory next to `ATomImageViewer.exe`. The app uses the applicable module the next time it opens a matching file. No registry changes or restart are needed.

| Module | Additional formats |
| --- | --- |
| `aiv_codec_tga.dll` | Targa (`.tga`) |
| `aiv_codec_pnm.dll` | Netpbm (`.pbm`, `.pgm`, `.ppm`, `.pam`, `.pnm`) |
| `aiv_codec_jxl.dll` | JPEG XL (`.jxl`), first frame via jxl-oxide |
| `aiv_codec_heif.dll` | Primary image in HEIC/HEIF (`.heic`, `.heif`, `.hif`) and AVIF (`.avif`), via Heifer |
| `aiv_codec_svg.dll` | Static SVG (`.svg`), rendered with resvg |
| `aiv_codec_jp2.dll` | JPEG 2000 containers (`.jp2`) and raw codestreams (`.j2k`), via hayro-jpeg2000 |

The SVG renderer uses local system fonts for text and can render raster images embedded in the SVG. It ignores external resources. It rasterizes at the requested thumbnail resolution or at up to 4096 pixels on the longest side for full view.

Install codec DLLs only from trusted sources. A DLL executes in the viewer process with the user's permissions. The viewer only looks for the expected name inside the `codecs` directory beside its own executable. It never searches the photo folder or the current working directory. Decoder modules do not load at startup for built-in formats. They are tried on demand after the installed Windows codec fails to recognize or decode the image.

The modules expose a versioned C ABI with a synchronous decode function. Modules that can render at a requested resolution may also export the size-aware entry point. The viewer supplies bounded encoded input and an allocator for straight RGBA8 output. It owns the output buffer. Rust types and allocator ownership stay on their original side of the ABI. To add another module, use a distinct filename, register its extensions in the app, and build it separately.

Run [Build-CodecBundle.ps1](../scripts/Build-CodecBundle.ps1) from a Windows machine with the x64 MSVC Rust toolchain.
