//! Recording what is said for dictation: one channel at 16 kHz, with how loud it was every 60
//! milliseconds or so, from the first connected microphone of the kinds the user ranked. The core
//! writes it out as it streams in. In the dev app `MOTILE_DICTATION_INPUT` names a WAV file that
//! stands in for the microphone, played as it would be said. `Dictation.swift` is the same on the Mac.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use base64::Engine;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, InterfaceType, Sample, SampleFormat, SizedSample};
use futures::channel::oneshot;

pub const RATE: u32 = 16_000;
/// The levels the wave keeps, newest last.
pub const LEVEL_COUNT: usize = 240;
/// How many samples each level of the wave stands for: 60 milliseconds.
const LEVEL_SAMPLES: usize = 960;

/// The kinds of microphone the user ranks, as the core keeps them, with their names.
pub const MICROPHONES: [(&str, &str); 3] = [("built_in", "Built-in"), ("wired", "Wired"), ("bluetooth", "Bluetooth")];

/// What has been recorded so far, shared with the thread that hears it.
#[derive(Default)]
struct Heard {
    samples: Vec<f32>,
    /// How many of the samples have been handed over to stream.
    taken: usize,
    levels: VecDeque<f32>,
    loudest: f32,
    counted: usize,
    scale: WaveScale,
}

impl Heard {
    fn append(&mut self, chunk: &[f32]) {
        if chunk.is_empty() {
            return;
        }
        self.samples.extend_from_slice(chunk);
        let loudness = (chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32).sqrt();
        self.loudest = self.loudest.max(loudness);
        self.counted += chunk.len();
        if self.counted < LEVEL_SAMPLES {
            return;
        }
        if self.levels.len() >= LEVEL_COUNT {
            self.levels.pop_front();
        }
        let shown = self.scale.level(self.loudest);
        self.levels.push_back(shown);
        self.loudest = 0.;
        self.counted = 0;
    }
}

/// How tall the wave draws each stretch, by the voice it hears rather than the microphone's own
/// level: as loud as the loudest of the last few seconds is a full bar, and the room is a dot.
/// `WaveScale` in `DictationRecorder.swift` is the same on the Mac.
struct WaveScale {
    /// The room's level in decibels, which follows quieter stretches quickly and slightly louder ones slowly.
    floor: f32,
    /// The loudest lately in decibels, which falls back by `FALL` each level.
    peak: f32,
}

impl Default for WaveScale {
    fn default() -> Self {
        Self { floor: -50., peak: -30. }
    }
}

impl WaveScale {
    const LOWEST_FLOOR: f32 = -55.;
    const HIGHEST_FLOOR: f32 = -43.;
    /// Up to this far above the room's level is still the room.
    const GATE: f32 = 6.;
    /// A full bar is at least this far above the gate, so the room's noise never fills the wave.
    const SPAN: f32 = 12.;
    /// 2.7 dB a second.
    const FALL: f32 = 0.16;
    /// How much of the way the room's level goes each level, to a quieter stretch and to one within the gate.
    const FLOOR_FALLS: f32 = 0.28;
    const FLOOR_RISES: f32 = 0.027;

    /// Takes the next stretch, whose loudest is `rms`, and answers with its height from 0 to 1.
    fn level(&mut self, rms: f32) -> f32 {
        let decibels = 20. * rms.max(1e-6).log10();
        if decibels < self.floor {
            self.floor += (decibels - self.floor) * Self::FLOOR_FALLS;
        } else if decibels < self.floor + Self::GATE {
            self.floor += (decibels - self.floor) * Self::FLOOR_RISES;
        }
        self.floor = self.floor.clamp(Self::LOWEST_FLOOR, Self::HIGHEST_FLOOR);
        let gate = self.floor + Self::GATE;
        self.peak = decibels.max(self.peak - Self::FALL).max(gate + Self::SPAN);
        ((decibels - gate) / (self.peak - gate)).clamp(0., 1.)
    }
}

/// Takes the samples of one channel from one rate to another, a callback's worth at a time,
/// averaging what each one it makes covers.
struct Resampler {
    step: f64,
    held: Vec<f32>,
    /// Where the next sample starts in `held`.
    at: f64,
}

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        Self { step: from as f64 / to as f64, held: Vec::new(), at: 0. }
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.step == 1. {
            return out.extend_from_slice(input);
        }
        self.held.extend_from_slice(input);
        let len = self.held.len() as f64;
        while self.at + self.step.max(1.) <= len {
            let first = self.at.floor() as usize;
            if self.step < 1. {
                let fraction = (self.at - first as f64) as f32;
                let next = (first + 1).min(self.held.len() - 1);
                out.push(self.held[first] * (1. - fraction) + self.held[next] * fraction);
            } else {
                let last = ((self.at + self.step).ceil() as usize).min(self.held.len()).max(first + 1);
                let covered = &self.held[first..last];
                out.push(covered.iter().sum::<f32>() / covered.len() as f32);
            }
            self.at += self.step;
        }
        let used = (self.at.floor() as usize).min(self.held.len());
        self.held.drain(..used);
        self.at -= used as f64;
    }
}

pub struct Recorder {
    heard: Arc<Mutex<Heard>>,
    /// Dropped when it stops, which has the thread that records let the microphone go.
    _running: mpsc::Sender<()>,
}

impl Recorder {
    pub fn stand_in() -> Option<PathBuf> {
        std::env::var_os("MOTILE_DICTATION_INPUT").map(PathBuf::from)
    }

    /// Records from the first connected microphone of the `ranked` kinds, or the system's own.
    /// The microphone opens on a thread of its own, as that takes a moment; the receiver says why
    /// it didn't, and closes once it stops.
    pub fn start(ranked: &[String]) -> (Self, oneshot::Receiver<String>) {
        let heard = Arc::new(Mutex::new(Heard { samples: Vec::with_capacity(RATE as usize * 60), ..Heard::default() }));
        let (running, stopped) = mpsc::channel();
        let (failed, failure) = oneshot::channel();
        let (ranked, shared) = (ranked.to_vec(), heard.clone());
        std::thread::spawn(move || {
            let recorded = match Self::stand_in() {
                Some(file) => play(&file, &shared, &stopped),
                None => record(&ranked, shared.clone(), &stopped),
            };
            if let Err(error) = recorded {
                let _ = failed.send(error);
            }
        });
        (Self { heard, _running: running }, failure)
    }

    /// What it recorded since it was last asked.
    pub fn take(&self) -> Vec<f32> {
        let mut heard = lock(&self.heard);
        let taken = heard.taken;
        heard.taken = heard.samples.len();
        heard.samples[taken..].to_vec()
    }

    pub fn levels(&self) -> Vec<f32> {
        lock(&self.heard).levels.iter().copied().collect()
    }

    /// Stops recording and hands over what it recorded since it was last asked: all of it when it
    /// never was.
    pub fn stop(self) -> Vec<f32> {
        let mut heard = lock(&self.heard);
        let taken = heard.taken;
        heard.samples.split_off(taken)
    }
}

fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The kind of microphone the device is, as the user ranks them.
fn kind(device: &cpal::Device) -> Option<&'static str> {
    let kind = match device.description().ok()?.interface_type() {
        InterfaceType::BuiltIn => "built_in",
        InterfaceType::Bluetooth => "bluetooth",
        InterfaceType::Usb
        | InterfaceType::Pci
        | InterfaceType::FireWire
        | InterfaceType::Thunderbolt
        | InterfaceType::Line
        | InterfaceType::Spdif
        | InterfaceType::Hdmi
        | InterfaceType::DisplayPort => "wired",
        _ => return None,
    };
    Some(kind)
}

/// The microphones connected now, by name, with their kinds.
pub fn microphones() -> Vec<(String, Option<&'static str>)> {
    let Ok(devices) = cpal::default_host().input_devices() else { return Vec::new() };
    devices.map(|device| (device.to_string(), kind(&device))).collect()
}

/// The first connected microphone of the `ranked` kinds, or the system's own.
fn microphone(ranked: &[String]) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let default = host.default_input_device();
    let devices: Vec<cpal::Device> = host.input_devices().map(Iterator::collect).unwrap_or_default();
    let default_kind = default.as_ref().and_then(kind);
    for wanted in ranked {
        if default_kind == Some(wanted.as_str()) {
            return default;
        }
        if let Some(device) = devices.iter().find(|device| kind(device) == Some(wanted.as_str())) {
            return Some(device.clone());
        }
    }
    default
}

/// Records from the microphone until the recorder is dropped.
fn record(ranked: &[String], heard: Arc<Mutex<Heard>>, stopped: &mpsc::Receiver<()>) -> Result<(), String> {
    let stream = listen(ranked, heard).map_err(|error| format!("The microphone couldn’t start: {error}"))?;
    let _ = stopped.recv();
    drop(stream);
    Ok(())
}

fn listen(ranked: &[String], heard: Arc<Mutex<Heard>>) -> Result<cpal::Stream, String> {
    let device = microphone(ranked).ok_or("There is no microphone.")?;
    let config = device.default_input_config().map_err(|error| error.to_string())?;
    let (channels, rate) = (config.channels() as usize, config.sample_rate());
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.into(), channels, rate, heard),
        SampleFormat::I16 => build::<i16>(&device, config.into(), channels, rate, heard),
        SampleFormat::I32 => build::<i32>(&device, config.into(), channels, rate, heard),
        SampleFormat::U16 => build::<u16>(&device, config.into(), channels, rate, heard),
        SampleFormat::I8 => build::<i8>(&device, config.into(), channels, rate, heard),
        format => return Err(format!("The microphone gives samples as {format}, which Motile can’t read.")),
    }?;
    stream.play().map_err(|error| error.to_string())?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    rate: u32,
    heard: Arc<Mutex<Heard>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut resampler = Resampler::new(rate, RATE);
    let (mut mono, mut out) = (Vec::new(), Vec::new());
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &_| {
                mono.clear();
                mono.extend(data.chunks(channels.max(1)).map(|frame| {
                    frame.iter().map(|sample| f32::from_sample(*sample)).sum::<f32>() / frame.len() as f32
                }));
                out.clear();
                resampler.push(&mono, &mut out);
                lock(&heard).append(&out);
            },
            |error| tracing::warn!("the microphone stopped: {error}"),
            None,
        )
        .map_err(|error| error.to_string())
}

/// Hands over the file's samples as fast as they would be said, by the time that has passed,
/// until the recorder is dropped.
fn play(file: &std::path::Path, heard: &Mutex<Heard>, stopped: &mpsc::Receiver<()>) -> Result<(), String> {
    let all = read_wav(file).map_err(|error| format!("{} couldn’t be read: {error}", file.display()))?;
    let started = Instant::now();
    let mut at = 0;
    while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(Duration::from_millis(60)) {
        let due = (started.elapsed().as_secs_f64() * RATE as f64) as usize;
        while at + LEVEL_SAMPLES <= due {
            let chunk = all.get(at..at + LEVEL_SAMPLES).map_or_else(|| vec![0.; LEVEL_SAMPLES], <[f32]>::to_vec);
            lock(heard).append(&chunk);
            at += LEVEL_SAMPLES;
        }
    }
    Ok(())
}

/// A WAV file's samples, as one channel at `RATE`.
fn read_wav(file: &std::path::Path) -> anyhow::Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(file)?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|sample| sample as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    let channels = spec.channels.max(1) as usize;
    let mono: Vec<f32> = samples.chunks(channels).map(|frame| frame.iter().sum::<f32>() / frame.len() as f32).collect();
    let mut out = Vec::new();
    Resampler::new(spec.sample_rate, RATE).push(&mono, &mut out);
    Ok(out)
}

/// The samples as the core takes them: base64 of 16-bit little-endian PCM.
pub fn pcm(samples: &[f32]) -> String {
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|sample| ((sample.clamp(-1., 1.) * i16::MAX as f32).round() as i16).to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Plays a recording back on the system's speakers; it stops once dropped.
pub fn play_back(samples: Vec<f32>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("There is nothing to play it on.")?;
    let config = device.default_output_config().map_err(|error| error.to_string())?;
    if config.sample_format() != SampleFormat::F32 {
        return Err(format!("The speakers take samples as {}, which Motile can’t give.", config.sample_format()));
    }
    let (channels, rate) = (config.channels() as usize, config.sample_rate());
    let mut played = Vec::new();
    Resampler::new(RATE, rate).push(&samples, &mut played);
    let mut at = 0;
    let stream = device
        .build_output_stream(
            config.into(),
            move |data: &mut [f32], _: &_| {
                for frame in data.chunks_mut(channels.max(1)) {
                    frame.fill(played.get(at).copied().unwrap_or(0.));
                    at += 1;
                }
            },
            |error| tracing::warn!("the speakers stopped: {error}"),
            None,
        )
        .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_the_time_whatever_the_callbacks_hand_over() {
        for (from, to) in [(48_000, RATE), (44_100, RATE), (22_050, RATE), (RATE, RATE), (RATE, 48_000)] {
            let mut resampler = Resampler::new(from, to);
            let mut out = Vec::new();
            let second = vec![0.25; from as usize];
            for chunk in second.chunks(441) {
                resampler.push(chunk, &mut out);
            }
            // What the last sample stands for comes with the next callback.
            let held_back = (to / from).max(1) as i64;
            assert!((out.len() as i64 - to as i64).abs() <= held_back, "{from} → {to}: {}", out.len());
            assert!(out.iter().all(|sample| (sample - 0.25).abs() < 1e-6));
        }
    }

    #[test]
    fn levels_come_every_sixty_milliseconds() {
        let mut heard = Heard::default();
        heard.append(&[0.5; 480]);
        assert!(heard.levels.is_empty());
        heard.append(&[0.001; 480]);
        assert_eq!(heard.levels.len(), 1);
        assert!(heard.levels[0] > 0.9);
        for _ in 0..LEVEL_COUNT + 5 {
            heard.append(&[0.; LEVEL_SAMPLES]);
        }
        assert_eq!(heard.levels.len(), LEVEL_COUNT);
        assert_eq!(heard.levels.back(), Some(&0.));
    }

    fn heights(scale: &mut WaveScale, decibels: &[f32]) -> Vec<f32> {
        let mut last = Vec::new();
        for _ in 0..60 {
            last = decibels.iter().map(|db| scale.level(10f32.powf(db / 20.))).collect();
        }
        last
    }

    #[test]
    fn a_quiet_microphones_voice_fills_the_wave() {
        let heard = heights(&mut WaveScale::default(), &[-60., -60., -36., -38.]);
        assert_eq!(heard[0], 0.);
        assert!((heard[2] - 1.).abs() < 0.05, "{heard:?}");
        assert!(heard[3] > 0.8, "{heard:?}");
    }

    #[test]
    fn a_loud_microphone_keeps_its_quieter_words_shorter() {
        let heard = heights(&mut WaveScale::default(), &[-50., -20., -30.]);
        assert!((heard[1] - 1.).abs() < 0.05, "{heard:?}");
        assert!(heard[2] < 0.7, "{heard:?}");
    }

    #[test]
    fn the_room_stays_quiet() {
        let heard = heights(&mut WaveScale::default(), &[-50., -47., -49., -46.]);
        assert!(heard.iter().all(|height| *height <= 0.02), "{heard:?}");
    }

    #[test]
    fn what_was_streamed_is_not_handed_over_again_when_it_stops() {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let recorder = Recorder { heard: heard.clone(), _running: mpsc::channel().0 };
        lock(&heard).append(&[0.1; 300]);
        assert_eq!(recorder.take().len(), 300);
        lock(&heard).append(&[0.2; 200]);
        assert_eq!(recorder.stop(), vec![0.2; 200]);
    }

    #[test]
    fn samples_stream_as_base64_of_sixteen_bit_pcm() {
        assert_eq!(pcm(&[0., 1., -1., 2.]), "AAD/fwGA/38=");
    }
}
