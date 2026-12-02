//! H.264 from VideoToolbox: the Mac's hardware encoder, in real time and without reordering, each
//! picture encoded before `encode` returns.

use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use anyhow::bail;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, Type};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
    kCMVideoCodecType_H264,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_32BGRA,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty, kVTCompressionPropertyKey_AllowFrameReordering,
    kVTCompressionPropertyKey_AverageBitRate, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTEncodeFrameOptionKey_ForceKeyFrame,
    kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel,
    kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
};

use super::super::Raw;
use super::super::encode::{Encoder, bitrate};

const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// Keyframes come when a client asks for one, and otherwise about every ten minutes at 60 a second.
const KEYFRAME_EVERY: i32 = 36_000;

pub struct VideoToolbox {
    session: CFRetained<VTCompressionSession>,
    output: Box<Mutex<Output>>,
    width: u32,
    height: u32,
    started: Instant,
    last_timestamp: i64,
}

// SAFETY: the session is only used by the thread that owns the encoder; VideoToolbox sessions may
// move between threads.
unsafe impl Send for VideoToolbox {}

#[derive(Default)]
struct Output {
    data: Vec<u8>,
    failed: Option<i32>,
}

impl VideoToolbox {
    pub fn new(width: u32, height: u32) -> anyhow::Result<Self> {
        let output = Box::new(Mutex::new(Output::default()));
        let session = create(width, height, &output, true).or_else(|_| create(width, height, &output, false))?;
        let properties: [(&CFString, CFRetained<CFType>); 5] = unsafe {
            [
                (kVTCompressionPropertyKey_RealTime, boolean(true)),
                (kVTCompressionPropertyKey_AllowFrameReordering, boolean(false)),
                (kVTCompressionPropertyKey_MaxKeyFrameInterval, number(KEYFRAME_EVERY)),
                (kVTCompressionPropertyKey_ExpectedFrameRate, number(60)),
                (kVTCompressionPropertyKey_AverageBitRate, number(bitrate(width, height) as i32)),
            ]
        };
        for (key, value) in &properties {
            unsafe { VTSessionSetProperty(&session, key, Some(value)) };
        }
        // Constrained Baseline, which every client's decoder takes: OpenH264's draws High wrong.
        let profile: &CFType = unsafe { kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel }.as_ref();
        unsafe { VTSessionSetProperty(&session, kVTCompressionPropertyKey_ProfileLevel, Some(profile)) };
        Ok(Self { session, output, width, height, started: Instant::now(), last_timestamp: -1 })
    }

    fn output(&self) -> MutexGuard<'_, Output> {
        self.output.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn timestamp(&mut self) -> CMTime {
        let micros = (self.started.elapsed().as_micros() as i64).max(self.last_timestamp + 1);
        self.last_timestamp = micros;
        unsafe { CMTime::new(micros, 1_000_000) }
    }
}

impl Drop for VideoToolbox {
    fn drop(&mut self) {
        unsafe { self.session.invalidate() };
    }
}

impl Encoder for VideoToolbox {
    fn encode(&mut self, raw: &Raw, keyframe: bool) -> anyhow::Result<Vec<u8>> {
        if raw.size() != (self.width, self.height) {
            bail!("The picture changed size.");
        }
        let copied;
        let buffer: &CVPixelBuffer = match raw {
            Raw::Surface(surface) => surface.buffer(),
            Raw::Pixels { width, height, stride, data } => {
                copied = bgra_buffer(*width, *height, *stride, data)?;
                &copied
            }
        };
        let options = keyframe.then(|| {
            let key: &CFString = unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame };
            CFDictionary::<CFString, CFType>::from_slices(&[key], &[CFBoolean::new(true).as_ref()])
        });
        let timestamp = self.timestamp();
        *self.output() = Output::default();
        let status = unsafe {
            self.session.encode_frame(
                buffer,
                timestamp,
                CMTime::new(0, 0),
                options.as_deref().map(|options| options.as_opaque()),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 {
            bail!("A picture couldn't be encoded ({status}).");
        }
        let status = unsafe { self.session.complete_frames(timestamp) };
        if status != 0 {
            bail!("A picture couldn't be encoded ({status}).");
        }
        let output = std::mem::take(&mut *self.output());
        if let Some(status) = output.failed {
            bail!("A picture couldn't be encoded ({status}).");
        }
        Ok(output.data)
    }
}

fn create(
    width: u32,
    height: u32,
    output: &Mutex<Output>,
    low_latency: bool,
) -> anyhow::Result<CFRetained<VTCompressionSession>> {
    let (hardware, low) = unsafe {
        (
            kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder,
            kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
        )
    };
    let yes = CFBoolean::new(true);
    let specification = match low_latency {
        true => CFDictionary::<CFString, CFBoolean>::from_slices(&[hardware, low], &[yes, yes]),
        false => CFDictionary::<CFString, CFBoolean>::from_slices(&[hardware], &[yes]),
    };
    let mut session: *mut VTCompressionSession = ptr::null_mut();
    let status = unsafe {
        VTCompressionSession::create(
            None,
            width as i32,
            height as i32,
            kCMVideoCodecType_H264,
            Some(specification.as_opaque()),
            None,
            None,
            Some(encoded),
            ptr::from_ref(output).cast_mut().cast(),
            NonNull::from(&mut session),
        )
    };
    match NonNull::new(session) {
        Some(session) if status == 0 => Ok(unsafe { CFRetained::from_raw(session) }),
        _ => bail!("The H.264 encoder couldn't start ({status})."),
    }
}

unsafe extern "C-unwind" fn encoded(
    output: *mut c_void,
    _frame: *mut c_void,
    status: i32,
    _flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    let output = unsafe { &*output.cast::<Mutex<Output>>() };
    let mut output = output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if status != 0 {
        output.failed = Some(status);
        return;
    }
    let Some(sample) = (unsafe { sample.as_ref() }) else { return };
    annex_b(sample, &mut output.data);
}

/// The sample's NAL units with start codes instead of lengths, after the SPS and PPS when it holds
/// an IDR slice.
fn annex_b(sample: &CMSampleBuffer, out: &mut Vec<u8>) {
    let (Some(block), Some(format)) = (unsafe { sample.data_buffer() }, unsafe { sample.format_description() }) else {
        return;
    };
    let length = unsafe { block.data_length() };
    let mut avcc = vec![0u8; length];
    let Some(destination) = NonNull::new(avcc.as_mut_ptr().cast()) else { return };
    if unsafe { block.copy_data_bytes(0, length, destination) } != 0 {
        return;
    }
    let (sets, header) = parameter_sets(&format);
    let units = units(&avcc, header);
    if units.iter().any(|unit| unit[0] & 0x1f == 5) {
        for set in &sets {
            out.extend(START_CODE);
            out.extend(set);
        }
    }
    for unit in units {
        out.extend(START_CODE);
        out.extend(unit);
    }
}

/// The SPS and PPS of the format, and how many bytes the length before each NAL unit takes.
fn parameter_sets(format: &CMFormatDescription) -> (Vec<Vec<u8>>, usize) {
    let (mut count, mut header): (usize, c_int) = (0, 4);
    let counted = unsafe {
        CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            format,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut count,
            &mut header,
        )
    };
    if counted != 0 {
        return (Vec::new(), header as usize);
    }
    let sets = (0..count)
        .filter_map(|index| {
            let (mut pointer, mut size): (*const u8, usize) = (ptr::null(), 0);
            let status = unsafe {
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    format,
                    index,
                    &mut pointer,
                    &mut size,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            (status == 0 && !pointer.is_null()).then(|| unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec())
        })
        .collect();
    (sets, header as usize)
}

/// The NAL units of an AVCC sample, each after a big-endian length of `header` bytes.
fn units(avcc: &[u8], header: usize) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut at = 0;
    while at + header <= avcc.len() {
        let length = avcc[at..at + header].iter().fold(0usize, |length, byte| length << 8 | usize::from(*byte));
        at += header;
        let Some(unit) = avcc.get(at..at + length).filter(|unit| !unit.is_empty()) else { break };
        units.push(unit);
        at += length;
    }
    units
}

/// BGRA rows copied into a pixel buffer the encoder takes.
fn bgra_buffer(width: u32, height: u32, stride: usize, data: &[u8]) -> anyhow::Result<CFRetained<CVPixelBuffer>> {
    let surface: &CFString = unsafe { kCVPixelBufferIOSurfacePropertiesKey };
    let empty = CFDictionary::<CFString, CFType>::empty();
    let attributes = CFDictionary::<CFString, CFType>::from_slices(&[surface], &[empty.as_ref()]);
    let mut buffer: *mut CVPixelBuffer = ptr::null_mut();
    let status = unsafe {
        CVPixelBufferCreate(
            None,
            width as usize,
            height as usize,
            kCVPixelFormatType_32BGRA,
            Some(attributes.as_opaque()),
            NonNull::from(&mut buffer),
        )
    };
    let Some(buffer) = NonNull::new(buffer).filter(|_| status == 0) else {
        bail!("The picture couldn't be copied for the encoder ({status}).");
    };
    let buffer = unsafe { CFRetained::from_raw(buffer) };
    unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
    let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
    let row = CVPixelBufferGetBytesPerRow(&buffer);
    let length = width as usize * 4;
    if !base.is_null() {
        for (y, line) in data.chunks(stride).take(height as usize).enumerate() {
            let copied = length.min(line.len());
            unsafe { ptr::copy_nonoverlapping(line.as_ptr(), base.add(y * row), copied) };
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
    Ok(buffer)
}

fn boolean(value: bool) -> CFRetained<CFType> {
    let value: &CFType = CFBoolean::new(value).as_ref();
    value.retain()
}

fn number(value: i32) -> CFRetained<CFType> {
    let value = CFNumber::new_i32(value);
    let value: &CFType = &value;
    value.retain()
}
