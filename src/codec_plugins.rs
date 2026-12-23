//! Optional native image codecs. The ABI and trusted directory checks are shared.
use crate::system_codecs::rgba_len;
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, RgbaImage};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        },
    },
    core::PCWSTR,
};

const PLUGIN_INPUT_LIMIT: u64 = 128 * 1024 * 1024;

#[cfg(windows)]
struct CodecLibrary(HMODULE);
#[cfg(windows)]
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

const SVG_MODULE: &str = "svg";
const JXR_MODULE: &str = "jxr";
const JXR_EXTENSIONS: &[&str] = &["jxr", "wdp", "hdp"];

pub(crate) const PLUGINS: &[Plugin] = &[
    Plugin {
        name: "JPEG 2000",
        module: "jp2",
        extensions: &["jp2", "j2k"],
    },
    Plugin {
        name: "SVG",
        module: SVG_MODULE,
        extensions: &["svg"],
    },
    Plugin {
        name: "HEIF / AVIF",
        module: "heif",
        extensions: &["heic", "heif", "hif", "avif"],
    },
    Plugin {
        name: "JPEG XR",
        module: JXR_MODULE,
        extensions: JXR_EXTENSIONS,
    },
    Plugin {
        name: "JPEG XL",
        module: "jxl",
        extensions: &["jxl"],
    },
    Plugin {
        name: "Targa",
        module: "tga",
        extensions: &["tga"],
    },
    Plugin {
        name: "Netpbm",
        module: "pnm",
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

pub(crate) fn missing_for(path: &Path) -> Option<&'static Plugin> {
    let extension = path.extension()?.to_str()?;
    let plugin = plugin_for_extension(extension)?;
    (!installed_plugins().any(|installed| installed.module == plugin.module)).then_some(plugin)
}

pub(crate) fn executable_directory() -> Result<&'static Path> {
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    if let Some(directory) = DIRECTORY.get() {
        return Ok(directory);
    }
    let executable = std::env::current_exe()?.canonicalize()?;
    let directory = executable
        .parent()
        .context("missing executable directory")?
        .to_owned();
    Ok(DIRECTORY.get_or_init(|| directory))
}

pub(crate) fn codec_directories() -> Vec<PathBuf> {
    let mut directories = Vec::new();
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(base) = directories::BaseDirs::new() {
        #[cfg(target_os = "linux")]
        directories.push(base.data_local_dir().join("atom-image-viewer"));
        #[cfg(target_os = "macos")]
        directories.push(base.data_local_dir().join("ATomSoft").join("ImageViewer"));
    }
    if let Ok(directory) = executable_directory() {
        #[cfg(target_os = "linux")]
        if directory == Path::new("/usr/bin") {
            directories.push(PathBuf::from("/usr/lib/atom-image-viewer"));
            return directories;
        }
        // The packaged macOS application has a sealed bundle. Use its external
        // per-user directory; an unpackaged executable can still be portable.
        #[cfg(target_os = "macos")]
        if directory.ends_with("Contents/MacOS") {
            return directories;
        }
        directories.push(directory.to_owned());
    }
    directories
}

pub(crate) fn plugin_path(directory: &Path, name: &str) -> Result<PathBuf> {
    ensure!(directory.is_absolute(), "decoder directory is not absolute");
    let codecs = directory.join("codecs");
    let path = codecs.join(format!("aiv_codec_{name}{}", std::env::consts::DLL_SUFFIX));
    let directory_info = codecs.symlink_metadata()?;
    let module_info = path.symlink_metadata()?;
    ensure!(
        directory_info.is_dir()
            && module_info.is_file()
            && !directory_info.file_type().is_symlink()
            && !module_info.file_type().is_symlink(),
        "decoder is outside the trusted codecs directory"
    );
    #[cfg(windows)]
    ensure!(
        (directory_info.file_attributes() | module_info.file_attributes())
            & FILE_ATTRIBUTE_REPARSE_POINT.0
            == 0,
        "decoder is outside the trusted codecs directory"
    );
    Ok(path)
}

pub(crate) fn is_jpeg_xr(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            JXR_EXTENSIONS
                .iter()
                .any(|name| extension.eq_ignore_ascii_case(name))
        })
}

pub(crate) fn prefers_plugin(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
        return false;
    };
    let module = if extension.eq_ignore_ascii_case("svg") {
        SVG_MODULE
    } else if is_jpeg_xr(path) {
        JXR_MODULE
    } else {
        return false;
    };
    installed_plugins().any(|installed| installed.module == module)
}

static INVENTORY: Mutex<Option<(std::time::Instant, u64)>> = Mutex::new(None);

pub(crate) fn invalidate_inventory() {
    *INVENTORY.lock().unwrap() = None;
}

pub(crate) fn installed_plugins() -> impl Iterator<Item = &'static Plugin> {
    use std::time::{Duration, Instant};
    let mut inventory = INVENTORY.lock().unwrap();
    // Scans can check thousands of extensions. Refresh the directory once per
    // burst; the loader still validates a module before its first load.
    if inventory.is_none_or(|(checked, _)| checked.elapsed() >= Duration::from_secs(1)) {
        let mut mask = 0;
        let directories = codec_directories();
        for (index, plugin) in PLUGINS.iter().enumerate() {
            if directories
                .iter()
                .any(|directory| plugin_path(directory, plugin.module).is_ok())
            {
                mask |= 1_u64 << index;
            }
        }
        *inventory = Some((Instant::now(), mask));
    }
    let installed = inventory.map_or(0, |(_, mask)| mask);
    PLUGINS
        .iter()
        .enumerate()
        .filter_map(move |(index, plugin)| (installed & (1_u64 << index) != 0).then_some(plugin))
}

type Allocate = unsafe extern "C" fn(*mut std::ffi::c_void, u32, u32) -> *mut u8;
type Decode = unsafe extern "C" fn(*const u8, usize, *mut std::ffi::c_void, Allocate) -> i32;
type DecodeAtSize =
    unsafe extern "C" fn(*const u8, usize, *mut std::ffi::c_void, Allocate, u32) -> i32;

#[derive(Clone, Copy)]
enum CodecEntry {
    Full(Decode),
    Sized(DecodeAtSize),
}
#[cfg(windows)]
type WindowsSymbol = unsafe extern "system" fn() -> isize;

fn codec_entry(name: &'static str) -> Result<CodecEntry> {
    static LOADED: Mutex<Vec<(&str, CodecEntry)>> = Mutex::new(Vec::new());
    let mut loaded = LOADED.lock().unwrap();
    if let Some((_, entry)) = loaded.iter().find(|(module, _)| *module == name) {
        return Ok(*entry);
    }
    let directories = codec_directories();
    let mut candidates = directories
        .iter()
        .filter(|directory| plugin_path(directory, name).is_ok());
    let first = candidates
        .next()
        .with_context(|| format!("optional codec {name} is not installed"))?;
    let (lib, entry) = load_codec(first, name).or_else(|error| {
        candidates
            .find_map(|directory| load_codec(directory, name).ok())
            .ok_or(error)
    })?;
    // Keep successful loads resident so function pointers and codec caches
    // live until process exit.
    std::mem::forget(lib);
    loaded.push((name, entry));
    Ok(entry)
}

#[cfg(windows)]
fn load_codec(directory: &Path, name: &str) -> Result<(CodecLibrary, CodecEntry)> {
    let path = plugin_path(directory, name)?;
    let module: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let lib = CodecLibrary(unsafe {
        LoadLibraryExW(
            PCWSTR(module.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?
    });
    let entry = unsafe {
        if let Some(symbol) = GetProcAddress(
            lib.0,
            windows::core::s!("atomviewer_decode_rgba_at_size_v1"),
        ) {
            CodecEntry::Sized(std::mem::transmute::<WindowsSymbol, DecodeAtSize>(symbol))
        } else {
            let symbol = GetProcAddress(lib.0, windows::core::s!("atomviewer_decode_rgba_v1"))
                .context("decoder does not implement ABI v1")?;
            CodecEntry::Full(std::mem::transmute::<WindowsSymbol, Decode>(symbol))
        }
    };
    Ok((lib, entry))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn load_codec(directory: &Path, name: &str) -> Result<(libloading::Library, CodecEntry)> {
    let path = plugin_path(directory, name)?;
    // Resolve only known names reached through verified installation paths.
    let library = unsafe { libloading::Library::new(&path) }?;
    let entry = unsafe {
        match library.get::<DecodeAtSize>(b"atomviewer_decode_rgba_at_size_v1") {
            Ok(decode) => CodecEntry::Sized(*decode),
            Err(_) => CodecEntry::Full(*library.get::<Decode>(b"atomviewer_decode_rgba_v1")?),
        }
    };
    Ok((library, entry))
}

pub(crate) fn decode(
    file: &File,
    plugin: &Plugin,
    longest_side: Option<u32>,
) -> Result<DynamicImage> {
    decode_plugin(file, codec_entry(plugin.module)?, longest_side)
}

fn decode_plugin(
    mut file: &File,
    entry: CodecEntry,
    longest_side: Option<u32>,
) -> Result<DynamicImage> {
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
        match entry {
            CodecEntry::Sized(decode) => decode(
                input.as_ptr(),
                input.len(),
                context,
                allocate_rgba,
                longest_side.unwrap_or(0),
            ),
            CodecEntry::Full(decode) => decode(input.as_ptr(), input.len(), context, allocate_rgba),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the separately built native codec bundle"]
    fn optional_codec_bundle_decodes_tga_and_pnm() {
        use image::ImageFormat;
        let bundle =
            PathBuf::from(std::env::var_os("ATOM_CODEC_BUNDLE").expect("bundle parent directory"));
        let dir = tempfile::tempdir().unwrap();
        let source = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            11,
            9,
            image::Rgb([49, 105, 163]),
        ));
        // P6 is usable without enabling the host's built-in PNM codec.
        let mut ppm = b"P6\n11 9\n255\n".to_vec();
        ppm.extend([49, 105, 163].repeat(99));
        let mut tga = vec![0_u8; 18];
        tga[2] = 2;
        tga[12] = 11;
        tga[14] = 9;
        tga[16] = 24;
        tga.extend([163, 105, 49].repeat(99));
        assert!(!ImageFormat::Pnm.reading_enabled() && !ImageFormat::Tga.reading_enabled());
        for (ext, bytes) in [("tga", tga), ("ppm", ppm)] {
            let path = dir.path().join(format!("photo.{ext}"));
            std::fs::write(&path, bytes).unwrap();
            let (_library, entry) =
                load_codec(&bundle, plugin_for_extension(ext).unwrap().module).unwrap();
            assert_eq!(
                decode_plugin(&File::open(&path).unwrap(), entry, None)
                    .unwrap()
                    .into_rgba8(),
                source.to_rgba8(),
            );
        }
    }

    #[test]
    #[ignore = "requires the separately built native codec bundle"]
    fn optional_codec_bundle_renders_svg_and_jpeg2000() {
        let bundle =
            PathBuf::from(std::env::var_os("ATOM_CODEC_BUNDLE").expect("bundle parent directory"));
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("sample.svg");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="red"/></svg>"#).unwrap();
        let (_library, entry) = load_codec(&bundle, "svg").unwrap();
        let thumb = decode_plugin(&File::open(svg).unwrap(), entry, Some(40)).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (40, 20));
        assert_eq!(thumb.to_rgba8().get_pixel(5, 5).0, [255, 0, 0, 255]);
        let jp2 = dir.path().join("sample.jp2");
        std::fs::write(
            &jp2,
            include_bytes!("../codecs/tests/fixtures/synthetic.jp2"),
        )
        .unwrap();
        let (_library, entry) = load_codec(&bundle, "jp2").unwrap();
        let image = decode_plugin(&File::open(jp2).unwrap(), entry, None).unwrap();
        assert_eq!((image.width(), image.height()), (256, 160));
    }
}
