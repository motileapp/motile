//! The Mac's own H.264 decoder, in its hardware: it decodes the High profile the Mac servers send,
//! which OpenH264 draws wrongly.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};

use gpui_kit::RenderImage;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType, kCFAllocatorNull};
use objc2_core_media::{CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVImageBuffer, CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord, VTDecompressionSession,
};

const SPS: u8 = 7;
const PPS: u8 = 8;
const DELIMITER: u8 = 9;

pub struct Decoder {
    /// The parameter sets the session was made for.
    parameters: Option<(Vec<u8>, Vec<u8>)>,
    format: Option<CFRetained<CMFormatDescription>>,
    session: Option<CFRetained<VTDecompressionSession>>,
}

// The session is only used from the thread that decodes the server's frames.
unsafe impl Send for Decoder {}

impl Drop for Decoder {
    fn drop(&mut self) {
        if let Some(session) = &self.session {
            // SAFETY: the session is valid until it is released.
            unsafe { session.invalidate() };
        }
    }
}

/// The NAL units of an access unit in Annex B form, without their start codes.
fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    openh264::nal_units(data)
        .map(|unit| {
            let start = unit.iter().position(|byte| *byte == 1).map_or(0, |at| at + 1);
            &unit[start..]
        })
        .filter(|unit| !unit.is_empty())
        .collect()
}

impl Decoder {
    pub fn new() -> Option<Self> {
        Some(Self { parameters: None, format: None, session: None })
    }

    /// Decodes the access unit, and makes its picture ready to draw when `drawn`.
    pub fn decode(&mut self, data: &[u8], drawn: bool) -> Result<Option<RenderImage>, String> {
        let units = nal_units(data);
        let kind = |unit: &&[u8]| unit[0] & 0x1f;
        let sps = units.iter().find(|unit| kind(unit) == SPS);
        let pps = units.iter().find(|unit| kind(unit) == PPS);
        if let (Some(sps), Some(pps)) = (sps, pps) {
            let parameters = (sps.to_vec(), pps.to_vec());
            if self.parameters.as_ref() != Some(&parameters) {
                self.start(parameters)?;
            }
        }
        let (Some(format), Some(session)) = (&self.format, &self.session) else {
            return Err("no parameter sets yet".into());
        };
        let mut sample = Vec::with_capacity(data.len() + 16);
        for unit in units.iter().filter(|unit| !matches!(kind(unit), SPS | PPS | DELIMITER)) {
            sample.extend((unit.len() as u32).to_be_bytes());
            sample.extend_from_slice(unit);
        }
        if sample.is_empty() {
            return Ok(None);
        }
        let mut picture: Option<CFRetained<CVPixelBuffer>> = None;
        // SAFETY: the block buffer borrows `sample`, which outlives it: the frame is decoded
        // before this returns.
        unsafe {
            let mut block: *mut CMBlockBuffer = null_mut();
            let status = CMBlockBuffer::create_with_memory_block(
                None,
                sample.as_mut_ptr().cast(),
                sample.len(),
                kCFAllocatorNull,
                null(),
                0,
                sample.len(),
                0,
                NonNull::from(&mut block),
            );
            let block = NonNull::new(block).filter(|_| status == 0).ok_or(format!("block buffer {status}"))?;
            let block = CFRetained::from_raw(block);
            let mut buffer: *mut CMSampleBuffer = null_mut();
            let size = sample.len();
            let status = CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(format),
                1,
                0,
                null(),
                1,
                &size,
                NonNull::from(&mut buffer),
            );
            let buffer = NonNull::new(buffer).filter(|_| status == 0).ok_or(format!("sample buffer {status}"))?;
            let buffer = CFRetained::from_raw(buffer);
            let status = session.decode_frame(&buffer, VTDecodeFrameFlags(0), (&raw mut picture).cast(), null_mut());
            if status != 0 {
                return Err(format!("decode {status}"));
            }
            session.wait_for_asynchronous_frames();
        }
        Ok(picture.filter(|_| drawn).and_then(|picture| render_image(&picture)))
    }

    /// Makes a session for the stream the parameter sets describe.
    fn start(&mut self, (sps, pps): (Vec<u8>, Vec<u8>)) -> Result<(), String> {
        if let Some(session) = self.session.take() {
            // SAFETY: the session is valid until it is released.
            unsafe { session.invalidate() };
        }
        let mut pointers = [NonNull::from(&sps[0]), NonNull::from(&pps[0])];
        let mut sizes = [sps.len(), pps.len()];
        let mut format: *const CMFormatDescription = null();
        // SAFETY: the pointers and sizes describe the two parameter sets, alive for the call.
        let status = unsafe {
            objc2_core_media::CMVideoFormatDescriptionCreateFromH264ParameterSets(
                None,
                2,
                NonNull::from(&mut pointers[0]),
                NonNull::from(&mut sizes[0]),
                4,
                NonNull::from(&mut format),
            )
        };
        let format = NonNull::new(format.cast_mut()).filter(|_| status == 0).ok_or(format!("format {status}"))?;
        // SAFETY: the format description was made with a retain count of one.
        let format = unsafe { CFRetained::from_raw(format) };
        let key: &CFString = unsafe { kCVPixelBufferPixelFormatTypeKey };
        let value = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
        let attributes = CFDictionary::<CFString, CFType>::from_slices(&[key], &[value.as_ref()]);
        let callback = VTDecompressionOutputCallbackRecord {
            decompressionOutputCallback: Some(decoded),
            decompressionOutputRefCon: null_mut(),
        };
        let mut session: *mut VTDecompressionSession = null_mut();
        // SAFETY: the format, the attributes and the callback are alive for the call.
        let status = unsafe {
            VTDecompressionSession::create(
                None,
                &format,
                None,
                Some(attributes.as_opaque()),
                &callback,
                NonNull::from(&mut session),
            )
        };
        let session = NonNull::new(session).filter(|_| status == 0).ok_or(format!("session {status}"))?;
        // SAFETY: the session was made with a retain count of one.
        self.session = Some(unsafe { CFRetained::from_raw(session) });
        self.format = Some(format);
        self.parameters = Some((sps, pps));
        Ok(())
    }
}

/// Keeps the decoded picture in the slot the frame was decoded with.
unsafe extern "C-unwind" fn decoded(
    _: *mut c_void,
    slot: *mut c_void,
    status: i32,
    _: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    _: CMTime,
    _: CMTime,
) {
    let Some(image) = NonNull::new(image).filter(|_| status == 0 && !slot.is_null()) else { return };
    // SAFETY: the slot is the `Option` `decode` passed, alive while it waits for the frame, and the
    // image is valid for the call, retained to be kept.
    unsafe { *slot.cast::<Option<CFRetained<CVPixelBuffer>>>() = Some(CFRetained::retain(image)) };
}

/// The picture's BGRA rows, packed, as GPUI draws them.
fn render_image(picture: &CVPixelBuffer) -> Option<RenderImage> {
    let (width, height) = (CVPixelBufferGetWidth(picture), CVPixelBufferGetHeight(picture));
    // SAFETY: the base address is read only while it is locked.
    let pixels = unsafe {
        if CVPixelBufferLockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let base = CVPixelBufferGetBaseAddress(picture).cast::<u8>();
        let stride = CVPixelBufferGetBytesPerRow(picture);
        let mut pixels = Vec::with_capacity(width * height * 4);
        if !base.is_null() {
            for row in 0..height {
                pixels.extend_from_slice(std::slice::from_raw_parts(base.add(row * stride), width * 4));
            }
        }
        CVPixelBufferUnlockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly);
        pixels
    };
    let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    Some(RenderImage::new(vec![image::Frame::new(image)]))
}
