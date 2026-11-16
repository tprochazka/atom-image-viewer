use std::{cmp::Ordering, path::Path};

/// A cached, normalized path used by both in-memory and SQLite ordering.
#[derive(Eq, PartialEq)]
pub(crate) struct Key(String);

impl Key {
    pub(crate) fn new(path: &Path) -> Self {
        Self(normalize(path))
    }
}

pub(crate) fn normalize(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    let mut key = text.to_lowercase();
    key.push('\0');
    key.push_str(&text);
    if path.to_str().is_none() {
        use std::fmt::Write;
        key.push('\0');
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            for unit in path.as_os_str().encode_wide() {
                write!(key, "{unit:04x}").expect("writing to a String cannot fail");
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            for byte in path.as_os_str().as_bytes() {
                write!(key, "{byte:02x}").expect("writing to a String cannot fail");
            }
        }
    }
    key
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        compare(&self.0, &other.0)
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn compare(a: &str, b: &str) -> Ordering {
    let (a_folded, a_original) = a.split_once('\0').unwrap_or((a, ""));
    let (b_folded, b_original) = b.split_once('\0').unwrap_or((b, ""));
    let (a_parent, a_name) = a_folded.rsplit_once('/').unwrap_or(("", a_folded));
    let (b_parent, b_name) = b_folded.rsplit_once('/').unwrap_or(("", b_folded));
    let mut ac = a_parent.split('/');
    let mut bc = b_parent.split('/');
    loop {
        match (ac.next(), bc.next()) {
            (Some(x), Some(y)) => {
                let order = natord::compare(x, y);
                if order != Ordering::Equal {
                    return order;
                }
            }
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (None, None) => break,
        }
    }
    natord::compare(a_name, b_name)
        .then_with(|| a_folded.cmp(b_folded))
        .then_with(|| a_original.cmp(b_original))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_names_use_natural_component_order() {
        let mut paths = [
            "root/a-/x.jpg",
            "root/a/sub/x.jpg",
            "root/a/10.jpg",
            "root/2.jpg",
            "root/a/2.jpg",
            "root/10.jpg",
            "root/a2/x.jpg",
            "root/a10/x.jpg",
        ];
        paths.sort_by(|a, b| compare(a, b));
        assert_eq!(
            paths,
            [
                "root/2.jpg",
                "root/10.jpg",
                "root/a/2.jpg",
                "root/a/10.jpg",
                "root/a/sub/x.jpg",
                "root/a-/x.jpg",
                "root/a2/x.jpg",
                "root/a10/x.jpg"
            ]
        );
    }

    #[test]
    fn case_insensitive_order_has_deterministic_original_tie_break() {
        let upper = normalize(Path::new("Folder/Photo.JPG"));
        let lower = normalize(Path::new("folder/photo.jpg"));
        assert_ne!(upper, lower);
        assert_eq!(compare(&upper, &lower), Ordering::Less);
        assert_eq!(compare(&lower, &upper), Ordering::Greater);
        assert_eq!(compare(&upper, &upper), Ordering::Equal);
    }

    #[cfg(unix)]
    #[test]
    fn invalid_unicode_names_keep_distinct_raw_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let a = normalize(Path::new(std::ffi::OsStr::from_bytes(b"folder/\xff.jpg")));
        let b = normalize(Path::new(std::ffi::OsStr::from_bytes(b"folder/\xfe.jpg")));
        assert_ne!(compare(&a, &b), Ordering::Equal);
    }

    #[cfg(windows)]
    #[test]
    fn invalid_unicode_names_keep_distinct_wide_units() {
        use std::os::windows::ffi::OsStringExt;
        let a = std::ffi::OsString::from_wide(&[0xd800]);
        let b = std::ffi::OsString::from_wide(&[0xd801]);
        assert_ne!(
            compare(&normalize(Path::new(&a)), &normalize(Path::new(&b))),
            Ordering::Equal
        );
    }
}
