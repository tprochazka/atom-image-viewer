use std::path::Path;

/// Format a path for display without changing the path used for file operations.
pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return rest.to_owned();
        }
        if let Some(unc) = rest.strip_prefix(r"UNC\") {
            let mut parts = unc.split('\\');
            if parts.next().is_some_and(|part| !part.is_empty())
                && parts.next().is_some_and(|part| !part.is_empty())
            {
                return format!(r"\\{unc}");
            }
        }
    }
    text.into_owned()
}

#[cfg(windows)]
// Shell parsing names do not accept the verbatim prefix used by canonicalize().
// Work on UTF-16 code units, including unpaired surrogates; never round-trip via String.
pub(crate) fn shell_path(path: &Path) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    const SLASH: u16 = b'\\' as u16;
    let input: Vec<u16> = path.as_os_str().encode_wide().collect();
    if input.contains(&0) {
        return None;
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
            return None;
        }
        input[4..].to_vec()
    } else {
        input
    };
    if value.contains(&(b'/' as u16)) {
        return None;
    }
    let drive = value.len() >= 3
        && ((value[0] >= b'A' as u16 && value[0] <= b'Z' as u16)
            || (value[0] >= b'a' as u16 && value[0] <= b'z' as u16))
        && value[1] == b':' as u16
        && value[2] == SLASH;
    let unc = value.starts_with(&[SLASH, SLASH]);
    if !drive && !unc {
        return None;
    }
    let parts: Vec<&[u16]> = if drive {
        value[3..].split(|&c| c == SLASH).collect()
    } else {
        value[2..].split(|&c| c == SLASH).collect()
    };
    if parts.iter().any(|p| p.is_empty()) || (unc && parts.len() < 3) {
        return None;
    }
    if unc && (parts[0] == [b'.' as u16] || parts[0] == [b'?' as u16]) {
        return None;
    }
    for part in parts.iter().skip(if unc { 2 } else { 0 }) {
        if part
            .last()
            .is_some_and(|c| *c == b'.' as u16 || *c == b' ' as u16)
            || part.contains(&(b':' as u16))
        {
            return None;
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
            return None;
        }
    }
    value.push(0);
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_only_standard_verbatim_paths() {
        for (input, expected) in [
            (r"\\?\D:\", r"D:\"),
            (r"\\?\UNC\NAS\share\", r"\\NAS\share\"),
            (r"\\?\D:\Photos\Albums", r"D:\Photos\Albums"),
            (r"\\?\UNC\NAS\share\pic", r"\\NAS\share\pic"),
            (r"\\?\Volume{123}\pic", r"\\?\Volume{123}\pic"),
            (r"\\.\PhysicalDrive0", r"\\.\PhysicalDrive0"),
            (r"\\?\D:relative", r"\\?\D:relative"),
            (r"\\?\UNC\server", r"\\?\UNC\server"),
            (r"relative\pic", r"relative\pic"),
        ] {
            assert_eq!(display_path(Path::new(input)), expected);
        }
    }

    #[cfg(windows)]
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
                shell_path(Path::new(path)).is_none(),
                "unexpected accepted input: {path}"
            );
        }
        let mut nul: Vec<u16> = r"C:\file".encode_utf16().collect();
        nul.push(0);
        nul.extend(".jpg".encode_utf16());
        assert!(shell_path(Path::new(&std::ffi::OsString::from_wide(&nul))).is_none());
    }
}
