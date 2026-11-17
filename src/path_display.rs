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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_only_standard_verbatim_paths() {
        for (input, expected) in [
            (r"\\?\D:\", r"D:\"),
            (r"\\?\UNC\NAS\share\", r"\\NAS\share\"),
            (r"\\?\D:\ExampleArchive\B\pic", r"D:\ExampleArchive\B\pic"),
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
}
