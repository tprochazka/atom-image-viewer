//! Bounded, metadata-only preparation of an explicit gallery target.
use crate::{crop::SourceIdentity, gallery::photo_actions::PhotoAction, privacy};
use eframe::egui;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{
    Arc, Condvar, Mutex, RwLock,
    atomic::{AtomicU64, Ordering},
};

pub(super) struct PreparedTarget {
    pub action: PhotoAction,
    pub identity: SourceIdentity,
    pub crop_supported: bool,
    pub rotate_supported: bool,
    pub rotation: Option<RotationMetadata>,
    pub proof: privacy::Authorization,
}

pub(super) struct RotationMetadata {
    pub original: [u32; 2],
    pub orientation: u8,
    pub applied_crop: Option<crate::crop::Bounds>,
}

#[derive(Default)]
struct LaneState {
    pending: Option<(u64, PhotoAction)>,
    closed: bool,
}
struct Lane {
    state: Mutex<LaneState>,
    wake: Condvar,
}
type PreparedSlot = Arc<Mutex<Option<(u64, Option<PreparedTarget>)>>>;

pub(super) struct PrepareWorker {
    lanes: [Option<Arc<Lane>>; 27],
    result: PreparedSlot,
    latest: Arc<AtomicU64>,
    ctx: egui::Context,
    policy: Arc<RwLock<privacy::PrivacySnapshot>>,
}

impl PrepareWorker {
    pub fn new(ctx: egui::Context, policy: Arc<RwLock<privacy::PrivacySnapshot>>) -> Self {
        Self {
            lanes: std::array::from_fn(|_| None),
            result: Arc::new(Mutex::new(None)),
            latest: Arc::new(AtomicU64::new(0)),
            ctx,
            policy,
        }
    }

    pub fn request(&mut self, action: PhotoAction) -> bool {
        let token = self.latest.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let index = lane_index(&action.item.path);
        let latest = Arc::clone(&self.latest);
        let results = Arc::clone(&self.result);
        let policy = Arc::clone(&self.policy);
        let ctx = self.ctx.clone();
        let lane = self.lanes[index].get_or_insert_with(|| {
            let lane = Arc::new(Lane {
                state: Mutex::new(LaneState::default()),
                wake: Condvar::new(),
            });
            let worker = Arc::clone(&lane);
            std::thread::Builder::new()
                .name(format!("gallery-target-{index}"))
                .spawn(move || {
                    loop {
                        let request = {
                            let Ok(mut state) = worker.state.lock() else {
                                break;
                            };
                            while state.pending.is_none() && !state.closed {
                                let Ok(next) = worker.wake.wait(state) else {
                                    return;
                                };
                                state = next;
                            }
                            if state.closed {
                                break;
                            }
                            state.pending.take().unwrap()
                        };
                        let (token, action) = request;
                        if token != latest.load(Ordering::Acquire) {
                            continue;
                        }
                        let prepared = prepare(action, &policy);
                        if token != latest.load(Ordering::Acquire) {
                            continue;
                        }
                        if let Ok(mut slot) = results.lock()
                            && token == latest.load(Ordering::Acquire)
                        {
                            *slot = Some((token, prepared));
                            ctx.request_repaint();
                        }
                    }
                })
                .expect("gallery target metadata worker");
            lane
        });
        if let Ok(mut state) = lane.state.lock() {
            state.pending = Some((token, action));
            lane.wake.notify_one();
            true
        } else {
            false
        }
    }

    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::AcqRel);
    }
    pub fn try_recv(&self) -> Option<Option<PreparedTarget>> {
        let (token, result) = self.result.lock().ok()?.take()?;
        (token == self.latest.load(Ordering::Acquire)).then_some(result)
    }
}
impl Drop for PrepareWorker {
    fn drop(&mut self) {
        self.cancel();
        for lane in self.lanes.iter().flatten() {
            if let Ok(mut state) = lane.state.lock() {
                state.closed = true;
                state.pending = None;
                lane.wake.notify_one();
            }
        }
    }
}
fn lane_index(path: &std::path::Path) -> usize {
    let text = path.as_os_str().to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        usize::from(bytes[0].to_ascii_uppercase() - b'A')
    } else {
        26
    }
}

fn prepare(
    action: PhotoAction,
    policy: &RwLock<privacy::PrivacySnapshot>,
) -> Option<PreparedTarget> {
    let path = &action.item.path;
    let snapshot = policy.read().ok()?.clone();
    let proof = privacy::authorize_worker(policy, path)?;
    let identity = crate::crop::source_identity(path).ok()?;
    let mut file = std::fs::File::open(path).ok()?;
    if SourceIdentity::from_metadata(&file.metadata().ok()?) != identity {
        return None;
    }
    let mut signature = [0u8; 3];
    let jpeg = file.read_exact(&mut signature).is_ok() && signature == [0xff, 0xd8, 0xff];
    file.seek(SeekFrom::Start(0)).ok()?;
    let crop_supported = crate::crop_edits::is_supported_static_reader(&mut file).unwrap_or(false);
    let rotate_supported = jpeg
        && path.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("jpg")
                || extension.eq_ignore_ascii_case("jpeg")
                || extension.eq_ignore_ascii_case("jpe")
        });
    let rotation = if rotate_supported
        && matches!(
            action.kind,
            crate::gallery::photo_actions::ActionKind::RotateClockwise
                | crate::gallery::photo_actions::ActionKind::RotateCounterclockwise
        ) {
        use image::ImageDecoder;
        let reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        let orientation = decoder.orientation().ok()?.to_exif();
        let original = if (5..=8).contains(&orientation) {
            [height, width]
        } else {
            [width, height]
        };
        let applied_crop =
            crate::crop_edits::load(path, &identity, original, orientation, policy).ok()?;
        Some(RotationMetadata {
            original,
            orientation,
            applied_crop,
        })
    } else {
        None
    };
    if SourceIdentity::from_metadata(&file.metadata().ok()?) != identity
        || crate::crop::source_identity(path).ok()? != identity
        || !policy
            .read()
            .is_ok_and(|current| privacy::same_policy(&snapshot, &current))
    {
        return None;
    }
    Some(PreparedTarget {
        action,
        identity,
        crop_supported,
        rotate_supported,
        rotation,
        proof,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::gallery::{self, photo_actions::ActionKind};
    use std::path::PathBuf;

    fn action(path: PathBuf) -> PhotoAction {
        PhotoAction {
            item: gallery::Item {
                index: 1,
                path,
                root: None,
                source_position: 1,
                playback: None,
            },
            kind: ActionKind::Probe,
            context: gallery::Context::Folder,
            generation: 7,
            origin: gallery::photo_actions::Origin::Grid,
        }
    }
    fn policy() -> RwLock<privacy::PrivacySnapshot> {
        RwLock::new(privacy::PrivacySnapshot {
            epoch: 1,
            folders: vec![],
            unlocked: true,
        })
    }
    #[test]
    fn header_probe_checks_content_and_privacy_proof_expires() {
        let dir = tempfile::tempdir().unwrap();
        let jpeg = dir.path().join("fake.gif");
        let gif = dir.path().join("fake.jpg");
        std::fs::write(&jpeg, [0xff, 0xd8, 0xff, 0, 0, 0, 0, 0]).unwrap();
        std::fs::write(&gif, b"GIF89a00").unwrap();
        let policy = policy();
        let jpg_result = prepare(action(jpeg.clone()), &policy).unwrap();
        assert!(jpg_result.crop_supported);
        assert!(!prepare(action(gif), &policy).unwrap().crop_supported);
        assert!(privacy::accept_authorized(
            &policy,
            &jpg_result.proof,
            &jpeg
        ));
        policy.write().unwrap().epoch += 1;
        assert!(!privacy::accept_authorized(
            &policy,
            &jpg_result.proof,
            &jpeg
        ));
    }

    #[test]
    fn capability_probe_distinguishes_static_png_and_real_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("photo.png");
        let jpeg = dir.path().join("photo.jpg");
        let disguised = dir.path().join("photo.png.jpg.gif");
        let mut header = vec![137, 80, 78, 71, 13, 10, 26, 10];
        header.extend_from_slice(&0u32.to_be_bytes());
        header.extend_from_slice(b"IDAT");
        std::fs::write(&png, header).unwrap();
        std::fs::write(&jpeg, [0xff, 0xd8, 0xff, 0, 0, 0, 0, 0]).unwrap();
        std::fs::write(&disguised, [0xff, 0xd8, 0xff, 0, 0, 0, 0, 0]).unwrap();
        let png = prepare(action(png), &policy()).unwrap();
        assert!(png.crop_supported && !png.rotate_supported);
        let jpeg = prepare(action(jpeg), &policy()).unwrap();
        assert!(jpeg.crop_supported && jpeg.rotate_supported);
        let disguised = prepare(action(disguised), &policy()).unwrap();
        assert!(disguised.crop_supported && !disguised.rotate_supported);
    }

    #[test]
    fn probe_rejects_missing_target_and_apng() {
        let dir = tempfile::tempdir().unwrap();
        let apng = dir.path().join("animated.png");
        let mut header = vec![137, 80, 78, 71, 13, 10, 26, 10];
        header.extend_from_slice(&0u32.to_be_bytes());
        header.extend_from_slice(b"acTL");
        std::fs::write(&apng, header).unwrap();
        assert!(!prepare(action(apng), &policy()).unwrap().crop_supported);
        assert!(prepare(action(dir.path().join("missing")), &policy()).is_none());
    }
    #[test]
    fn cancelled_and_superseded_results_are_not_delivered() {
        let result = Arc::new(Mutex::new(Some((1, None))));
        let mut worker = PrepareWorker::new(egui::Context::default(), Arc::new(policy()));
        worker.result = Arc::clone(&result);
        worker.latest.store(1, Ordering::Release);
        worker.cancel();
        assert!(worker.try_recv().is_none());
        *result.lock().unwrap() = Some((2, None));
        assert!(matches!(worker.try_recv(), Some(None)));
    }
}
