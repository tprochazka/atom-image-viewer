use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

pub(crate) struct Mounts(HashMap<PathBuf, bool>);

impl Mounts {
    pub(crate) fn read() -> Self {
        Self(platform_mounts().into_iter().collect())
    }

    pub(crate) fn is_network(&self, path: &Path) -> bool {
        path.ancestors()
            .find_map(|ancestor| self.0.get(ancestor).copied())
            .unwrap_or(true)
    }
}

#[cfg(target_os = "linux")]
fn platform_mounts() -> Vec<(PathBuf, bool)> {
    // The kernel publishes a snapshot. Do not query any target mount or resolve
    // symlinks here: an idle server must not hold up the local worker.
    std::fs::read("/proc/self/mountinfo")
        .map(|data| parse_mountinfo(&data))
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn parse_mountinfo(data: &[u8]) -> Vec<(PathBuf, bool)> {
    data.split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let separator = line.windows(3).position(|bytes| bytes == b" - ")?;
            let mount = line[..separator].split(|byte| *byte == b' ').nth(4)?;
            let fs_type = line[separator + 3..].split(|byte| *byte == b' ').next()?;
            let remote = matches!(
                fs_type,
                b"nfs"
                    | b"nfs4"
                    | b"cifs"
                    | b"smb3"
                    | b"smbfs"
                    | b"ceph"
                    | b"glusterfs"
                    | b"afs"
                    | b"9p"
                    | b"autofs"
                    | b"davfs"
                    | b"sshfs"
            ) || fs_type.starts_with(b"fuse.");
            Some((mount_path(mount)?, remote))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn mount_path(field: &[u8]) -> Option<PathBuf> {
    let mut name = Vec::with_capacity(field.len());
    let mut bytes = field.iter().copied();
    while let Some(byte) = bytes.next() {
        let decoded = if byte == b'\\' {
            match [bytes.next()?, bytes.next()?, bytes.next()?] {
                [b'0', b'4', b'0'] => b' ',
                [b'0', b'1', b'1'] => b'\t',
                [b'0', b'1', b'2'] => b'\n',
                [b'1', b'3', b'4'] => b'\\',
                _ => return None,
            }
        } else {
            byte
        };
        name.push(decoded);
    }
    let path = PathBuf::from(OsString::from_vec(name));
    path.is_absolute().then_some(path)
}

#[cfg(target_os = "macos")]
fn platform_mounts() -> Vec<(PathBuf, bool)> {
    use std::{
        mem::{MaybeUninit, size_of},
        ptr,
    };

    // MNT_NOWAIT only returns cached mount information, including MNT_LOCAL.
    // SAFETY: A null buffer requests a count without writing any records.
    let count = unsafe { libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    let mut buffer = vec![MaybeUninit::<libc::statfs>::uninit(); count.min(4096) + 8];
    let capacity = (buffer.len() * size_of::<libc::statfs>()) as libc::c_int;
    // SAFETY: The buffer is aligned and can hold capacity bytes. Only access
    // the entries the API reports writing, up to the number allocated.
    let written =
        unsafe { libc::getfsstat(buffer.as_mut_ptr().cast(), capacity, libc::MNT_NOWAIT) };
    buffer
        .into_iter()
        .take(usize::try_from(written).unwrap_or_default())
        .filter_map(|entry| {
            // SAFETY: These are the entries written by getfsstat.
            let entry = unsafe { entry.assume_init() };
            let name = entry
                .f_mntonname
                .into_iter()
                .take_while(|byte| *byte != 0)
                .map(|byte| byte as u8)
                .collect();
            let root = PathBuf::from(OsString::from_vec(name));
            root.is_absolute()
                .then_some((root, entry.f_flags & libc::MNT_LOCAL as u32 == 0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn mount_table_distinguishes_network_mounts_and_nested_local_filesystems() {
        let table = b"1 0 0:1 / / rw - ext4 /dev/root rw\n\
          2 1 0:2 / /mnt/My\\040Photos rw shared:42 - cifs //nas/photos rw\n\
          3 2 0:3 / /mnt/My\\040Photos/local rw - tmpfs tmpfs rw\n\
          4 1 0:4 / /run/gvfs rw - fuse.gvfsd-fuse gvfsd-fuse rw\n";
        let mounts = Mounts(parse_mountinfo(table).into_iter().collect());
        assert!(mounts.is_network(Path::new("/mnt/My Photos/photo.jpg")));
        assert!(mounts.is_network(Path::new("/run/gvfs/folder/photo.jpg")));
        assert!(!mounts.is_network(Path::new("/mnt/My Photos/local/photo.jpg")));
        assert!(!mounts.is_network(Path::new("/mnt/My Photos2/photo.jpg")));
        assert!(!mounts.is_network(Path::new("/home/user/photo.jpg")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mount_paths_keep_escaped_and_non_utf8_bytes() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let path = mount_path(b"/mnt/a\\134b\\011\\012\xff").unwrap();
        assert_eq!(path, Path::new(OsStr::from_bytes(b"/mnt/a\\b\t\n\xff")));
        assert!(mount_path(b"/mnt/bad\\123").is_none());
    }

    #[test]
    fn native_mounts_can_classify_an_existing_local_path_lexically() {
        let path = std::env::temp_dir().canonicalize().unwrap();
        let mounts = Mounts::read();
        assert!(!mounts.is_network(&path.join("not-present/photo.jpg")));
    }
}
