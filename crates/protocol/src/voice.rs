//! Voice input on a server: its Whisper models, the cloud providers it forwards recordings to, and
//! a dictation's stream. After `Request::Voice` the client sends `VoiceInput`s as frames and the
//! server answers `Message::VoiceText` while it writes out what it has, then `Message::VoiceDone`.

use serde::{Deserialize, Serialize};

/// What every engine hears: 16 kHz, one channel.
pub const SAMPLE_RATE: u32 = 16_000;
/// The longest recording a server takes, a little over the clients' five minutes.
pub const MAX_SECONDS: u32 = 330;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ModelStatus {
    Missing,
    Downloading,
    Ready,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    /// The GPU where there is one, the CPU once the GPU fails.
    #[default]
    Auto,
    Gpu,
    Cpu,
}

/// A model of a machine's catalog, or the file the user pointed at.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct VoiceModel {
    pub id: String,
    pub name: String,
    /// What it understands, as BCP 47 codes; empty for every language Whisper knows.
    pub languages: Vec<String>,
    pub size: u64,
    pub status: ModelStatus,
    pub received: u64,
    pub error: Option<String>,
    pub selected: bool,
    /// Where it is on its machine, once it is ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// A machine's models and how it runs them.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct VoiceModels {
    /// The machine's processor can run the models.
    pub supported: bool,
    pub models: Vec<VoiceModel>,
    pub device: Device,
    pub idle_unload_secs: u64,
    /// Writes out what is being said while it is recorded.
    pub streaming: bool,
    /// The selected model is in memory.
    pub loaded: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Openai,
    Grok,
    Openrouter,
    Elevenlabs,
}

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Openai, Provider::Grok, Provider::Openrouter, Provider::Elevenlabs];
}

/// A cloud provider as a server has it. The key never leaves the server.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct VoiceProvider {
    pub id: Provider,
    pub configured: bool,
    /// The model it transcribes with.
    pub model: String,
    pub models: Vec<String>,
}

/// A personal or a project's dictionary entry: what the aliases become.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct VoiceWord {
    pub term: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// Who writes out a dictation the server takes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VoiceEngine {
    /// The server's own selected model.
    Local,
    Cloud {
        provider: Provider,
    },
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ModelAction {
    Download,
    Cancel,
    Remove,
    Use,
}

/// What the client sends on a dictation's stream.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceInput {
    /// 16-bit little-endian samples at `SAMPLE_RATE`, in base64.
    Audio { pcm: String },
    /// That was all: the server answers with the whole text.
    Finish,
}

/// Samples as 16-bit little-endian bytes.
pub fn pcm_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()
}

/// 16-bit little-endian bytes as samples.
pub fn pcm_samples(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<2>().0.iter().map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_go_through_16_bit_bytes_and_back() {
        let samples = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
        let back = pcm_samples(&pcm_bytes(&samples));
        assert_eq!(back.len(), samples.len());
        for (sent, came) in samples.iter().zip(&back) {
            assert!((sent.clamp(-1.0, 1.0) - came).abs() < 1e-3, "{sent} came back as {came}");
        }
    }
}
