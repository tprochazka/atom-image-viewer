use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

const REVISION_FILE: &str = "bundle-revision";
const MAX_MODULE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct CodecRelease {
    pub version: Version,
    tag: String,
    asset: &'static str,
    pub size: u64,
    signed: bool,
    revision: Option<String>,
}

impl CodecRelease {
    fn url(&self) -> String {
        format!("{GITHUB}/download/{}/{}", self.tag, self.asset)
    }

    pub fn can_install(&self) -> bool {
        self.is_pinned_trial() || (self.signed && publisher_key().is_some())
    }

    fn is_pinned_trial(&self) -> bool {
        trial_release_pin(&self.version, self.asset).is_some()
    }
}

pub(super) fn asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("ATomImageViewer-codecs-win-x64.zip"),
        ("linux", "x86_64") => Some("ATomImageViewer-codecs-linux-amd64.zip"),
        ("macos", "aarch64") => Some("ATomImageViewer-codecs-macos-arm64.zip"),
        ("macos", "x86_64") => Some("ATomImageViewer-codecs-macos-x64.zip"),
        _ => None,
    }
}

pub(super) fn release_for(
    tag: &str,
    version: &Version,
    assets: &[GitHubAsset],
    notes: Option<&str>,
) -> Option<CodecRelease> {
    let asset = asset_name()?;
    let size = assets
        .iter()
        .find(|entry| {
            entry.name == asset
                && entry.state == "uploaded"
                && (1..=MAX_PACKAGE_BYTES).contains(&entry.size)
        })?
        .size;
    Some(CodecRelease {
        version: version.clone(),
        tag: tag.to_owned(),
        asset,
        size,
        signed: has_small_asset(assets, &format!("{asset}.minisig"), 8192),
        revision: notes
            .and_then(|notes| release_revision(notes, asset))
            .map(str::to_owned),
    })
}

fn pending_directory(version: &Version) -> PathBuf {
    crate::settings::Settings::path()
        .with_file_name("codec-updates")
        .join(version.to_string())
}

fn release_revision<'a>(notes: &'a str, asset: &str) -> Option<&'a str> {
    let prefix = format!("<!-- atomviewer-codecs: {asset} ");
    notes
        .lines()
        .find_map(|line| revision(line.strip_prefix(&prefix)?.strip_suffix(" -->")?))
}

fn revision(text: &str) -> Option<&str> {
    let text = text.trim();
    (text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(text)
}

fn module_name(plugin: &crate::codec_plugins::Plugin) -> String {
    format!(
        "aiv_codec_{}{}",
        plugin.module,
        std::env::consts::DLL_SUFFIX
    )
}

fn managed_destination() -> Option<PathBuf> {
    let directories = crate::codec_plugins::codec_directories();
    let first = directories.first()?;
    // A manually installed bundle in a secondary system-wide location stays in
    // place. The managed upgrade shadows it in the normal per-user directory.
    directories
        .iter()
        .any(|directory| {
            crate::codec_plugins::PLUGINS
                .iter()
                .any(|plugin| crate::codec_plugins::plugin_path(directory, plugin.module).is_ok())
        })
        .then(|| first.join("codecs"))
}

fn read_small(client: &ureq::Agent, url: &str, limit: u64) -> Result<String> {
    Ok(client
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()?)
}

pub(super) fn download_and_install(
    release: &CodecRelease,
    mut publish: impl FnMut(u64),
) -> Result<()> {
    anyhow::ensure!(
        release.can_install(),
        "The codec release cannot be authenticated"
    );
    let destination = crate::codec_plugins::codec_directories()
        .into_iter()
        .next()
        .context("Missing codec installation directory")?
        .join("codecs");
    let client = agent(Duration::from_secs(180), 4);
    let temp = tempfile::Builder::new()
        .prefix("atomviewer-codecs-")
        .tempdir()?;
    let archive_path = temp.path().join(release.asset);
    let mut download = fs::File::create_new(&archive_path)?;
    transfer_archive(&client, release, &mut download, &mut publish)?;
    drop(download);
    publish(VERIFYING_PACKAGE);
    if !release.is_pinned_trial() {
        let signature = read_small(&client, &format!("{}.minisig", release.url()), 8192)?;
        fs::write(
            archive_path.with_file_name(format!("{}.minisig", release.asset)),
            signature,
        )?;
    }
    let archive = verified_archive(&archive_path, &release.version, release.asset)?;
    publish(PREPARING_CODECS);
    // Installed modules may already be mapped, so only add missing modules.
    // The automatic updater uses the replacement mode before loading codecs.
    install_archive(
        archive,
        &destination,
        InstallMode::AddMissing {
            legacy_trial: release.is_pinned_trial(),
        },
    )?;
    crate::codec_plugins::invalidate_inventory();
    Ok(())
}

fn verified_archive(path: &Path, version: &Version, asset: &str) -> Result<fs::File> {
    use std::io::Seek;
    let mut archive = fs::File::open(path)?;
    verify_package(path, &archive, version, asset)?;
    archive.rewind()?;
    Ok(archive)
}

fn transfer_archive(
    client: &ureq::Agent,
    release: &CodecRelease,
    file: &mut fs::File,
    publish: impl FnMut(u64),
) -> Result<()> {
    let mut response = client.get(release.url()).call()?;
    let received = copy_package(
        &mut response.body_mut().as_reader().take(release.size + 1),
        file,
        publish,
    )?;
    anyhow::ensure!(
        received == release.size,
        "The codec archive size differs from the release"
    );
    Ok(())
}

pub(super) fn pending_update(release: &CodecRelease) -> Option<PathBuf> {
    if !release.signed || publisher_key().is_none() {
        return None;
    }
    let destination = managed_destination()?;
    let pending = pending_directory(&release.version);
    if pending.is_dir() {
        return None;
    }
    if let Some(remote) = release.revision.as_deref()
        && read_installed_revision(&destination).as_deref() == Some(remote)
        && destination.parent().is_some_and(|parent| {
            crate::codec_plugins::PLUGINS
                .iter()
                .all(|plugin| crate::codec_plugins::plugin_path(parent, plugin.module).is_ok())
        })
    {
        return None;
    }
    Some(pending)
}

pub(super) fn queue_update(
    release: &CodecRelease,
    pending: &Path,
    mut publish: impl FnMut(u64),
) -> Result<()> {
    let client = agent(Duration::from_secs(30), 4);
    let url = release.url();
    let signature = read_small(&client, &format!("{url}.minisig"), 8192)?;
    let parent = pending.parent().context("Missing codec update directory")?;
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let archive = temp.path().join(release.asset);
    fs::write(
        archive.with_file_name(format!("{}.minisig", release.asset)),
        signature,
    )?;
    let mut file = fs::File::create_new(&archive)?;
    transfer_archive(&client, release, &mut file, &mut publish)?;
    publish(VERIFYING_PACKAGE);
    file.sync_all()?;
    drop(file);
    verify_package(
        &archive,
        &fs::File::open(&archive)?,
        &release.version,
        release.asset,
    )?;
    // The target build applies this on startup, before it loads any modules.
    // Atomic publication keeps an interrupted download out of the startup path.
    if let Err(error) = fs::rename(temp.path(), pending)
        && !pending.is_dir()
    {
        return Err(error.into());
    }
    Ok(())
}

fn read_installed_revision(destination: &Path) -> Option<String> {
    let mut text = String::new();
    fs::File::open(destination.join(REVISION_FILE))
        .ok()?
        .take(129)
        .read_to_string(&mut text)
        .ok()?;
    revision(&text)
        .filter(|_| text.len() <= 128)
        .map(str::to_owned)
}

pub(crate) fn apply_pending_codecs() {
    if let Err(error) = apply_pending() {
        crate::support_log::record(crate::support_log::Level::Warn, "Updates", || {
            format!("Applying codec pack: {error:#}")
        });
    }
}

fn apply_pending() -> Result<()> {
    let Some(asset) = asset_name() else {
        return Ok(());
    };
    let version = Version::parse(env!("ATOM_BUILD_VERSION"))?;
    let pending = pending_directory(&version);
    let archive_path = pending.join(asset);
    if !archive_path.is_file() {
        return Ok(());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pending.with_file_name(format!("{version}.lock")))?;
    if lock.try_lock().is_err() || !archive_path.is_file() {
        return Ok(());
    }
    let Some(destination) = managed_destination() else {
        return Ok(());
    };
    let archive = verified_archive(&archive_path, &version, asset)?;
    install_archive(archive, &destination, InstallMode::Replace)?;
    fs::remove_dir_all(&pending)?;
    Ok(())
}

#[derive(Clone, Copy)]
enum InstallMode {
    Replace,
    AddMissing { legacy_trial: bool },
}

fn install_archive(archive: fs::File, destination: &Path, mode: InstallMode) -> Result<()> {
    let mut archive = zip::ZipArchive::new(archive)?;
    let mut marker = String::new();
    let marker = match archive.by_name(&format!("codecs/{REVISION_FILE}")) {
        Ok(entry) => {
            entry.take(129).read_to_string(&mut marker)?;
            Some(revision(&marker).context("Invalid codec bundle revision")?)
        }
        // The only allowed archive without a marker is the historical bundle
        // authenticated by its pinned digest in the test build.
        Err(zip::result::ZipError::FileNotFound)
            if matches!(mode, InstallMode::AddMissing { legacy_trial: true }) =>
        {
            None
        }
        Err(error) => return Err(error.into()),
    };
    let parent = destination
        .parent()
        .context("Missing codec installation directory")?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let mut modules = Vec::new();
    // Read only exact platform module names. Fully extract and validate before
    // writing anything into the live directory, including on malformed archives.
    for plugin in crate::codec_plugins::PLUGINS {
        let name = module_name(plugin);
        let mut entry = archive.by_name(&format!("codecs/{name}"))?;
        anyhow::ensure!(
            entry.is_file()
                && !entry.is_symlink()
                && (1..=MAX_MODULE_BYTES).contains(&entry.size()),
            "Invalid codec module {name}"
        );
        let expected = entry.size();
        let file = stage.path().join(&name);
        let mut output = fs::File::create_new(&file)?;
        let copied = std::io::copy(&mut entry.by_ref().take(MAX_MODULE_BYTES + 1), &mut output)?;
        anyhow::ensure!(copied == expected, "Unexpected codec module size");
        modules.push((file, name));
    }
    if matches!(mode, InstallMode::AddMissing { .. }) && !destination.exists() {
        if let Some(marker) = marker {
            fs::write(stage.path().join(REVISION_FILE), marker)?;
        }
        match fs::rename(stage.path(), destination) {
            Ok(()) => return Ok(()),
            Err(error) if !destination.exists() => return Err(error.into()),
            Err(_) => {}
        }
    }
    fs::create_dir_all(destination)?;
    let info = destination.symlink_metadata()?;
    anyhow::ensure!(
        info.file_type().is_dir() && !info.file_type().is_symlink(),
        "Invalid codec directory"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        anyhow::ensure!(
            info.file_attributes() & REPARSE_POINT == 0,
            "Invalid codec directory"
        );
    }
    for (file, name) in modules {
        let target = destination.join(name);
        match mode {
            InstallMode::Replace => fs::rename(file, target)?,
            InstallMode::AddMissing { .. } => {
                let mut temp = tempfile::NamedTempFile::new_in(destination)?;
                std::io::copy(&mut fs::File::open(file)?, temp.as_file_mut())?;
                match temp.persist_noclobber(&target) {
                    Ok(_) => {}
                    Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    for plugin in crate::codec_plugins::PLUGINS {
        crate::codec_plugins::plugin_path(parent, plugin.module)?;
    }
    if let InstallMode::Replace = mode
        && let Some(marker) = marker
    {
        let marker_file = stage.path().join(REVISION_FILE);
        fs::write(&marker_file, marker)?;
        fs::rename(marker_file, destination.join(REVISION_FILE))?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_codec_release() -> CodecRelease {
    CodecRelease {
        version: Version::new(0, 9, 0),
        tag: "0.9.0".to_owned(),
        asset: asset_name().unwrap(),
        size: match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => 5_924_785,
            ("macos", "aarch64") => 5_131_010,
            ("macos", "x86_64") => 5_544_778,
            _ => 5_243_126,
        },
        signed: false,
        revision: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_revision_matches_only_the_current_platform_asset() {
        let asset = "ATomImageViewer-codecs-win-x64.zip";
        let revision = "b".repeat(64);
        let notes = format!("<!-- atomviewer-codecs: {asset} {revision} -->\nChanges");
        assert_eq!(release_revision(&notes, asset), Some(revision.as_str()));
        assert!(release_revision(&notes, "ATomImageViewer-codecs-macos-arm64.zip").is_none());
        assert!(
            release_revision(
                "<!-- atomviewer-codecs: ATomImageViewer-codecs-win-x64.zip invalid -->",
                asset
            )
            .is_none()
        );
    }

    #[test]
    fn install_extracts_only_expected_modules_and_records_revision() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("pack.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path)?);
        let options = zip::write::SimpleFileOptions::default();
        for plugin in crate::codec_plugins::PLUGINS {
            archive.start_file(format!("codecs/{}", module_name(plugin)), options)?;
            archive.write_all(plugin.module.as_bytes())?;
        }
        let marker = "a".repeat(64);
        archive.start_file(format!("codecs/{REVISION_FILE}"), options)?;
        archive.write_all(marker.as_bytes())?;
        archive.start_file("unexpected-library", options)?;
        archive.write_all(b"unexpected")?;
        archive.finish()?;

        let destination = temp.path().join("codecs");
        fs::create_dir(&destination)?;
        let first = &crate::codec_plugins::PLUGINS[0];
        fs::write(destination.join(module_name(first)), b"old version")?;
        fs::write(destination.join("custom"), b"user file")?;
        install_archive(fs::File::open(&path)?, &destination, InstallMode::Replace)?;
        assert_eq!(
            read_installed_revision(&destination).as_deref(),
            Some(marker.as_str())
        );
        assert_eq!(
            fs::read(destination.join(module_name(first)))?,
            first.module.as_bytes()
        );
        assert_eq!(fs::read(destination.join("custom"))?, b"user file");
        assert!(!destination.join("unexpected-library").exists());
        Ok(())
    }

    #[test]
    fn adding_codecs_keeps_already_installed_modules() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("pack.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path)?);
        let options = zip::write::SimpleFileOptions::default();
        for plugin in crate::codec_plugins::PLUGINS {
            archive.start_file(format!("codecs/{}", module_name(plugin)), options)?;
            archive.write_all(plugin.module.as_bytes())?;
        }
        let marker = "a".repeat(64);
        archive.start_file(format!("codecs/{REVISION_FILE}"), options)?;
        archive.write_all(marker.as_bytes())?;
        archive.finish()?;

        let destination = temp.path().join("codecs");
        let mode = InstallMode::AddMissing {
            legacy_trial: false,
        };
        let existing = module_name(&crate::codec_plugins::PLUGINS[0]);
        install_archive(fs::File::open(&path)?, &destination, mode)?;
        assert_eq!(
            read_installed_revision(&destination).as_deref(),
            Some(marker.as_str())
        );
        fs::write(destination.join(&existing), b"already loaded")?;
        let missing = &crate::codec_plugins::PLUGINS[1];
        fs::remove_file(destination.join(module_name(missing)))?;
        install_archive(fs::File::open(&path)?, &destination, mode)?;
        assert_eq!(fs::read(destination.join(existing))?, b"already loaded");
        assert_eq!(
            fs::read(destination.join(module_name(missing)))?,
            missing.module.as_bytes()
        );
        Ok(())
    }

    #[test]
    fn incomplete_bundle_does_not_replace_installed_modules() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("pack.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path)?);
        let options = zip::write::SimpleFileOptions::default();
        let first = &crate::codec_plugins::PLUGINS[0];
        let first_name = module_name(first);
        archive.start_file(format!("codecs/{first_name}"), options)?;
        archive.write_all(b"replacement")?;
        archive.start_file(format!("codecs/{REVISION_FILE}"), options)?;
        archive.write_all("a".repeat(64).as_bytes())?;
        archive.finish()?;
        let destination = temp.path().join("codecs");
        fs::create_dir(&destination)?;
        fs::write(destination.join(&first_name), b"original")?;
        assert!(
            install_archive(fs::File::open(&path)?, &destination, InstallMode::Replace).is_err()
        );
        assert_eq!(fs::read(destination.join(first_name))?, b"original");
        assert!(read_installed_revision(&destination).is_none());
        Ok(())
    }
}
