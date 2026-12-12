use std::sync::{Once, OnceLock};

#[repr(C)]
struct NativePixels {
    pixels: *mut u8,
    width: u32,
    height: u32,
    format: u32,
    stride: u32,
}

unsafe extern "C" {
    fn aiv_jxr_set_limit(limit: usize) -> i32;
    fn aiv_jxr_decode(
        input: *const u8,
        len: usize,
        target: u32,
        budget: usize,
        output: *mut NativePixels,
    ) -> i32;
    fn aiv_jxr_free(pixels: *mut u8);
}

impl Drop for NativePixels {
    fn drop(&mut self) {
        // Ownership stays with this guard, including a partial native decode.
        unsafe { aiv_jxr_free(self.pixels) };
    }
}

pub(super) fn decode(input: &[u8]) -> Option<image::RgbaImage> {
    decode_at_size(input, 0)
}

pub(super) fn decode_at_size(input: &[u8], target: u32) -> Option<image::RgbaImage> {
    static INITIALIZE: Once = Once::new();
    INITIALIZE.call_once(|| {
        // The upstream limit is shared by the library. Write it once before
        // any decoder can run and keep it stable across concurrent requests.
        unsafe { aiv_jxr_set_limit(super::MAX_RGBA as usize) };
    });
    let mut native = NativePixels {
        pixels: std::ptr::null_mut(),
        width: 0,
        height: 0,
        format: 0,
        stride: 0,
    };
    let budget = (super::MAX_RGBA as usize).checked_sub(input.len())?;
    if unsafe { aiv_jxr_decode(input.as_ptr(), input.len(), target, budget, &mut native) } != 0
        || native.pixels.is_null()
    {
        return None;
    }
    let bytes_per_pixel = match native.format {
        1 | 9 => 16,
        2 | 10 => 8,
        3 | 4 | 8 => 4,
        5 | 6 => 3,
        7 => 1,
        _ => return None,
    };
    let count = super::rgba_len(native.width, native.height)?;
    let stride = native.width as usize * bytes_per_pixel;
    if stride != native.stride as usize {
        return None;
    }
    let source = unsafe {
        std::slice::from_raw_parts(native.pixels, stride.checked_mul(native.height as usize)?)
    };
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(count).ok()?;
    for p in source.chunks_exact(bytes_per_pixel) {
        let rgba = match native.format {
            1 | 9 => {
                let samples = std::array::from_fn(|i| {
                    let offset = i * 4;
                    f32::from_ne_bytes(p[offset..offset + 4].try_into().unwrap())
                });
                tone_map(samples, native.format == 1)
            }
            2 | 10 => {
                let samples = std::array::from_fn(|i| {
                    half::f16::from_bits(u16::from_ne_bytes([p[i * 2], p[i * 2 + 1]])).to_f32()
                });
                tone_map(samples, native.format == 2)
            }
            3 => [p[0], p[1], p[2], p[3]],
            4 => [p[2], p[1], p[0], p[3]],
            5 => [p[0], p[1], p[2], 255],
            6 | 8 => [p[2], p[1], p[0], 255],
            7 => [p[0], p[0], p[0], 255],
            _ => return None,
        };
        pixels.extend_from_slice(&rgba);
    }
    image::RgbaImage::from_raw(native.width, native.height, pixels)
}

const SDR_WHITE: f32 = 225.0;
const SCRGB_WHITE: f32 = 80.0;
const SHOULDER: f32 = 0.9;

fn tone_map([r, g, b, a]: [f32; 4], alpha: bool) -> [u8; 4] {
    // scRGB is linear and uses sRGB primaries with 1.0 at 80 nits. Use a
    // fixed target so a subsampled image cannot change the exposure.
    let exposure = SCRGB_WHITE / SDR_WHITE;
    let [r, g, b] = [r, g, b].map(|channel| {
        if channel.is_finite() {
            channel.clamp(0.0, 128.0) * exposure
        } else {
            0.0
        }
    });
    let peak = r.max(g).max(b);
    let lift = peak - SHOULDER;
    let mapped = if lift > 0.0 {
        let shoulder = SHOULDER + lift / (1.0 + lift / (1.0 - SHOULDER));
        let gain = shoulder / peak;
        let mix = (1.0 - gain) * 0.5;
        [r, g, b].map(|channel| {
            let scaled = channel * gain;
            scaled + (shoulder - scaled) * mix
        })
    } else {
        [r, g, b]
    };
    let [r, g, b] = mapped.map(encode_srgb);
    let alpha = if alpha && a.is_finite() {
        (a.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        255
    };
    [r, g, b, alpha]
}

fn encode_srgb(value: f32) -> u8 {
    // The transfer curve is fixed. A small LUT avoids three powers per pixel.
    const STEPS: usize = 4096;
    static LUT: OnceLock<[u8; STEPS + 1]> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        std::array::from_fn(|index| {
            let linear = index as f32 / STEPS as f32;
            let srgb = if linear <= 0.003_130_8 {
                12.92 * linear
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            (255.0 * srgb).round() as u8
        })
    });
    lut[(value.clamp(0.0, 1.0) * STEPS as f32).round() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_full_and_reduced_jpeg_xr() {
        for fixture in [
            include_bytes!("../tests/fixtures/synthetic.jxr").as_slice(),
            include_bytes!("../tests/fixtures/synthetic-hdr.jxr").as_slice(),
        ] {
            let full = decode(fixture).unwrap();
            let reduced = decode_at_size(fixture, 40).unwrap();
            assert_eq!(full.dimensions(), (192, 128));
            assert_eq!(reduced.dimensions(), (48, 32));
            for channel in 0..4 {
                assert!(
                    full.get_pixel(96, 64)[channel].abs_diff(reduced.get_pixel(24, 16)[channel])
                        <= 8
                );
            }
        }
        assert!(decode(b"II\xbc\x01").is_none());
    }

    #[test]
    fn hdr_shoulder_keeps_detail_and_alpha() {
        let dim = tone_map([1.0, 0.8, 0.3, 0.5], true);
        let bright = tone_map([4.0, 2.0, 0.6, 0.5], true);
        assert!(dim[0] < bright[0] && bright[0] < 255);
        assert!(bright[0] > bright[1] && bright[1] > bright[2]);
        assert_eq!(bright[3], 128);
        assert_eq!(tone_map([f32::NAN, -1.0, 0.0, 0.0], false), [0, 0, 0, 255]);
    }
}
