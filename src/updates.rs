#[cfg(not(target_os = "macos"))]
use std::io::{Read, Write};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use eframe::egui;
use semver::Version;
use serde::Deserialize;

const GITHUB: &str = "https://github.com/tprochazka/atom-image-viewer/releases";
const API: &str = "https://api.github.com/repos/tprochazka/atom-image-viewer/releases";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const CHECK_DELAY: Duration = Duration::from_secs(10);
const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct Release {
    tag: String,
    pub version: Version,
    pub notes: String,
    asset: &'static str,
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

fn select(
    releases: Vec<GitHubRelease>,
    installed: &Version,
    asset: &'static str,
    beta: bool,
) -> Option<Release> {
    releases
        .into_iter()
        .filter_map(|release| {
            let number = release
                .tag_name
                .strip_prefix('v')
                .unwrap_or(&release.tag_name);
            let version = Version::parse(number).ok()?;
            // Accept the same version vocabulary as the tagged release workflow.
            let beta_number = version.pre.as_str().strip_prefix("beta.");
            let is_beta = beta_number.is_some_and(|number| {
                number.parse::<u64>().is_ok_and(|number| number > 0) && number.as_bytes()[0] != b'0'
            });
            if release.draft
                || release.prerelease != is_beta
                || (!version.pre.is_empty() && (!beta || !is_beta))
                || !version.build.is_empty()
                || version <= *installed
                || !release.assets.iter().any(|entry| {
                    entry.name == asset
                        && entry.state == "uploaded"
                        && (1..=MAX_PACKAGE_BYTES).contains(&entry.size)
                })
            {
                return None;
            }

            #[cfg(not(target_os = "macos"))]
            let signed = release.assets.iter().any(|entry| {
                entry.name == format!("{asset}.minisig")
                    && entry.state == "uploaded"
                    && (1..=8192).contains(&entry.size)
            });
            Some(Release {
                tag: release.tag_name,
                version,
                notes: release.body.unwrap_or_default(),
                asset,
                #[cfg(not(target_os = "macos"))]
                signed,
                #[cfg(target_os = "macos")]
                has_appcast: release.assets.iter().any(|entry| {
                    entry.name == format!("{asset}.xml")
                        && entry.state == "uploaded"
                        && (1..=64 * 1024).contains(&entry.size)
                }),
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version))
}

fn agent(timeout: Duration, redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .max_redirects(redirects)
        .build()
        .into()
}

fn fetch(beta: bool) -> Result<Option<Release>> {
    let Some(asset) = platform_asset() else {
        return Ok(None);
    };
    let installed = Version::parse(env!("ATOM_BUILD_VERSION"))?;
    let client = agent(Duration::from_secs(15), 0);
    let endpoint = if beta {
        format!("{API}?per_page=30")
    } else {
        format!("{API}/latest")
    };
    let response = client
        .get(endpoint)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "ATomImageViewer")
        .call();
    let mut response = match response {
        Err(ureq::Error::StatusCode(404)) if !beta => return Ok(None),
        response => response?,
    };
    let json = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_string()?;
    let releases = if beta {
        serde_json::from_str(&json)?
    } else {
        vec![serde_json::from_str(&json)?]
    };
    Ok(select(releases, &installed, asset, beta))
}

#[cfg(not(target_os = "macos"))]
fn publisher_key() -> Option<minisign_verify::PublicKey> {
    minisign_verify::PublicKey::from_base64(option_env!("ATOM_UPDATE_PUBLIC_KEY")?.trim()).ok()
}

#[cfg(not(target_os = "macos"))]
fn validate_signature(signature: &minisign_verify::Signature, release: &Release) -> Result<()> {
    // Bind signed bytes to their release and platform so a valid signature for
    // an older build or another artifact cannot authorize this update.
    let expected = format!("version={} asset={}", release.version, release.asset);
    if signature.trusted_comment() != expected {
        bail!("The signature identifies a different release or package");
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct Package {
    pub directory: tempfile::TempDir,
    pub path: std::path::PathBuf,
    #[cfg(windows)]
    signature: minisign_verify::Signature,
}

#[cfg(windows)]
impl Package {
    pub fn reverify(&self, file: &std::fs::File) -> Result<()> {
        let key = publisher_key().context("No update signing key is configured")?;
        let mut verifier = key.verify_stream(&self.signature)?;
        let mut file = file.take(MAX_PACKAGE_BYTES + 1);
        let mut buffer = [0; 32 * 1024];
        while let count @ 1.. = file.read(&mut buffer)? {
            verifier.update(&buffer[..count]);
        }
        verifier.finalize()?;
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
fn download(release: Release) -> Result<Package> {
    let key = publisher_key().context("No update signing key is configured")?;
    let client = agent(Duration::from_secs(180), 4);
    let mut response = client.get(release.signature_url()).call()?;
    let signature = response
        .body_mut()
        .with_config()
        .limit(8192)
        .read_to_string()?;
    let signature = minisign_verify::Signature::decode(&signature)?;
    validate_signature(&signature, &release)?;
    let mut verifier = key.verify_stream(&signature)?;

    let directory = tempfile::Builder::new()
        .prefix("atomviewer-update-")
        .tempdir()?;
    let path = directory.path().join(release.asset);
    let mut file = std::fs::File::create_new(&path)?;
    let mut response = client.get(release.package_url()).call()?;
    let mut reader = response.body_mut().as_reader().take(MAX_PACKAGE_BYTES + 1);
    let mut buffer = [0; 32 * 1024];
    let mut total = 0;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > MAX_PACKAGE_BYTES {
            bail!("The update package exceeds the download size limit");
        }
        verifier.update(&buffer[..count]);
        file.write_all(&buffer[..count])?;
    }
    verifier.finalize()?;
    file.sync_all()?;

    Ok(Package {
        directory,
        path,
        #[cfg(windows)]
        signature,
    })
}

pub(crate) type CheckResult = Result<Option<Release>>;

#[cfg(not(target_os = "macos"))]
pub(crate) type DownloadResult = Result<Package>;
#[cfg(target_os = "macos")]
pub(crate) type DownloadResult = Result<()>;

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
fn download(release: Release) -> Result<()> {
    let (bundle, helper) = sparkle()?;
    // The app checks GitHub itself. On confirmation, Sparkle gets the appcast
    // for the exact release and architecture the user just selected.
    let status = std::process::Command::new(helper)
        .arg(&bundle)
        .args([
            "--check-immediately",
            "--allow-major-upgrades",
            "--defer-install",
            "--interactive",
        ])
        .arg("--user-agent-name")
        .arg("ATomImageViewer")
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
    pending_download: Option<mpsc::Receiver<DownloadResult>>,
    channel: Option<bool>,
    pub release: Option<Release>,
    pub check_failed: bool,
    pub completed_check: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            next_check: Instant::now() + CHECK_DELAY,
            pending: None,
            pending_download: None,
            channel: None,
            release: None,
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
        self.pending_download = Some(receive);
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let _ = send.send(download(release));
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
            self.completed_check = false;
            self.next_check = now;
        }
        if let Some((channel, receiver)) = &self.pending
            && let Some(result) = receive(receiver)
        {
            if *channel == beta {
                self.completed_check = true;
                self.check_failed = result.is_err();
                if let Ok(release) = result {
                    self.release = release;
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
        let package = self.pending_download.as_ref().and_then(receive);
        if package.is_some() {
            self.pending_download = None;
        }
        package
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
            beta.package_url(),
            format!("{GITHUB}/download/v0.9.2-beta.10/{asset}")
        );
        assert!(select(releases(), &Version::new(0, 9, 2), asset, true).is_none());
    }
}
