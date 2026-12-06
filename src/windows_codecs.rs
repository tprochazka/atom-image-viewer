//! Windows fallback for formats outside the built-in decoder set.
use crate::{
    image_formats::{SystemFormat, normalized_extension},
    system_codecs::rgba_len,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, RgbaImage};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    os::windows::{ffi::OsStrExt, fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapCodecInfo,
            IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
            WICComponentEnumerateDefault, WICDecodeMetadataCacheOnDemand, WICDecoder, WICEncoder,
        },
        Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
        },
    },
    core::{Interface, PCWSTR},
};

const PLUGIN_INPUT_LIMIT: u64 = 128 * 1024 * 1024;

pub(crate) fn formats() -> Result<Vec<SystemFormat>> {
    let _apartment = crate::jpeg_native::Apartment::new()?;
    let mut decoders = Vec::new();
    let mut encoders = std::collections::HashMap::<_, Vec<String>>::new();
    let text = |buffer: &[u16]| {
        String::from_utf16_lossy(buffer.split(|unit| *unit == 0).next().unwrap_or_default())
    };
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        for kind in [WICDecoder, WICEncoder] {
            let entries = factory
                .CreateComponentEnumerator(kind.0 as u32, WICComponentEnumerateDefault.0 as u32)?;
            loop {
                let mut next = [None];
                let mut fetched = 0;
                entries.Next(&mut next, Some(&mut fetched)).ok()?;
                let Some(component) = next[0].take() else {
                    break;
                };
                let Ok(info) = component.cast::<IWICBitmapCodecInfo>() else {
                    continue;
                };
                let Ok(container) = info.GetContainerFormat() else {
                    continue;
                };
                let mut extensions = [0; 4096];
                let mut used = 0;
                if info.GetFileExtensions(&mut extensions, &mut used).is_err() {
                    continue;
                }
                let extensions: Vec<_> = text(&extensions)
                    .split(',')
                    .filter_map(normalized_extension)
                    .collect();
                if kind == WICEncoder {
                    encoders.entry(container).or_default().extend(extensions);
                } else {
                    let mut name = [0; 1024];
                    let _ = info.GetFriendlyName(&mut name, &mut used);
                    let name = text(&name);
                    let name = name.strip_suffix(" Decoder").unwrap_or(&name);
                    let name = name.strip_prefix("Microsoft ").unwrap_or(name);
                    decoders.push((container, name.to_owned(), extensions));
                }
            }
        }
    }
    Ok(decoders
        .into_iter()
        .map(|(container, name, extensions)| SystemFormat {
            name: if name.is_empty() {
                extensions.first().cloned().unwrap_or_default()
            } else {
                name
            },
            extensions,
            writable: encoders.get(&container).cloned().unwrap_or_default(),
        })
        .collect())
}

pub(crate) fn decode_wic(mut file: &File) -> Result<DynamicImage> {
    let _apartment = crate::jpeg_native::Apartment::new()?;
    file.seek(SeekFrom::Start(0))?;
    // The WIC objects drop before the caller's file handle. Decoding the
    // opened file also avoids passing a pathname to a separate Shell handler.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFileHandle(
            file.as_raw_handle() as usize,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        let len = rgba_len(width, height).context("invalid image dimensions")?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0; len];
        converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        Ok(DynamicImage::ImageRgba8(
            RgbaImage::from_raw(width, height, pixels).context("invalid WIC pixel buffer")?,
        ))
    }
}

struct CodecLibrary(HMODULE);
impl Drop for CodecLibrary {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

#[derive(Default)]
struct CodecPixels {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

unsafe extern "C" fn allocate_rgba(
    context: *mut std::ffi::c_void,
    width: u32,
    height: u32,
) -> *mut u8 {
    // The trusted plugin receives this context for this synchronous call only.
    let pixels = unsafe { &mut *context.cast::<CodecPixels>() };
    let Some(len) = rgba_len(width, height) else {
        return std::ptr::null_mut();
    };
    if pixels.width != 0 || pixels.bytes.try_reserve_exact(len).is_err() {
        return std::ptr::null_mut();
    }
    pixels.width = width;
    pixels.height = height;
    pixels.bytes.resize(len, 0);
    pixels.bytes.as_mut_ptr()
}

pub(crate) struct Plugin {
    pub name: &'static str,
    pub module: &'static str,
    pub extensions: &'static [&'static str],
}

const SVG_MODULE: &str = "aiv_codec_svg.dll";

pub(crate) const PLUGINS: &[Plugin] = &[
    Plugin {
        name: "JPEG 2000",
        module: "aiv_codec_jp2.dll",
        extensions: &["jp2", "j2k"],
    },
    Plugin {
        name: "SVG",
        module: SVG_MODULE,
        extensions: &["svg"],
    },
    Plugin {
        name: "HEIF / AVIF",
        module: "aiv_codec_heif.dll",
        extensions: &["heic", "heif", "hif", "avif"],
    },
    Plugin {
        name: "JPEG XL",
        module: "aiv_codec_jxl.dll",
        extensions: &["jxl"],
    },
    Plugin {
        name: "Targa",
        module: "aiv_codec_tga.dll",
        extensions: &["tga"],
    },
    Plugin {
        name: "Netpbm",
        module: "aiv_codec_pnm.dll",
        extensions: &["pbm", "pgm", "ppm", "pam", "pnm"],
    },
];

pub(crate) fn plugin_for_extension(extension: &str) -> Option<&'static Plugin> {
    PLUGINS.iter().find(|plugin| {
        plugin
            .extensions
            .iter()
            .any(|name| extension.eq_ignore_ascii_case(name))
    })
}

pub(crate) fn executable_directory() -> Result<PathBuf> {
    let executable = std::env::current_exe()?.canonicalize()?;
    Ok(executable
        .parent()
        .context("missing executable directory")?
        .to_owned())
}

pub(crate) fn plugin_path(directory: &Path, name: &str) -> Result<PathBuf> {
    let codecs = directory.join("codecs");
    let path = codecs.join(name);
    let directory_info = codecs.symlink_metadata()?;
    let module_info = path.symlink_metadata()?;
    ensure!(
        directory_info.is_dir()
            && module_info.is_file()
            && (directory_info.file_attributes() | module_info.file_attributes())
                & FILE_ATTRIBUTE_REPARSE_POINT.0
                == 0,
        "decoder is outside the trusted codecs directory"
    );
    Ok(path)
}

pub(crate) fn has_svg_renderer(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
        && executable_directory()
            .and_then(|directory| plugin_path(&directory, SVG_MODULE))
            .is_ok()
}

fn decode_plugin(
    mut file: &File,
    directory: &Path,
    name: &str,
    longest_side: Option<u32>,
) -> Result<DynamicImage> {
    let path = plugin_path(directory, name)?;
    let module: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let lib = CodecLibrary(unsafe {
        LoadLibraryExW(
            PCWSTR(module.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?
    });
    type Allocate = unsafe extern "C" fn(*mut std::ffi::c_void, u32, u32) -> *mut u8;
    type Decode = unsafe extern "C" fn(*const u8, usize, *mut std::ffi::c_void, Allocate) -> i32;
    type DecodeAtSize =
        unsafe extern "C" fn(*const u8, usize, *mut std::ffi::c_void, Allocate, u32) -> i32;
    file.seek(SeekFrom::Start(0))?;
    let mut input = Vec::new();
    file.take(PLUGIN_INPUT_LIMIT + 1).read_to_end(&mut input)?;
    ensure!(
        input.len() as u64 <= PLUGIN_INPUT_LIMIT,
        "decoder input is too large"
    );
    let mut pixels = CodecPixels::default();
    let context = std::ptr::from_mut(&mut pixels).cast();
    let status = unsafe {
        if let Some(symbol) = GetProcAddress(
            lib.0,
            windows::core::s!("atomviewer_decode_rgba_at_size_v1"),
        ) {
            let decode: DecodeAtSize = std::mem::transmute(symbol);
            decode(
                input.as_ptr(),
                input.len(),
                context,
                allocate_rgba,
                longest_side.unwrap_or(0),
            )
        } else {
            let symbol = GetProcAddress(lib.0, windows::core::s!("atomviewer_decode_rgba_v1"))
                .context("decoder does not implement ABI v1")?;
            let decode: Decode = std::mem::transmute(symbol);
            decode(input.as_ptr(), input.len(), context, allocate_rgba)
        }
    };
    ensure!(
        status == 0 && pixels.width != 0,
        "codec could not decode the image"
    );
    Ok(DynamicImage::ImageRgba8(
        RgbaImage::from_raw(pixels.width, pixels.height, pixels.bytes)
            .context("invalid codec pixel buffer")?,
    ))
}

pub(crate) fn decode(file: &File, path: &Path, longest_side: Option<u32>) -> Result<DynamicImage> {
    if has_svg_renderer(path) {
        return decode_plugin(file, &executable_directory()?, SVG_MODULE, longest_side);
    }
    decode_wic(file).or_else(|system_error| {
        let Some(plugin) = path
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(plugin_for_extension)
        else {
            return Err(system_error).context("no installed system decoder accepted the image");
        };
        let name = plugin.module;
        decode_plugin(file, &executable_directory()?, name, longest_side).with_context(|| {
            format!("system decoder failed ({system_error}); optional codec {name}")
        })
    })
}

#[cfg(test)]
mod tests;
