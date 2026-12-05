//! Streaming GIF/APNG/WebP: at most two queued frames, never collect_frames().
use crate::localization::text as tr;
use anyhow::{Result, ensure};
use eframe::egui;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, metadata::Orientation};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TrySendError},
    },
    time::Duration,
};
pub struct Frame {
    pub pixels: Arc<egui::ColorImage>,
    pub delay: Duration,
}
pub struct Stream {
    pub rx: mpsc::Receiver<Frame>,
    stop: Arc<AtomicBool>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
fn limits() -> image::Limits {
    let mut l = image::Limits::default();
    l.max_alloc = Some(128 * 1024 * 1024);
    l.max_image_width = Some(8192);
    l.max_image_height = Some(8192);
    l
}
fn gif_plays(path: &Path) -> Result<Option<u32>> {
    let mut f = File::open(path)?;
    let mut header = [0; 13];
    f.read_exact(&mut header)?;
    ensure!(header.starts_with(b"GIF"), tr("invalid-gif"));
    if header[10] & 128 != 0 {
        f.seek(SeekFrom::Current(3 * (1i64 << ((header[10] & 7) + 1))))?;
    }
    let mut byte = [0];
    while f.read_exact(&mut byte).is_ok() {
        if byte[0] != 0x21 {
            break;
        }
        f.read_exact(&mut byte)?;
        let label = byte[0];
        let mut app = vec![];
        loop {
            f.read_exact(&mut byte)?;
            let n = byte[0] as usize;
            if n == 0 {
                break;
            }
            let mut block = vec![0; n];
            f.read_exact(&mut block)?;
            if label == 0xff && app.is_empty() {
                app = block;
                continue;
            }
            if label == 0xff
                && (app == b"NETSCAPE2.0" || app == b"ANIMEXTS1.0")
                && block.len() == 3
                && block[0] == 1
            {
                let repeats = u16::from_le_bytes([block[1], block[2]]);
                return Ok(if repeats == 0 {
                    None
                } else {
                    Some(u32::from(repeats) + 1)
                });
            }
        }
    }
    Ok(Some(1))
}
struct Animation {
    frames: image::Frames<'static>,
    plays: Option<u32>,
    orientation: Orientation,
}

fn frames(path: &Path) -> Result<Option<Animation>> {
    let file = BufReader::new(File::open(path)?);
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let bound = |d: &dyn ImageDecoder| -> Result<()> {
        let (w, h) = d.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= 16 * 1024 * 1024,
            tr("the-animated-frame-exceeds-the-16-mp-limit")
        );
        Ok(())
    };
    match ext.as_str() {
        "gif" => {
            let mut d = image::codecs::gif::GifDecoder::new(file)?;
            d.set_limits(limits())?;
            bound(&d)?;
            let plays = gif_plays(path)?;
            Ok(Some(Animation {
                frames: d.into_frames(),
                plays,
                orientation: Orientation::NoTransforms,
            }))
        }
        "png" => {
            let mut d = image::codecs::png::PngDecoder::with_limits(file, limits())?;
            if !d.is_apng()? {
                return Ok(None);
            }
            bound(&d)?;
            let orientation = d.orientation()?;
            let a = d.apng()?;
            let plays = match a.loop_count() {
                image::metadata::LoopCount::Infinite => None,
                image::metadata::LoopCount::Finite(n) => Some(n.get()),
            };
            Ok(Some(Animation {
                frames: a.into_frames(),
                plays,
                orientation,
            }))
        }
        "webp" => {
            let mut d = image::codecs::webp::WebPDecoder::new(file)?;
            d.set_limits(limits())?;
            if !d.has_animation() {
                return Ok(None);
            }
            bound(&d)?;
            let orientation = d.orientation()?;
            let plays = match d.loop_count() {
                image::metadata::LoopCount::Infinite => None,
                image::metadata::LoopCount::Finite(n) => Some(n.get()),
            };
            Ok(Some(Animation {
                frames: d.into_frames(),
                plays,
                orientation,
            }))
        }
        _ => Ok(None),
    }
}
impl Stream {
    pub fn start(
        path: PathBuf,
        policy: Arc<RwLock<crate::privacy::PrivacySnapshot>>,
        ctx: egui::Context,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(2);
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        std::thread::Builder::new()
            .name("animation-stream".into())
            .spawn(move || {
                let is_gif = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));
                let mut play = 0;
                loop {
                    if cancelled.load(Ordering::Relaxed)
                        || !crate::privacy::allows_worker(&policy, &path)
                    {
                        return;
                    }
                    let Ok(Some(Animation {
                        mut frames,
                        plays,
                        orientation,
                    })) = frames(&path)
                    else {
                        return;
                    };
                    if plays.is_some_and(|max| play >= max) {
                        return;
                    }
                    play += 1;
                    let mut produced = false;
                    for item in &mut frames {
                        if cancelled.load(Ordering::Relaxed)
                            || !crate::privacy::allows_worker(&policy, &path)
                        {
                            return;
                        }
                        let Ok(frame) = item else { return };
                        produced = true;
                        let (n, d) = frame.delay().numer_denom_ms();
                        let millis = f64::from(n) / f64::from(d.max(1));
                        // Match browser playback of GIFs with missing or very short delays.
                        // Blink displays GIF frames of 0 or 10 ms for 100 ms.
                        let delay = if is_gif && millis <= 10.0 {
                            Duration::from_millis(100)
                        } else {
                            Duration::from_secs_f64(millis.max(10.0) / 1000.0)
                        };
                        let mut pixels = DynamicImage::ImageRgba8(frame.into_buffer());
                        pixels.apply_orientation(orientation);
                        let rgba = pixels.into_rgba8();
                        let pixels = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        ));
                        let mut pending = Frame { pixels, delay };
                        loop {
                            match tx.try_send(pending) {
                                Ok(()) => {
                                    ctx.request_repaint();
                                    break;
                                }
                                Err(TrySendError::Disconnected(_)) => return,
                                Err(TrySendError::Full(frame)) => {
                                    pending = frame;
                                    if cancelled.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(2));
                                }
                            }
                        }
                    }
                    if !produced {
                        return;
                    }
                }
            })
            .expect("animation worker");
        Self { rx, stop }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_stream_matches_browser_timing_for_zero_and_ten_ms_frames() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("timing.GIF");
        let delays = [0, 10, 20, 180, 0];
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(File::create(&path).unwrap());
            for (index, delay) in delays.into_iter().enumerate() {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(1, 1, image::Rgba([index as u8, 0, 0, 255])),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay, 1),
                    ))
                    .unwrap();
            }
        }
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &crate::privacy::PrivacyConfig::default(),
            true,
        )));
        let stream = Stream::start(path, policy, egui::Context::default());
        for (index, delay) in [100, 100, 20, 180, 100].into_iter().enumerate() {
            let frame = stream.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(frame.delay, Duration::from_millis(delay), "frame {index}");
            assert_eq!(frame.pixels.pixels[0].r(), index as u8, "frame order");
        }
        assert!(matches!(
            stream.rx.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn gif_repeat_counts_include_the_first_play() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("loop.gif");
        let mut b = b"GIF89a\x01\0\x01\0\0\0\0\x21\xff\x0bNETSCAPE2.0\x03\x01\x02\0\0\x3b".to_vec();
        std::fs::write(&path, &b).unwrap();
        assert_eq!(gif_plays(&path).unwrap(), Some(3));
        let n = b.len();
        b[n - 4] = 0;
        std::fs::write(&path, &b).unwrap();
        assert_eq!(gif_plays(&path).unwrap(), None);
        std::fs::write(&path, b"GIF89a\x01\0\x01\0\0\0\0\x3b").unwrap();
        assert_eq!(gif_plays(&path).unwrap(), Some(1));
    }
}
