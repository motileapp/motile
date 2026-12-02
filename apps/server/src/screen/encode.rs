//! Turning pictures into H.264: scaling them to what the client shows, and the encoder.

use super::Raw;

/// Encodes pictures of one size into H.264 access units in Annex B form.
pub trait Encoder: Send {
    fn encode(&mut self, raw: &Raw, keyframe: bool) -> anyhow::Result<Vec<u8>>;
}

/// VideoToolbox on a Mac, OpenH264 elsewhere.
pub fn new(width: u32, height: u32) -> anyhow::Result<Box<dyn Encoder>> {
    #[cfg(target_os = "macos")]
    return Ok(Box::new(super::macos::VideoToolbox::new(width, height)?));
    #[cfg(not(target_os = "macos"))]
    Ok(Box::new(open_h264::OpenH264::new(width, height)?))
}

/// The bits a second a picture of this size is given: about a tenth of a bit a pixel at 30 a second.
pub fn bitrate(width: u32, height: u32) -> u32 {
    (u64::from(width) * u64::from(height) * 3).clamp(1_000_000, 20_000_000) as u32
}

/// The largest even size of `width` by `height` that fits in `max_width` by `max_height` without
/// growing.
pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let scale =
        (f64::from(max_width) / f64::from(width.max(1))).min(f64::from(max_height) / f64::from(height.max(1))).min(1.0);
    let even = |side: f64| ((side.round() as u32) & !1).max(2);
    (even(f64::from(width) * scale), even(f64::from(height) * scale))
}

/// The picture at the size it is encoded at: `Pixels` scaled to fit `target`, packed tight.
pub fn fit_raw(raw: Raw, target: (u32, u32)) -> Raw {
    let (width, height, stride, data) = match raw {
        Raw::Pixels { width, height, stride, data } => (width, height, stride, data),
        #[cfg(target_os = "macos")]
        surface => return surface,
    };
    let (to_width, to_height) = fit(width, height, target.0, target.1);
    if (to_width, to_height) == (width, height) && stride == width as usize * 4 {
        return Raw::Pixels { width, height, stride, data };
    }
    let data = scale_bgra(&data, width, height, stride, to_width, to_height);
    Raw::Pixels { width: to_width, height: to_height, stride: to_width as usize * 4, data }
}

/// Scales BGRA rows by averaging the pixels each new one covers, which keeps text legible.
pub fn scale_bgra(data: &[u8], width: u32, height: u32, stride: usize, to_width: u32, to_height: u32) -> Vec<u8> {
    let (width, height, to_width, to_height) = (width as usize, height as usize, to_width as usize, to_height as usize);
    let mut scaled = vec![0u8; to_width * to_height * 4];
    let columns: Vec<(usize, usize)> = (0..to_width)
        .map(|x| {
            let start = x * width / to_width;
            (start, ((x + 1) * width / to_width).max(start + 1).min(width))
        })
        .collect();
    for y in 0..to_height {
        let top = y * height / to_height;
        let bottom = ((y + 1) * height / to_height).max(top + 1).min(height);
        for (x, (left, right)) in columns.iter().enumerate() {
            let mut sum = [0u32; 4];
            for row in top..bottom {
                let line = &data[row * stride..];
                for column in *left..*right {
                    let pixel = &line[column * 4..column * 4 + 4];
                    for channel in 0..4 {
                        sum[channel] += u32::from(pixel[channel]);
                    }
                }
            }
            let count = ((bottom - top) * (right - left)) as u32;
            let out = &mut scaled[(y * to_width + x) * 4..(y * to_width + x) * 4 + 4];
            for channel in 0..4 {
                out[channel] = (sum[channel] / count) as u8;
            }
        }
    }
    scaled
}

/// Whether an Annex B access unit holds an IDR slice.
pub fn has_idr(data: &[u8]) -> bool {
    nal_types(data).any(|kind| kind == 5)
}

/// The types of the NAL units of an Annex B stream.
pub fn nal_types(data: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at + 3 < data.len() {
            let start = data[at] == 0 && data[at + 1] == 0 && data[at + 2] == 1;
            at += 1;
            if start {
                at += 2;
                return Some(data[at] & 0x1f);
            }
        }
        None
    })
}

#[cfg(not(target_os = "macos"))]
mod open_h264 {
    use anyhow::Context;
    use openh264::OpenH264API;
    use openh264::encoder::{BitRate, EncoderConfig, FrameRate, RateControlMode, UsageType};
    use openh264::formats::{BgraSliceU8, YUVBuffer};

    use super::{Encoder, Raw, bitrate};

    pub struct OpenH264 {
        encoder: openh264::encoder::Encoder,
        yuv: YUVBuffer,
        width: u32,
        height: u32,
    }

    impl OpenH264 {
        pub fn new(width: u32, height: u32) -> anyhow::Result<Self> {
            let config = EncoderConfig::new()
                .usage_type(UsageType::ScreenContentRealTime)
                .rate_control_mode(RateControlMode::Bitrate)
                .bitrate(BitRate::from_bps(bitrate(width, height)))
                .max_frame_rate(FrameRate::from_hz(30.0))
                .skip_frames(false);
            let encoder = openh264::encoder::Encoder::with_api_config(OpenH264API::from_source(), config)
                .context("The H.264 encoder couldn't start.")?;
            Ok(Self { encoder, yuv: YUVBuffer::new(width as usize, height as usize), width, height })
        }
    }

    impl Encoder for OpenH264 {
        fn encode(&mut self, raw: &Raw, keyframe: bool) -> anyhow::Result<Vec<u8>> {
            let Raw::Pixels { width, height, data, .. } = raw;
            if (*width, *height) != (self.width, self.height) {
                anyhow::bail!("The picture changed size.");
            }
            self.yuv.read_bgra8(BgraSliceU8::new(data, (*width as usize, *height as usize)));
            if keyframe {
                self.encoder.force_intra_frame();
            }
            let encoded = self.encoder.encode(&self.yuv).context("A picture couldn't be encoded.")?;
            Ok(encoded.to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_keeps_the_shape_and_never_grows() {
        assert_eq!(fit(2560, 1440, 1280, 1280), (1280, 720));
        assert_eq!(fit(1280, 720, 4096, 4096), (1280, 720));
        assert_eq!(fit(1001, 501, 500, 500), (500, 250));
    }

    #[test]
    fn scaling_averages_what_each_pixel_covers() {
        let white = [255u8, 255, 255, 255];
        let black = [0u8, 0, 0, 255];
        let data: Vec<u8> = [white, black, black, white].concat();
        assert_eq!(scale_bgra(&data, 2, 2, 8, 1, 1), vec![127, 127, 127, 255]);
    }

    #[test]
    fn a_keyframe_is_encoded_with_an_idr_slice() {
        let raw = Raw::Pixels { width: 64, height: 64, stride: 256, data: vec![90; 64 * 64 * 4] };
        let mut encoder = new(64, 64).unwrap();
        let first = encoder.encode(&raw, true).unwrap();
        assert!(has_idr(&first));
        assert!(nal_types(&first).any(|kind| kind == 7), "an SPS comes with it");
        let next = encoder.encode(&raw, false).unwrap();
        assert!(!has_idr(&next));
    }
}
