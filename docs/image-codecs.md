# Image decoder selection

The viewer checks the format from file contents on a media worker. Photos using a built-in format retain the existing decoder, including animation, editing, privacy checks, and optimized JPEG previews. When the built-in decoder does not cover the format, the viewer tries the platform backend on the already-open image. Camera RAW files that share the TIFF signature take this same route. Thumbnail generation can use the fallback as well.

| Platform | Fallback | Availability |
| --- | --- | --- |
| Windows | Windows Imaging Component (WIC) | Depends on the codecs installed in Windows. |
| macOS | Image I/O | Depends on what the installed macOS exposes through Image I/O. |
| Linux | GdkPixbuf | Requires the distribution's GdkPixbuf library and a loader for the file. The library is loaded on demand. |

The [optional codec bundles](../codecs/README.md) provide native modules for
Targa, Netpbm, JPEG XL, JPEG XR, HEIC/HEIF, AVIF, SVG, and JPEG 2000 on Windows, Linux,
and both macOS architectures. They can also handle an image when an installed
system decoder fails. On Windows, the viewer reuses ready thumbnails from the Windows Shell cache, including JPEG XR when its optional decoder is installed. On a JPEG XR cache miss with the module installed, its native-resolution and reduced-resolution paths use the same HDR-to-SDR conversion.

Linux uses existing thumbnails from the [freedesktop.org thumbnail cache](https://specifications.freedesktop.org/thumbnail/latest-single/)
when the URI and modification time match and the PNG is large enough.
Missing, stale, invalid, or inaccessible entries fall back to the existing
thumbnail decoder. The viewer never writes to the shared cache and skips it
for locally cropped images.

On macOS, thumbnail workers can ask the public [Quick Look Thumbnailing API](https://developer.apple.com/documentation/quicklookthumbnailing/qlthumbnailgenerator)
for an undecorated preview of a local raster photo. Images with viewer crop edits and network files use the existing thumbnail decoding path.
The worker falls back to that path when Quick Look has no suitable preview or
fails to reply within 40 ms. A timeout briefly pauses new Quick Look requests.
Quick Look may generate the preview itself and does not report whether it used
its cache. The viewer does not access the private Quick Look cache.

Unlocked protected folders can use the same desktop thumbnail services as other
folders. The viewer checks access before loading and rejects results after a
lock. The application's PIN does not control thumbnails kept by the desktop.

The fallback is for viewing a still image. It does not enable edits or overwrite formats the viewer cannot encode. Open **Supported formats** in the toolbar menu to see the built-in decoder, installed system codecs and optional modules. The table opens sorted by name. Activate any column header to sort by it, and activate it again to reverse the order. System entries reflect capabilities declared by the OS. Successful decoding also depends on the specific file. The Write column reports codec capability. The EXIF column reports the application's EXIF reading support for the container, when the file contains an EXIF block.

After a desktop thumbnail miss, the viewer can decode large baseline JPEGs at 1/8 or 1/4 scale with libjpeg-turbo-rs. The regular decoder handles small, progressive or unsupported JPEGs and photos with crop sidecars. Other built-in raster formats are still decoded at full resolution before scaling. Thumbnail requests pass the target size to the platform backend. A codec may still do internal work at the source resolution. Linux streams the already-open file to GdkPixbuf without providing a filename or a base directory for external resources.

The viewer uses the detected decoder extensions for browsing and file pickers. Windows registers these extensions and installed optional modules as available handlers. The Linux and macOS default-app actions request the discovered MIME types and UTIs respectively. Package declarations provide baseline associations. macOS leaves the signed bundle unchanged and may ask for consent or refuse an association. The viewer reports the result from the OS.

WIC, Image I/O and GdkPixbuf can also encode selected formats. System decoders and encoders have separate capabilities. Switching the editing pipeline to another encoder would require checks of EXIF, color profiles, alpha, image quality and file size independently of speed.

Use the ignored `benchmark_windows_codecs` Rust test in release mode to compare full JPEG and PNG decoding to RGBA and PNG encoding to memory. It alternates decoder order and reports warm medians and encoded sizes. It does not measure application startup, GPU upload or onscreen display.
