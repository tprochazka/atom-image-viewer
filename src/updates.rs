use std::io::{Read, Write};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use eframe::egui;
use semver::Version;
use serde::Deserialize;

const GITHUB: &str = "https://github.com/tprochazka/atom-image-viewer/releases";
const API: &str = "https://api.github.com/repos/tprochazka/atom-image-viewer/releases";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const CHECK_DELAY: Duration = Duration::from_secs(1);
const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const VERIFYING_PACKAGE: u64 = u64::MAX;
const PREPARING_CODECS: u64 = u64::MAX - 1;

#[path = "updates/codecs.rs"]
mod codecs;
#[cfg(test)]
pub(crate) use codecs::test_codec_release;
pub(crate) use codecs::{CodecRelease, apply_pending_codecs};

#[derive(Clone, Debug)]
pub(crate) struct Release {
    tag: String,
    pub version: Version,
    pub notes: Vec<(Version, String)>,
    asset: &'static str,
    asset_size: u64,
    codecs: Option<CodecRelease>,
    #[cfg(not(target_os = "macos"))]
    signed: bool,
    #[cfg(target_os = "macos")]
    has_appcast: bool,
}

impl Release {
    pub fn package_url(&self) -> String {
        format!("{GITHUB}/download/{}/{}", self.tag, self.asset)
    }

    pub fn release_url(&self) -> String {
        format!("{GITHUB}/tag/{}", self.tag)
    }

    pub fn can_install(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.has_appcast && sparkle().is_ok_and(|(_, helper)| helper.is_file())
        }
        #[cfg(not(target_os = "macos"))]
        {
            #[cfg(windows)]
            if trial_release_pin(&self.version, self.asset).is_some() {
                return true;
            }
            self.signed && publisher_key().is_some() && cfg!(any(windows, target_os = "linux"))
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn signature_url(&self) -> String {
        format!("{}.minisig", self.package_url())
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    state: String,
    size: u64,
}

fn platform_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("ATomImageViewer.exe"),
        ("linux", "x86_64") => Some("ATomImageViewer-linux-amd64.deb"),
        ("macos", "aarch64") => Some("ATomImageViewer-macos-arm64.zip"),
        ("macos", "x86_64") => Some("ATomImageViewer-macos-x64.zip"),
        _ => None,
    }
}

fn eligible_version(release: &GitHubRelease, beta: bool) -> Option<Version> {
    let number = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    let version = Version::parse(number).ok()?;
    // Accept the same version vocabulary as the tagged release workflow.
    let is_beta = version
        .pre
        .as_str()
        .strip_prefix("beta.")
        .is_some_and(|number| {
            !number.starts_with('0') && number.parse::<u64>().is_ok_and(|number| number > 0)
        });
    (!release.draft
        && release.prerelease == is_beta
        && (version.pre.is_empty() || (beta && is_beta))
        && version.build.is_empty())
    .then_some(version)
}

fn select(
    releases: Vec<GitHubRelease>,
    installed: &Version,
    asset: &'static str,
    beta: bool,
) -> Option<Release> {
    let mut candidates: Vec<_> = releases
        .into_iter()
        .filter_map(|release| {
            let version = eligible_version(&release, beta)?;
            (version > *installed).then_some((version, release))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let target_index = candidates.iter().position(|(_, release)| {
        release.assets.iter().any(|entry| {
            entry.name == asset
                && entry.state == "uploaded"
                && (1..=MAX_PACKAGE_BYTES).contains(&entry.size)
        })
    })?;
    let mut published = candidates.into_iter().skip(target_index);
    let (version, target) = published.next()?;
    let asset_size = target
        .assets
        .iter()
        .find(|entry| entry.name == asset && entry.state == "uploaded")
        .map(|entry| entry.size)?;

    let codecs = codecs::release_for(
        &target.tag_name,
        &version,
        &target.assets,
        target.body.as_deref(),
    );
    let mut notes = Vec::new();
    if let Some(body) = target.body {
        notes.push((version.clone(), body));
    }
    let mut previous = version.clone();
    for (number, intermediate) in published {
        if number != previous {
            previous = number.clone();
            if let Some(body) = intermediate.body {
                notes.push((number, body));
            }
        }
    }

    Some(Release {
        tag: target.tag_name,
        version,
        notes,
        asset,
        asset_size,
        codecs,
        #[cfg(not(target_os = "macos"))]
        signed: has_small_asset(&target.assets, &format!("{asset}.minisig"), 8192),
        #[cfg(target_os = "macos")]
        has_appcast: has_small_asset(&target.assets, &format!("{asset}.xml"), 64 * 1024),
    })
}

fn has_small_asset(assets: &[GitHubAsset], name: &str, max_bytes: u64) -> bool {
    assets.iter().any(|entry| {
        entry.name == name && entry.state == "uploaded" && (1..=max_bytes).contains(&entry.size)
    })
}

fn agent(timeout: Duration, redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .max_redirects(redirects)
        .build()
        .into()
}

fn fetch_releases() -> Result<Vec<GitHubRelease>> {
    let client = agent(Duration::from_secs(15), 0);
    let mut releases = Vec::new();
    for page in 1.. {
        let mut response = client
            .get(format!("{API}?per_page=30&page={page}"))
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ATomImageViewer")
            .call()?;
        let has_next = response
            .headers()
            .get("link")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|links| {
                links
                    .split(',')
                    .any(|link| link.trim_end().ends_with("rel=\"next\""))
            });
        let json = response
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_string()?;
        releases.extend(serde_json::from_str::<Vec<GitHubRelease>>(&json)?);
        if !has_next {
            break;
        }
    }
    Ok(releases)
}

fn fetch(beta: bool) -> CheckResult {
    let Some(asset) = platform_asset() else {
        return Ok((None, None));
    };
    let installed = Version::parse(env!("ATOM_BUILD_VERSION"))?;
    let releases = fetch_releases()?;
    let codec = releases
        .iter()
        .filter_map(|release| {
            let version = eligible_version(release, beta)?;
            codecs::release_for(
                &release.tag_name,
                &version,
                &release.assets,
                release.body.as_deref(),
            )
        })
        .max_by(|a, b| a.version.cmp(&b.version));
    Ok((select(releases, &installed, asset, beta), codec))
}

fn publisher_key() -> Option<minisign_verify::PublicKey> {
    minisign_verify::PublicKey::from_base64(option_env!("ATOM_UPDATE_PUBLIC_KEY")?.trim()).ok()
}

fn trial_release_pin(version: &Version, asset: &str) -> Option<&'static str> {
    // The local demo uses a known historical release. Normal builds can only
    // install packages verified with the embedded publisher key.
    if env!("ATOM_BUILD_VERSION") != "0.8.99" || *version != Version::new(0, 9, 0) {
        return None;
    }
    match asset {
        #[cfg(windows)]
        "ATomImageViewer.exe" => option_env!("ATOM_UPDATE_TRIAL_090_SHA256"),
        asset if codecs::asset_name() == Some(asset) => option_env!("ATOM_CODEC_TRIAL_090_SHA256"),
        _ => None,
    }
    .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct Package {
    pub directory: tempfile::TempDir,
    pub path: std::path::PathBuf,
    #[cfg(windows)]
    pub version: Version,
}

fn verify_package(
    path: &std::path::Path,
    file: &std::fs::File,
    version: &Version,
    asset: &str,
) -> Result<()> {
    if let Some(expected) = trial_release_pin(version, asset) {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        let mut file = file.take(MAX_PACKAGE_BYTES + 1);
        let mut buffer = [0; 32 * 1024];
        let mut size = 0;
        while let count @ 1.. = file.read(&mut buffer)? {
            size += count as u64;
            digest.update(&buffer[..count]);
        }
        let matches = digest
            .finalize()
            .iter()
            .zip(expected.as_bytes().as_chunks::<2>().0)
            .all(|(byte, text)| {
                std::str::from_utf8(text)
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    == Some(*byte)
            });
        if size > MAX_PACKAGE_BYTES || !matches {
            bail!("The trial package does not match the pinned release");
        }
        return Ok(());
    }

    let key = publisher_key().context("No update signing key is configured")?;
    let signature_file = std::fs::File::open(path.with_file_name(format!("{asset}.minisig")))?;
    let mut signature = String::new();
    signature_file.take(8193).read_to_string(&mut signature)?;
    if signature.len() > 8192 {
        bail!("The update signature exceeds the size limit");
    }
    let signature = minisign_verify::Signature::decode(&signature)?;
    // Bind signed bytes to their release and platform.
    if signature.trusted_comment() != format!("version={version} asset={asset}") {
        bail!("The signature identifies a different release or package");
    }
    let mut verifier = key.verify_stream(&signature)?;
    let mut file = file.take(MAX_PACKAGE_BYTES + 1);
    let mut buffer = [0; 32 * 1024];
    let mut total = 0;
    while let count @ 1.. = file.read(&mut buffer)? {
        total += count as u64;
        if total > MAX_PACKAGE_BYTES {
            bail!("The update package exceeds the size limit");
        }
        verifier.update(&buffer[..count]);
    }
    verifier.finalize()?;
    Ok(())
}

#[cfg(windows)]
pub(crate) fn verify_windows_package(
    path: &std::path::Path,
    file: &std::fs::File,
    version: &Version,
) -> Result<()> {
    verify_package(path, file, version, "ATomImageViewer.exe")
}

#[cfg(not(target_os = "macos"))]
fn download(release: Release, publish: impl FnMut(u64)) -> Result<Package> {
    let client = agent(Duration::from_secs(180), 4);
    let directory = tempfile::Builder::new()
        .prefix("atomviewer-update-")
        .tempdir()?;
    if release.signed {
        let mut response = client.get(release.signature_url()).call()?;
        let signature = response
            .body_mut()
            .with_config()
            .limit(8192)
            .read_to_string()?;
        std::fs::write(
            directory.path().join(format!("{}.minisig", release.asset)),
            signature,
        )?;
    }

    let path = directory.path().join(release.asset);
    let mut file = std::fs::File::create_new(&path)?;
    let mut response = client.get(release.package_url()).call()?;
    let mut publish = publish;
    let received = copy_package(
        &mut response.body_mut().as_reader().take(MAX_PACKAGE_BYTES + 1),
        &mut file,
        &mut publish,
    )?;
    publish(VERIFYING_PACKAGE);
    (|| -> Result<()> {
        anyhow::ensure!(
            received == release.asset_size,
            "The update package size differs from the release"
        );
        file.sync_all()?;
        drop(file);
        verify_package(
            &path,
            &std::fs::File::open(&path)?,
            &release.version,
            release.asset,
        )
    })()
    .context(TransferFailure::Verification)?;
    Ok(Package {
        directory,
        path,
        #[cfg(windows)]
        version: release.version,
    })
}

fn copy_package(
    reader: &mut impl Read,
    file: &mut impl Write,
    mut publish: impl FnMut(u64),
) -> Result<u64> {
    let mut buffer = [0; 32 * 1024];
    let mut total = 0;
    while let count @ 1.. = reader.read(&mut buffer)? {
        total += count as u64;
        if total > MAX_PACKAGE_BYTES {
            bail!("The update package exceeds the download size limit");
        }
        file.write_all(&buffer[..count])?;
        publish(total);
    }
    Ok(total)
}

#[derive(Clone, Copy)]
pub(crate) enum DownloadProgress {
    Receiving(f64),
    Verifying,
    PreparingCodecs,
    #[cfg(target_os = "macos")]
    Working,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransferFailure {
    Download,
    Verification,
    Installation,
}

impl std::fmt::Display for TransferFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl TransferFailure {
    fn from_error(error: &anyhow::Error, progress: DownloadProgress) -> Self {
        error
            .downcast_ref::<Self>()
            .copied()
            .unwrap_or_else(|| progress.into())
    }
}

impl From<DownloadProgress> for TransferFailure {
    fn from(progress: DownloadProgress) -> Self {
        match progress {
            DownloadProgress::Receiving(_) => Self::Download,
            DownloadProgress::Verifying => Self::Verification,
            DownloadProgress::PreparingCodecs => Self::Installation,
            #[cfg(target_os = "macos")]
            DownloadProgress::Working => Self::Installation,
        }
    }
}

struct PendingDownload<T> {
    receiver: mpsc::Receiver<Result<T>>,
    received: Arc<AtomicU64>,
    expected: Arc<AtomicU64>,
}

impl<T> PendingDownload<T> {
    fn progress(&self) -> DownloadProgress {
        let received = self.received.load(Ordering::Acquire);
        if received == VERIFYING_PACKAGE {
            DownloadProgress::Verifying
        } else if received == PREPARING_CODECS {
            DownloadProgress::PreparingCodecs
        } else {
            // Sparkle owns the download on macOS and shows its native progress.
            #[cfg(target_os = "macos")]
            if received == 0 {
                return DownloadProgress::Working;
            }
            DownloadProgress::Receiving(
                (received as f64 / self.expected.load(Ordering::Relaxed).max(1) as f64).min(1.0),
            )
        }
    }
}

type CheckResult = Result<(Option<Release>, Option<CodecRelease>)>;

#[cfg(not(target_os = "macos"))]
type DownloadedUpdate = Package;
#[cfg(target_os = "macos")]
type DownloadedUpdate = ();
type DownloadResult = Result<DownloadedUpdate>;

#[cfg(target_os = "macos")]
fn sparkle() -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let exe = std::env::current_exe()?;
    let contents = exe
        .parent()
        .and_then(std::path::Path::parent)
        .context("Viewer is not inside a macOS application bundle")?;
    let bundle = contents
        .parent()
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .context("Viewer is not inside a macOS application bundle")?;
    Ok((
        bundle.to_owned(),
        contents.join("Helpers/AtomViewerUpdate.app/Contents/MacOS/sparkle"),
    ))
}

#[cfg(target_os = "macos")]
fn download(release: Release, _publish: impl FnMut(u64)) -> Result<()> {
    let (bundle, helper) = sparkle()?;
    // The app checks GitHub itself. On confirmation, Sparkle gets the appcast
    // for the exact release and architecture the user just selected.
    let status = std::process::Command::new(helper)
        .arg(&bundle)
        .args([
            "--check-immediately",
            "--allow-major-upgrades",
            "--interactive",
        ])
        .arg("--user-agent-name")
        .arg(&crate::identity::app().display_name)
        .arg("--feed-url")
        .arg(format!("{}.xml", release.package_url()))
        .status()?;
    if !status.success() {
        bail!("Sparkle returned {status}");
    }
    Ok(())
}

pub(crate) struct Updates {
    next_check: Instant,
    pending: Option<(bool, mpsc::Receiver<CheckResult>)>,
    pending_download: Option<PendingDownload<DownloadedUpdate>>,
    codec_download: Option<(Version, PendingDownload<()>)>,
    codec_failure: Option<(Version, TransferFailure)>,
    pub download_failure: Option<TransferFailure>,
    codecs_installed: bool,
    channel: Option<bool>,
    pub release: Option<Release>,
    pub codec_release: Option<CodecRelease>,
    pub check_failed: bool,
    pub completed_check: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            next_check: Instant::now() + CHECK_DELAY,
            pending: None,
            pending_download: None,
            codec_download: None,
            codec_failure: None,
            download_failure: None,
            codecs_installed: false,
            channel: None,
            release: None,
            codec_release: None,
            check_failed: false,
            completed_check: false,
        }
    }
}

impl Updates {
    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }

    pub fn downloading(&self) -> bool {
        self.pending_download.is_some()
    }

    pub fn download_progress(&self) -> Option<DownloadProgress> {
        self.pending_download
            .as_ref()
            .map(PendingDownload::progress)
    }

    pub fn codec_download_progress(&self) -> Option<DownloadProgress> {
        self.codec_download
            .as_ref()
            .map(|(_, task)| task.progress())
    }

    pub fn codec_failure(&self, version: &Version) -> Option<TransferFailure> {
        self.codec_failure
            .as_ref()
            .and_then(|(failed_version, phase)| (failed_version == version).then_some(*phase))
    }

    pub fn take_codecs_installed(&mut self) -> bool {
        std::mem::take(&mut self.codecs_installed)
    }

    pub fn start_codec_download(&mut self, ctx: &egui::Context, release: CodecRelease) {
        if self.codec_download.is_some() {
            return;
        }
        let (send, receiver) = mpsc::channel();
        let received = Arc::new(AtomicU64::new(0));
        self.codec_failure = None;
        self.codec_download = Some((
            release.version.clone(),
            PendingDownload {
                receiver,
                received: received.clone(),
                expected: Arc::new(AtomicU64::new(release.size)),
            },
        ));
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("codec-download".into())
            .spawn(move || {
                let mut last_repaint = Instant::now();
                let result = codecs::download_and_install(&release, |bytes| {
                    received.store(bytes, Ordering::Relaxed);
                    if matches!(bytes, VERIFYING_PACKAGE | PREPARING_CODECS)
                        || last_repaint.elapsed() >= Duration::from_millis(50)
                    {
                        last_repaint = Instant::now();
                        ctx.request_repaint();
                    }
                });
                let _ = send.send(result);
                ctx.request_repaint();
            });
    }

    pub fn check(&mut self, ctx: &egui::Context, beta: bool) {
        if self.checking() {
            return;
        }
        self.channel = Some(beta);
        self.check_failed = false;
        self.completed_check = false;
        self.next_check = Instant::now() + CHECK_INTERVAL;
        let (send, receive) = mpsc::channel();
        self.pending = Some((beta, receive));
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let _ = send.send(fetch(beta));
                ctx.request_repaint();
            });
    }

    pub fn start_download(&mut self, ctx: &egui::Context, release: Release) {
        if self.downloading() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let received = Arc::new(AtomicU64::new(0));
        let expected = Arc::new(AtomicU64::new(release.asset_size));
        self.pending_download = Some(PendingDownload {
            receiver: receive,
            received: received.clone(),
            expected: expected.clone(),
        });
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let mut last_repaint = Instant::now();
                let mut publish = |bytes| {
                    received.store(bytes, Ordering::Release);
                    if bytes == VERIFYING_PACKAGE
                        || last_repaint.elapsed() >= Duration::from_millis(50)
                    {
                        last_repaint = Instant::now();
                        ctx.request_repaint();
                    }
                };
                let codecs = release.codecs.clone().and_then(|codecs| {
                    let pending = codecs::pending_update(&codecs)?;
                    Some((codecs, pending))
                });
                #[cfg(not(target_os = "macos"))]
                let app_size = release.asset_size;
                // Sparkle reports the application download separately on macOS.
                #[cfg(target_os = "macos")]
                let app_size = 0;
                let codec_size = codecs.as_ref().map_or(0, |(codecs, _)| codecs.size);
                expected.store(app_size + codec_size, Ordering::Relaxed);

                #[cfg(target_os = "macos")]
                if let Some((codecs, pending)) = &codecs {
                    queue_codec_update(codecs, pending, &mut publish);
                    publish(0);
                    ctx.request_repaint();
                }
                let result = download(release, |bytes| {
                    // Verification between the two downloads leaves the bar at
                    // the last byte received. Only the final phase fills it.
                    if bytes != VERIFYING_PACKAGE || codec_size == 0 {
                        publish(bytes);
                    }
                });
                #[cfg(not(target_os = "macos"))]
                if result.is_ok()
                    && let Some((codecs, pending)) = &codecs
                {
                    queue_codec_update(codecs, pending, |bytes| {
                        publish(if bytes == VERIFYING_PACKAGE {
                            bytes
                        } else {
                            app_size + bytes
                        });
                    });
                }
                let _ = send.send(result);
                ctx.request_repaint();
            });
    }

    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        automatic: bool,
        beta: bool,
    ) -> Option<DownloadResult> {
        let now = Instant::now();
        if self.channel.is_some_and(|channel| channel != beta) {
            self.channel = Some(beta);
            self.release = None;
            self.codec_release = None;
            self.completed_check = false;
            self.next_check = now;
        }
        if let Some((channel, receiver)) = &self.pending
            && let Some(result) = receive(receiver)
        {
            if *channel == beta {
                self.completed_check = true;
                self.check_failed = result.is_err();
                if let Ok((release, codec_release)) = result {
                    self.release = release;
                    self.codec_release = codec_release;
                }
            }
            self.pending = None;
        }
        if automatic && !self.checking() && !cfg!(test) {
            if now >= self.next_check {
                self.check(ctx, beta);
            } else {
                ctx.request_repaint_after(self.next_check - now);
            }
        }
        if let Some((version, task)) = &self.codec_download
            && let Some(result) = receive(&task.receiver)
        {
            if let Err(error) = &result {
                crate::support_log::record(crate::support_log::Level::Warn, "Updates", || {
                    format!("Codec pack download: {error:#}")
                });
            }
            self.codecs_installed = result.is_ok();
            self.codec_failure = result
                .err()
                .map(|_| (version.clone(), task.progress().into()));
            self.codec_download = None;
        }
        let package = self
            .pending_download
            .as_ref()
            .and_then(|task| receive(&task.receiver).map(|result| (result, task.progress())));
        if let Some((result, progress)) = package {
            self.pending_download = None;
            self.download_failure = result
                .as_ref()
                .err()
                .map(|error| TransferFailure::from_error(error, progress));
            return Some(result);
        }
        None
    }
}

fn queue_codec_update(release: &CodecRelease, pending: &std::path::Path, publish: impl FnMut(u64)) {
    if let Err(error) = codecs::queue_update(release, pending, publish) {
        crate::support_log::record(crate::support_log::Level::Warn, "Updates", || {
            format!("Codec pack update: {error:#}")
        });
    }
}

fn receive<T>(receiver: &mpsc::Receiver<Result<T>>) -> Option<Result<T>> {
    match receiver.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some(Err(anyhow::anyhow!("Update task ended early")))
        }
    }
}

#[cfg(test)]
pub(crate) fn test_release() -> Release {
    select(
        vec![
            serde_json::from_value(serde_json::json!({
                "tag_name": "1.0.0",
                "body": "## What is new\n\n- **An update** is available.",
                "draft": false,
                "prerelease": false,
                "assets": [{ "name": "ATomImageViewer.exe", "state": "uploaded", "size": 1 }]
            }))
            .unwrap(),
        ],
        &Version::new(0, 9, 0),
        "ATomImageViewer.exe",
        false,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(tag: &str, prerelease: bool, asset: &str, draft: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.into(),
            body: Some("Changelog".into()),
            draft,
            prerelease,
            assets: vec![GitHubAsset {
                name: asset.into(),
                state: "uploaded".into(),
                size: 100,
            }],
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn download_meter_counts_written_bytes_and_separates_verification() {
        let input = vec![0x42; 80_000];
        let (sender, receiver) = mpsc::channel();
        let meter = PendingDownload::<()> {
            receiver,
            received: Arc::new(AtomicU64::new(0)),
            expected: Arc::new(AtomicU64::new(input.len() as u64)),
        };
        let mut copy = Vec::new();
        let mut fractions = Vec::new();
        copy_package(&mut input.as_slice(), &mut copy, |bytes| {
            meter.received.store(bytes, Ordering::Relaxed);
            if let DownloadProgress::Receiving(fraction) = meter.progress() {
                fractions.push(fraction);
            }
        })
        .unwrap();
        drop(sender);

        assert_eq!(copy, input);
        assert!(
            fractions
                .first()
                .is_some_and(|first| (0.0..1.0).contains(first))
        );
        assert!(fractions.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(fractions.last(), Some(&1.0));
        meter.received.store(VERIFYING_PACKAGE, Ordering::Relaxed);
        assert!(matches!(meter.progress(), DownloadProgress::Verifying));
    }

    #[test]
    fn verification_failure_stays_distinct_while_more_bytes_are_expected() {
        let error = anyhow::anyhow!("invalid package").context(TransferFailure::Verification);
        assert_eq!(
            TransferFailure::from_error(&error, DownloadProgress::Receiving(0.75)),
            TransferFailure::Verification,
        );
        let error = anyhow::anyhow!("download interrupted");
        assert_eq!(
            TransferFailure::from_error(&error, DownloadProgress::Receiving(0.75)),
            TransferFailure::Download,
        );
    }

    #[test]
    fn download_meter_reserves_codec_bytes_until_both_transfers_finish() {
        let (_sender, receiver) = mpsc::channel();
        let meter = PendingDownload::<()> {
            receiver,
            received: Arc::new(AtomicU64::new(0)),
            expected: Arc::new(AtomicU64::new(150_000_000)),
        };
        // Before Sparkle starts reporting, macOS shows a working state.
        #[cfg(target_os = "macos")]
        assert!(matches!(meter.progress(), DownloadProgress::Working));
        #[cfg(not(target_os = "macos"))]
        assert!(matches!(meter.progress(), DownloadProgress::Receiving(0.0)));

        for (bytes, percent) in [
            (100_000_000, 66),
            (125_000_000, 83),
            (149_999_999, 99),
            (150_000_000, 100),
        ] {
            meter.received.store(bytes, Ordering::Relaxed);
            let DownloadProgress::Receiving(fraction) = meter.progress() else {
                panic!("expected byte progress");
            };
            assert_eq!((fraction * 100.0).floor() as u32, percent);
        }
    }

    #[test]
    fn release_selection_respects_version_channel_and_platform() {
        let releases = || {
            vec![
                candidate("v0.9.2-beta.10", true, "ATomImageViewer.exe", false),
                candidate("0.9.3", false, "ATomImageViewer-macos-arm64.zip", false),
                candidate("0.9.1", false, "ATomImageViewer.exe", false),
                candidate("0.9.2-beta.2", true, "ATomImageViewer.exe", false),
                candidate("0.10.0", false, "ATomImageViewer.exe", true),
                candidate("0.9.2-dev", true, "ATomImageViewer.exe", false),
                candidate("0.9.9-beta.1", false, "ATomImageViewer.exe", false),
                candidate("0.9.9+build.2", false, "ATomImageViewer.exe", false),
            ]
        };
        let installed = Version::new(0, 9, 0);
        let asset = "ATomImageViewer.exe";
        assert_eq!(
            select(releases(), &installed, asset, false).unwrap().tag,
            "0.9.1"
        );
        let beta = select(releases(), &installed, asset, true).unwrap();
        assert_eq!(beta.tag, "v0.9.2-beta.10");
        assert_eq!(
            beta.notes
                .iter()
                .map(|(version, _)| version.to_string())
                .collect::<Vec<_>>(),
            ["0.9.2-beta.10", "0.9.2-beta.2", "0.9.1"],
        );
        let stable = select(releases(), &installed, asset, false).unwrap();
        assert_eq!(
            stable
                .notes
                .iter()
                .map(|(version, _)| version.to_string())
                .collect::<Vec<_>>(),
            ["0.9.1"],
        );
        assert_eq!(
            beta.package_url(),
            format!("{GITHUB}/download/v0.9.2-beta.10/{asset}")
        );
        assert!(select(releases(), &Version::new(0, 9, 2), asset, true).is_none());
    }
}
