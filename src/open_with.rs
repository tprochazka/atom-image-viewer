//! Windows shell association discovery. All Shell calls run in a worker STA.
use std::path::Path;

#[derive(Clone)]
pub struct Handler {
    pub id: String,
    pub name: String,
    pub recommended: bool,
    pub icon: Option<eframe::egui::ColorImage>,
}

fn sort_handlers(handlers: &mut [Handler]) {
    // Stable ordering preserves the Shell's order within each group.
    handlers.sort_by_key(|handler| !handler.recommended);
}

fn is_own_handler(id: &str) -> bool {
    let identity = crate::identity::app();
    let candidate = id.trim().trim_matches('"');
    let basename = candidate.rsplit(['\\', '/']).next().unwrap_or(candidate);
    [
        identity.app_id.as_str(),
        identity.prog_id.as_str(),
        identity.executable_name.as_str(),
        "LumenView.Image",
        "lumenview.exe",
    ]
    .iter()
    .any(|ours| candidate.eq_ignore_ascii_case(ours) || basename.eq_ignore_ascii_case(ours))
}

fn repair_missing_alpha(rgba: &mut [u8]) {
    if rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            if pixel[..3].iter().any(|channel| *channel != 0) {
                pixel[3] = 255;
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    use windows::{
        Win32::{
            Graphics::Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
                DIB_RGB_COLORS, DeleteDC, DeleteObject, HGDIOBJ, SelectObject,
            },
            System::Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                IDataObject,
            },
            UI::{
                Shell::{
                    ASSOC_FILTER_NONE, BHID_DataObject, ExtractIconExW, IAssocHandler, IShellItem,
                    IShellItemArray, SHAssocEnumHandlers, SHCreateItemFromParsingName,
                    SHCreateShellItemArrayFromShellItem,
                },
                WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON},
            },
        },
        core::{PCWSTR, PWSTR},
    };

    struct Com;
    impl Com {
        fn new() -> Result<Self, String> {
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .map_err(|e| e.to_string())?;
            }
            Ok(Self)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }
    // Shell parsing names do not accept the verbatim prefix used by canonicalize().
    // Work on UTF-16 code units, including unpaired surrogates; never round-trip via String.
    fn shell_path(path: &Path) -> Result<Vec<u16>, String> {
        const SLASH: u16 = b'\\' as u16;
        let input: Vec<u16> = path.as_os_str().encode_wide().collect();
        let bad = || "Cestu nelze bezpečně předat Windows Shellu".to_owned();
        if input.contains(&0) {
            return Err(bad());
        }
        let ascii_eq = |a: u16, b: u8| a <= 127 && (a as u8).eq_ignore_ascii_case(&b);
        let starts_unc = input.len() >= 8
            && input[..4] == [SLASH, SLASH, b'?' as u16, SLASH]
            && ascii_eq(input[4], b'U')
            && ascii_eq(input[5], b'N')
            && ascii_eq(input[6], b'C')
            && input[7] == SLASH;
        let mut value = if starts_unc {
            let mut out = vec![SLASH, SLASH];
            out.extend_from_slice(&input[8..]);
            out
        } else if input.starts_with(&[SLASH, SLASH, b'?' as u16, SLASH]) {
            if input.len() < 7
                || !((input[4] as u32 >= b'A' as u32 && input[4] as u32 <= b'Z' as u32)
                    || (input[4] as u32 >= b'a' as u32 && input[4] as u32 <= b'z' as u32))
                || input[5] != b':' as u16
                || input[6] != SLASH
            {
                return Err(bad());
            }
            input[4..].to_vec()
        } else {
            input
        };
        if value.contains(&(b'/' as u16)) {
            return Err(bad());
        }
        let drive = value.len() >= 3
            && ((value[0] >= b'A' as u16 && value[0] <= b'Z' as u16)
                || (value[0] >= b'a' as u16 && value[0] <= b'z' as u16))
            && value[1] == b':' as u16
            && value[2] == SLASH;
        let unc = value.starts_with(&[SLASH, SLASH]);
        if !drive && !unc {
            return Err(bad());
        }
        let parts: Vec<&[u16]> = if drive {
            value[3..].split(|&c| c == SLASH).collect()
        } else {
            value[2..].split(|&c| c == SLASH).collect()
        };
        if parts.iter().any(|p| p.is_empty()) || (unc && parts.len() < 3) {
            return Err(bad());
        }
        if unc && (parts[0] == [b'.' as u16] || parts[0] == [b'?' as u16]) {
            return Err(bad());
        }
        for part in parts.iter().skip(if unc { 2 } else { 0 }) {
            if part
                .last()
                .is_some_and(|c| *c == b'.' as u16 || *c == b' ' as u16)
                || part.contains(&(b':' as u16))
            {
                return Err(bad());
            }
            let stem = part.split(|&c| c == b'.' as u16).next().unwrap_or_default();
            let stem = &stem[..stem
                .iter()
                .rposition(|&c| c != b' ' as u16)
                .map_or(0, |i| i + 1)];
            let same = |name: &[u8]| {
                stem.len() == name.len() && stem.iter().zip(name).all(|(&a, &b)| ascii_eq(a, b))
            };
            let com_lpt = stem.len() == 4
                && (stem[..3].iter().zip(b"COM").all(|(&a, &b)| ascii_eq(a, b))
                    || stem[..3].iter().zip(b"LPT").all(|(&a, &b)| ascii_eq(a, b)))
                && matches!(stem[3], 0x31..=0x39 | 0x00b9 | 0x00b2 | 0x00b3);
            if same(b"CON")
                || same(b"PRN")
                || same(b"AUX")
                || same(b"NUL")
                || same(b"CONIN$")
                || same(b"CONOUT$")
                || same(b"CLOCK$")
                || com_lpt
            {
                return Err(bad());
            }
        }
        value.push(0);
        Ok(value)
    }
    unsafe fn owned_string(value: PWSTR) -> String {
        let text = unsafe { value.to_string() }.unwrap_or_default();
        unsafe {
            CoTaskMemFree(Some(value.0.cast::<c_void>()));
        }
        text
    }
    fn extension(path: &Path) -> Result<Vec<u16>, String> {
        let ext = path.extension().ok_or("Soubor nemá příponu")?;
        let mut result = vec![b'.' as u16];
        result.extend(ext.encode_wide());
        result.push(0);
        Ok(result)
    }
    unsafe fn each_handler(
        path: &Path,
        mut f: impl FnMut(IAssocHandler) -> bool,
    ) -> Result<(), String> {
        let ext = extension(path)?;
        let iter = unsafe { SHAssocEnumHandlers(PCWSTR(ext.as_ptr()), ASSOC_FILTER_NONE) }
            .map_err(|e| e.to_string())?;
        loop {
            let mut item = [None];
            let mut fetched = 0;
            unsafe { iter.Next(&mut item, Some(&mut fetched)) }.map_err(|e| e.to_string())?;
            if fetched == 0 {
                break;
            }
            if let Some(handler) = item[0].take()
                && !f(handler)
            {
                break;
            }
        }
        Ok(())
    }
    unsafe fn icon(handler: &IAssocHandler) -> Option<eframe::egui::ColorImage> {
        let mut loc = PWSTR::null();
        let mut index = 0;
        unsafe { handler.GetIconLocation(&mut loc, &mut index) }.ok()?;
        let path = unsafe { owned_string(loc) };
        let path = wide(path.as_ref());
        let mut icon = HICON::default();
        if unsafe { ExtractIconExW(PCWSTR(path.as_ptr()), index, None, Some(&mut icon), 1) } == 0 {
            return None;
        }
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 32,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap =
            unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) };
        let result = if let Ok(bitmap) = bitmap {
            let old = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
            unsafe {
                ptr::write_bytes(bits, 0, 32 * 32 * 4);
            }
            let drawn = unsafe { DrawIconEx(dc, 0, 0, icon, 32, 32, 0, None, DI_NORMAL) }.is_ok();
            let data = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), 32 * 32 * 4) };
            let mut rgba = data.to_vec();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            unsafe {
                SelectObject(dc, old);
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
            repair_missing_alpha(&mut rgba);
            drawn.then(|| eframe::egui::ColorImage::from_rgba_premultiplied([32, 32], &rgba))
        } else {
            None
        };
        unsafe {
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(icon);
        }
        result
    }
    pub fn enumerate(path: &Path) -> Result<Vec<Handler>, String> {
        let _com = Com::new()?;
        let mut handlers = Vec::new();
        unsafe {
            each_handler(path, |h| {
                let id = h.GetName().map(|s| owned_string(s)).unwrap_or_default();
                let name = h.GetUIName().map(|s| owned_string(s)).unwrap_or_default();
                if !id.is_empty() && !name.is_empty() && !is_own_handler(&id) {
                    handlers.push(Handler {
                        id,
                        name,
                        recommended: h.IsRecommended().0 == 0,
                        icon: icon(&h),
                    });
                }
                true
            })?;
        }
        sort_handlers(&mut handlers);
        Ok(handlers)
    }
    pub fn invoke(path: &Path, id: &str) -> Result<(), String> {
        let _com = Com::new()?;
        let mut found = None;
        unsafe {
            each_handler(path, |h| {
                if h.GetName()
                    .map(|s| owned_string(s))
                    .is_ok_and(|name| name == id)
                {
                    found = Some(h);
                    false
                } else {
                    true
                }
            })?;
        }
        let handler = found.ok_or("Aplikace již není registrovaná")?;
        let object = data_object(path)?;
        unsafe { handler.Invoke(&object) }.map_err(|e| format!("IAssocHandler::Invoke: {e:?}"))
    }

    fn data_object(path: &Path) -> Result<IDataObject, String> {
        let full = shell_path(path)?;
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(full.as_ptr()), None) }
            .map_err(|e| format!("SHCreateItemFromParsingName: {e:?}"))?;
        let items: IShellItemArray = unsafe { SHCreateShellItemArrayFromShellItem(&item) }
            .map_err(|e| format!("SHCreateShellItemArrayFromShellItem: {e:?}"))?;
        unsafe { items.BindToHandler(None, &BHID_DataObject) }
            .map_err(|e| format!("IShellItemArray::BindToHandler(BHID_DataObject): {e:?}"))
    }

    #[cfg(test)]
    #[test]
    fn shell_path_preserves_raw_utf16_and_rejects_unsafe_namespaces() {
        use std::os::windows::ffi::OsStringExt;
        let check = |input: &str, expected: &str| {
            let actual = shell_path(Path::new(input)).unwrap();
            assert_eq!(
                actual,
                expected.encode_utf16().chain(Some(0)).collect::<Vec<_>>()
            );
        };
        check(r"\\?\C:\fotky\猫.jpg", r"C:\fotky\猫.jpg");
        check(
            r"\\?\unc\server\share\žluťoučký.jpg",
            r"\\server\share\žluťoučký.jpg",
        );
        check(r"C:\fotky\猫.jpg", r"C:\fotky\猫.jpg");
        check(r"\\server\share\猫.jpg", r"\\server\share\猫.jpg");
        let mut raw: Vec<u16> = r"\\?\C:\fotky\".encode_utf16().collect();
        raw.push(0xd800);
        raw.extend(".jpg".encode_utf16());
        let os = std::ffi::OsString::from_wide(&raw);
        let actual = shell_path(Path::new(&os)).unwrap();
        let mut expected = raw[4..].to_vec();
        expected.push(0);
        assert_eq!(actual, expected);
        for path in [
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\a.jpg",
            r"\\.\PhysicalDrive0",
            r"\\?\Volume{abc}\a.jpg",
            r"\\?\C:\dir\photo.jpg.",
            r"\\?\C:\dir\photo.jpg ",
            r"\\?\C:\dir\NUL.jpg",
            r"\\?\C:\dir\CON .jpg",
            r"\\?\C:\dir\COM².jpg",
            r"\\?\C:\dir\CONOUT$",
            r"\\?\C:\dir\photo.jpg:stream",
            r"\\?\UNC\server\share",
            r"C:relative.jpg",
            r"\??\C:\file.jpg",
        ] {
            assert!(
                shell_path(Path::new(path)).is_err(),
                "unexpected accepted input: {path}"
            );
        }
        let mut nul: Vec<u16> = r"C:\file".encode_utf16().collect();
        nul.push(0);
        nul.extend(".jpg".encode_utf16());
        assert!(shell_path(Path::new(&std::ffi::OsString::from_wide(&nul))).is_err());
    }
    #[cfg(test)]
    #[test]
    #[ignore = "requires the Windows Shell; does not invoke applications"]
    fn windows_shell_data_object_contains_only_selected_file() {
        use windows::Win32::{
            System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            UI::Shell::{SHCreateShellItemArrayFromDataObject, SIGDN_FILESYSPATH},
        };
        let _com = Com::new().expect("initialize COM");
        let directory = tempfile::tempdir().expect("create temp directory");
        let file = directory.path().join("association-žluťoučký-猫.png");
        std::fs::write(&file, []).expect("create synthetic PNG path");
        let canonical = file.canonicalize().expect("canonicalize test file");
        assert!(
            canonical
                .as_os_str()
                .encode_wide()
                .take(4)
                .eq([92, 92, 63, 92])
        );
        for path in [&file, &canonical] {
            let object = data_object(path).expect("create data object");
            let format = FORMATETC {
                cfFormat: 15,
                ptd: ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            // CF_HDROP is the predefined format 15; no global clipboard is modified.
            assert_eq!(
                unsafe { object.QueryGetData(&format) }.0,
                0,
                "CF_HDROP unsupported"
            );
            let items: IShellItemArray = unsafe { SHCreateShellItemArrayFromDataObject(&object) }
                .expect("decode Shell selection");
            assert_eq!(unsafe { items.GetCount() }.expect("count selection"), 1);
            let item = unsafe { items.GetItemAt(0) }.expect("get selected item");
            let selected = unsafe {
                owned_string(
                    item.GetDisplayName(SIGDN_FILESYSPATH)
                        .expect("get selected path"),
                )
            };
            assert_eq!(std::path::Path::new(&selected), file.as_path());
        }
    }
}
#[cfg(windows)]
pub use platform::{enumerate, invoke};
#[cfg(not(windows))]
pub fn enumerate(_: &Path) -> Result<Vec<Handler>, String> {
    Err("Pouze Windows".into())
}
#[cfg(not(windows))]
pub fn invoke(_: &Path, _: &str) -> Result<(), String> {
    Err("Pouze Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recommended_handlers_come_first_without_losing_other_handlers() {
        let make = |name: &str, recommended| Handler {
            id: name.into(),
            name: name.into(),
            recommended,
            icon: None,
        };
        let mut handlers = vec![
            make("other1", false),
            make("photo1", true),
            make("other2", false),
            make("photo2", true),
        ];
        sort_handlers(&mut handlers);
        assert_eq!(
            handlers.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["photo1", "photo2", "other1", "other2"]
        );
    }
    #[test]
    fn identifies_only_own_registered_names_and_executable() {
        assert!(is_own_handler("C:\\Apps\\ATOMIMAGEVIEWER.EXE"));
        assert!(is_own_handler("atomsoft.atomimageviewer.image"));
        assert!(is_own_handler("LumenView.Image"));
        assert!(!is_own_handler("OtherImageViewer.exe"));
    }
    // Exercises the machine's registered Shell handlers without invoking any of them.
    // The result depends on the machine, so an empty list is a valid outcome.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Windows Shell and queries the machine's registered associations"]
    fn windows_shell_enumerates_png_handlers_without_launching_apps() {
        let directory = tempfile::tempdir().expect("create temporary directory");
        let image = directory.path().join("association-smoke.png");
        std::fs::write(&image, []).expect("create synthetic PNG path");
        let handlers = enumerate(&image).expect("enumerate PNG associations");
        let mut ids = std::collections::HashSet::new();
        for handler in handlers {
            assert!(!handler.id.trim().is_empty(), "handler ID is empty");
            assert!(
                !handler.name.trim().is_empty(),
                "handler display name is empty"
            );
            assert!(!is_own_handler(&handler.id), "own handler was returned");
            assert!(
                ids.insert(handler.id.to_lowercase()),
                "duplicate handler ID: {}",
                handler.id
            );
            if let Some(icon) = handler.icon {
                assert_eq!(icon.size, [32, 32]);
                assert_eq!(icon.pixels.len(), 32 * 32);
            }
        }
    }

    #[test]
    fn repairs_only_completely_missing_alpha() {
        let mut missing = [0, 0, 0, 0, 20, 10, 2, 0];
        repair_missing_alpha(&mut missing);
        assert_eq!(missing, [0, 0, 0, 0, 20, 10, 2, 255]);
        let mut present = [10, 0, 0, 10, 20, 0, 0, 0];
        repair_missing_alpha(&mut present);
        assert_eq!(present, [10, 0, 0, 10, 20, 0, 0, 0]);
    }
}
