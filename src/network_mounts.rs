use std::{
    collections::HashMap,
    ffi::OsString,
    io::ErrorKind,
    os::unix::ffi::OsStringExt,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MountKind {
    Local,
    LocalWithVolatileFileIds,
    Network,
}

pub(crate) struct Mounts {
    mounts: HashMap<PathBuf, MountKind>,
    has_network_mounts: bool,
    origins: HashMap<PathBuf, OsString>,
    // Reuse parent lookups within this batch, but recheck links in a later batch.
    local_paths: HashMap<PathBuf, Option<PathBuf>>,
}

impl Mounts {
    pub(crate) fn read() -> Self {
        Self::from_records(platform_mounts())
    }

    fn from_records(records: Vec<(PathBuf, MountKind, OsString)>) -> Self {
        let mut origins = HashMap::new();
        let mounts = records
            .into_iter()
            .map(|(root, kind, origin)| {
                origins.insert(root.clone(), origin);
                (root, kind)
            })
            .collect();
        Self {
            origins,
            ..Self::new(mounts)
        }
    }

    fn new(mounts: Vec<(PathBuf, MountKind)>) -> Self {
        Self {
            has_network_mounts: mounts.iter().any(|(_, kind)| *kind == MountKind::Network),
            mounts: mounts.into_iter().collect(),
            origins: HashMap::new(),
            local_paths: HashMap::new(),
        }
    }

    fn mount_for<'a>(&self, path: &'a Path) -> Option<(&'a Path, MountKind)> {
        path.ancestors()
            .find_map(|ancestor| self.mounts.get(ancestor).map(|&kind| (ancestor, kind)))
    }

    fn mount_is_network(&self, path: &Path) -> bool {
        self.mount_for(path)
            .is_none_or(|(_, kind)| kind == MountKind::Network)
    }

    pub(crate) fn needs_content_identity(&self, canonical_path: &Path) -> bool {
        // A separately mounted volume can get another device number after
        // reconnecting, even if its own inode numbers are stable.
        self.mount_for(canonical_path)
            .is_none_or(|(root, kind)| root != Path::new("/") || kind != MountKind::Local)
    }

    pub(crate) fn deletion_source(&self, path: &Path) -> Option<String> {
        let (root, kind) = self.mount_for(path)?;
        if kind == MountKind::Network {
            let origin = self.origins.get(root)?.to_str()?;
            // Unidentified FUSE mounts can report a generic filesystem name.
            if origin.starts_with("//") || origin.contains(':') {
                return Some(format!("share:{origin}"));
            }
            return None;
        }
        local_deletion_source(root, self.origins.get(root)?)
    }

    pub(crate) fn is_network(&mut self, path: &Path) -> bool {
        if self.has_network_mounts {
            self.resolve_local(path, 0).is_none()
        } else {
            self.mount_is_network(path)
        }
    }

    fn resolve_local(&mut self, path: &Path, depth: u8) -> Option<PathBuf> {
        // Stop before looking up a known remote mount, including one reached via
        // a local symbolic link. Canonicalizing the entire path would query it.
        if depth >= 128 || self.mount_is_network(path) {
            return None;
        }
        if self.mounts.contains_key(path) {
            return Some(path.to_owned());
        }
        if let Some(resolved) = self.local_paths.get(path) {
            return resolved.clone();
        }
        let resolved = self.resolve_local_component(path, depth + 1);
        self.local_paths.insert(path.to_owned(), resolved.clone());
        resolved
    }

    fn resolve_local_component(&mut self, path: &Path, depth: u8) -> Option<PathBuf> {
        let parent = self.resolve_local(path.parent()?, depth)?;
        let candidate = match path.components().next_back()? {
            Component::Normal(name) => parent.join(name),
            Component::ParentDir => parent.parent().unwrap_or(&parent).to_owned(),
            _ => return None,
        };
        if self.mount_is_network(&candidate) {
            return None;
        }
        match std::fs::read_link(&candidate) {
            Ok(target) => self.resolve_local(&parent.join(target), depth),
            Err(error) if matches!(error.kind(), ErrorKind::InvalidInput | ErrorKind::NotFound) => {
                Some(candidate)
            }
            Err(_) => None,
        }
    }
}

#[cfg(target_os = "linux")]
fn platform_mounts() -> Vec<(PathBuf, MountKind, OsString)> {
    // The kernel publishes a snapshot without contacting the target mounts.
    std::fs::read("/proc/self/mountinfo")
        .map(|data| parse_mountinfo(&data))
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn parse_mountinfo(data: &[u8]) -> Vec<(PathBuf, MountKind, OsString)> {
    data.split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let separator = line.windows(3).position(|bytes| bytes == b" - ")?;
            let mount = line[..separator].split(|byte| *byte == b' ').nth(4)?;
            let mut filesystem = line[separator + 3..].split(|byte| *byte == b' ');
            let fs_type = filesystem.next()?;
            let origin = mount_field(filesystem.next()?)?;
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
            Some((mount_path(mount)?, mount_kind(remote, fs_type), origin))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn mount_path(field: &[u8]) -> Option<PathBuf> {
    let path = PathBuf::from(mount_field(field)?);
    path.is_absolute().then_some(path)
}

#[cfg(target_os = "linux")]
fn mount_field(field: &[u8]) -> Option<OsString> {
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
    Some(OsString::from_vec(name))
}

#[cfg(target_os = "macos")]
fn platform_mounts() -> Vec<(PathBuf, MountKind, OsString)> {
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
            let fs_type: Vec<u8> = entry
                .f_fstypename
                .into_iter()
                .take_while(|byte| *byte != 0)
                .map(|byte| byte as u8)
                .collect();
            let remote = entry.f_flags & libc::MNT_LOCAL as u32 == 0;
            let origin = OsString::from_vec(
                entry
                    .f_mntfromname
                    .into_iter()
                    .take_while(|byte| *byte != 0)
                    .map(|byte| byte as u8)
                    .collect(),
            );
            root.is_absolute()
                .then_some((root, mount_kind(remote, &fs_type), origin))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn local_deletion_source(_root: &Path, origin: &std::ffi::OsStr) -> Option<String> {
    let origin = Path::new(origin);
    if !origin.starts_with("/dev") {
        return None;
    }
    let device = origin.canonicalize().ok()?;
    std::fs::read_dir("/dev/disk/by-uuid")
        .ok()?
        .filter_map(Result::ok)
        .find(|entry| entry.path().canonicalize().ok().as_ref() == Some(&device))
        .and_then(|entry| entry.file_name().into_string().ok())
        .map(|uuid| format!("volume:{uuid}"))
}

#[cfg(target_os = "macos")]
fn local_deletion_source(root: &Path, _origin: &std::ffi::OsStr) -> Option<String> {
    use objc2_foundation::{NSString, NSURL, NSURLVolumeUUIDStringKey};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(root)?;
        let mut value = None;
        unsafe {
            url.getResourceValue_forKey_error(&mut value, NSURLVolumeUUIDStringKey)
                .ok()?
        };
        let uuid = value.as_ref()?.downcast_ref::<NSString>()?;
        Some(format!("volume:{uuid}"))
    })
}

fn mount_kind(remote: bool, fs_type: &[u8]) -> MountKind {
    if remote {
        MountKind::Network
    } else if matches!(
        fs_type,
        b"vfat" | b"msdos" | b"exfat" | b"msdos_fskit" | b"exfat_fskit"
    ) {
        // A FAT file can get another inode after the same volume is reattached.
        MountKind::LocalWithVolatileFileIds
    } else {
        MountKind::Local
    }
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
        let mounts = Mounts::from_records(parse_mountinfo(table));
        assert!(mounts.mount_is_network(Path::new("/mnt/My Photos/photo.jpg")));
        assert_eq!(
            mounts
                .deletion_source(Path::new("/mnt/My Photos/nested/photo.jpg"))
                .as_deref(),
            Some("share://nas/photos"),
        );
        assert_eq!(
            mounts.deletion_source(Path::new("/run/gvfs/folder/photo.jpg")),
            None
        );
        assert!(mounts.mount_is_network(Path::new("/run/gvfs/folder/photo.jpg")));
        assert!(!mounts.mount_is_network(Path::new("/mnt/My Photos/local/photo.jpg")));
        assert!(!mounts.mount_is_network(Path::new("/mnt/My Photos2/photo.jpg")));
        assert!(!mounts.mount_is_network(Path::new("/home/user/photo.jpg")));
    }

    #[test]
    fn removable_file_ids_do_not_force_the_network_queue() {
        let mounts = Mounts::new(vec![
            (PathBuf::from("/"), mount_kind(false, b"ext4")),
            (PathBuf::from("/external"), mount_kind(false, b"vfat")),
            (
                PathBuf::from("/external/stable"),
                mount_kind(false, b"apfs"),
            ),
        ]);
        assert!(!mounts.mount_is_network(Path::new("/external/photo.jpg")));
        assert!(!mounts.mount_is_network(Path::new("/external/stable/photo.jpg")));
        assert!(mounts.needs_content_identity(Path::new("/external/photo.jpg")));
        assert!(mounts.needs_content_identity(Path::new("/external/stable/photo.jpg")));
        assert!(!mounts.needs_content_identity(Path::new("/home/photo.jpg")));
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
    fn native_mounts_can_classify_a_missing_file_on_a_local_path() {
        let path = std::env::temp_dir().canonicalize().unwrap();
        let mut mounts = Mounts::read();
        assert!(!mounts.is_network(&path.join("not-present/photo.jpg")));
    }

    #[test]
    fn local_aliases_follow_relative_links_and_stop_at_remote_mounts() {
        use std::{fs, os::unix::fs::symlink};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("local")).unwrap();
        fs::create_dir(root.join("links")).unwrap();
        symlink("../remote", root.join("links/network")).unwrap();
        symlink("../local", root.join("links/folder")).unwrap();
        symlink("network/photo.jpg", root.join("links/photo.jpg")).unwrap();
        symlink("loop", root.join("links/loop")).unwrap();

        let mut mounts = Mounts::new(vec![
            (root.clone(), MountKind::Local),
            (root.join("remote"), MountKind::Network),
        ]);
        assert!(mounts.is_network(&root.join("links/network/photo.jpg")));
        assert!(mounts.is_network(&root.join("links/photo.jpg")));
        assert!(!mounts.is_network(&root.join("links/folder/photo.jpg")));
        assert!(mounts.is_network(&root.join("links/loop/photo.jpg")));
    }
}
