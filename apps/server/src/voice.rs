//! Dictation for the account's clients: the server's Whisper models, the cloud providers it
//! forwards recordings to with the keys it keeps, and writing out a client's recording. The
//! recordings are never kept.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iroh::endpoint::{RecvStream, SendStream};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::voice::{Provider, VoiceEngine, VoiceInput, VoiceProvider, VoiceWord, pcm_bytes, pcm_samples};
use motile_protocol::wire::Message;
use motile_voice::{Models, Options, Transcriber, catalog};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

/// The most entries a project's dictionary has.
pub const MAX_WORDS: usize = 100;
const PROVIDERS: &str = "providers.json";
const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Serialize, Deserialize, Clone, Default)]
struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

pub struct Voice {
    pub models: Arc<Models>,
    dir: PathBuf,
    kept: Mutex<HashMap<Provider, Kept>>,
    /// The models OpenRouter has that hear audio, as it last listed them.
    openrouter_models: Mutex<Vec<String>>,
    providers: watch::Sender<Vec<VoiceProvider>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Voice {
    /// The server's voice, kept in `dir`, run with whisper.cpp.
    #[cfg(not(all(windows, target_arch = "aarch64")))]
    pub fn new(dir: PathBuf) -> Arc<Self> {
        let engine: Arc<dyn Transcriber> = Arc::new(motile_voice::whisper::Whisper::default());
        Self::with_engine(dir, Some(engine), motile_voice::whisper::supported())
    }

    /// The server's voice, kept in `dir`: only the cloud providers' on Windows on ARM.
    #[cfg(all(windows, target_arch = "aarch64"))]
    pub fn new(dir: PathBuf) -> Arc<Self> {
        Self::with_engine(dir, None, false)
    }

    pub fn with_engine(dir: PathBuf, engine: Option<Arc<dyn Transcriber>>, supported: bool) -> Arc<Self> {
        let models = Models::new(catalog::GGML_MODELS, dir.clone(), engine, supported);
        let kept: HashMap<Provider, Kept> = std::fs::read(dir.join(PROVIDERS))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let voice = Arc::new(Self {
            models,
            dir,
            kept: Mutex::new(kept),
            openrouter_models: Mutex::default(),
            providers: watch::channel(Vec::new()).0,
        });
        voice.publish_providers();
        voice
    }

    fn providers(&self) -> Vec<VoiceProvider> {
        let kept = lock(&self.kept);
        let openrouter = lock(&self.openrouter_models).clone();
        let provider = |id: Provider| {
            let mine = kept.get(&id).cloned().unwrap_or_default();
            let models = match id {
                Provider::Openrouter if !openrouter.is_empty() => openrouter.clone(),
                id => default_models(id).iter().map(|model| model.to_string()).collect(),
            };
            VoiceProvider {
                id,
                configured: mine.key.is_some(),
                model: mine.model.unwrap_or_else(|| default_models(id)[0].to_string()),
                models,
            }
        };
        Provider::ALL.into_iter().map(provider).collect()
    }

    fn publish_providers(&self) {
        let providers = self.providers();
        self.providers.send_if_modified(|told| {
            let changed = *told != providers;
            *told = providers;
            changed
        });
    }

    /// Keeps a provider's key or model; an empty key removes it.
    pub fn set_provider(
        self: &Arc<Self>,
        provider: Provider,
        key: Option<String>,
        model: Option<String>,
    ) -> anyhow::Result<()> {
        {
            let mut kept = lock(&self.kept);
            let mine = kept.entry(provider).or_default();
            if let Some(key) = key {
                mine.key = Some(key.trim().to_string()).filter(|key| !key.is_empty());
            }
            if let Some(model) = model {
                mine.model = Some(model.trim().to_string()).filter(|model| !model.is_empty());
            }
            std::fs::create_dir_all(&self.dir)?;
            crate::platform::write_private(&self.dir.join(PROVIDERS), &serde_json::to_vec_pretty(&*kept)?)?;
        }
        self.publish_providers();
        if provider == Provider::Openrouter {
            tokio::spawn(self.clone().list_openrouter_models());
        }
        Ok(())
    }

    /// Asks OpenRouter which of its models hear audio.
    async fn list_openrouter_models(self: Arc<Self>) {
        let listed = async {
            let models: Value = client()?.get("https://openrouter.ai/api/v1/models").send().await?.json().await?;
            let hears = |model: &&Value| {
                let inputs = model["architecture"]["input_modalities"].as_array();
                inputs.is_some_and(|inputs| inputs.iter().any(|input| input == "audio"))
            };
            let ids = models["data"].as_array().into_iter().flatten().filter(hears);
            anyhow::Ok(ids.filter_map(|model| model["id"].as_str().map(str::to_string)).collect::<Vec<_>>())
        };
        match listed.await {
            Ok(models) if !models.is_empty() => {
                *lock(&self.openrouter_models) = models;
                self.publish_providers();
            }
            Ok(_) => {}
            Err(error) => tracing::warn!("couldn't list OpenRouter's models: {error:#}"),
        }
    }

    /// Sends the models and the providers now and whenever they change, until the client stops
    /// listening.
    pub async fn follow(self: &Arc<Self>, mut send: SendStream) -> anyhow::Result<()> {
        if lock(&self.kept).get(&Provider::Openrouter).is_some_and(|kept| kept.key.is_some())
            && lock(&self.openrouter_models).is_empty()
        {
            tokio::spawn(self.clone().list_openrouter_models());
        }
        let (mut models, mut providers) = (self.models.watch(), self.providers.subscribe());
        let first = models.borrow_and_update().clone();
        write_frame(&mut send, &Message::VoiceModels { models: first }).await?;
        let first = providers.borrow_and_update().clone();
        write_frame(&mut send, &Message::VoiceProviders { providers: first }).await?;
        loop {
            tokio::select! {
                changed = models.changed() => {
                    changed?;
                    let models = models.borrow_and_update().clone();
                    write_frame(&mut send, &Message::VoiceModels { models }).await?;
                }
                changed = providers.changed() => {
                    changed?;
                    let providers = providers.borrow_and_update().clone();
                    write_frame(&mut send, &Message::VoiceProviders { providers }).await?;
                }
                _ = send.stopped() => break,
            }
        }
        send.finish()?;
        Ok(())
    }

    /// Writes out what the client records on the stream, answering `VoiceText` as it goes when
    /// the server's own model streams, then `VoiceDone`. A client that goes away cancels it.
    pub async fn dictate(
        self: &Arc<Self>,
        engine: VoiceEngine,
        options: Options,
        mut send: SendStream,
        mut recv: RecvStream,
    ) -> anyhow::Result<()> {
        let (audio, heard) = mpsc::unbounded_channel();
        let (previews, mut previewed) = mpsc::unbounded_channel();
        let preview = engine == VoiceEngine::Local && self.models.streaming();
        let this = self.clone();
        let pass = move |samples: Vec<f32>, preview: bool| {
            let (this, options) = (this.clone(), Options { preview, ..options.clone() });
            async move { this.transcribe(engine, samples, options).await }
        };
        let told = move |text: String| {
            let _ = previews.send(text);
        };
        let mut writing = tokio::spawn(motile_voice::dictate::dictate(heard, preview, pass, told));
        let mut reading = tokio::spawn(async move {
            while let Ok(Some(input)) = read_frame::<_, VoiceInput>(&mut recv).await {
                match input {
                    VoiceInput::Audio { pcm } => {
                        let Ok(bytes) = BASE64.decode(pcm) else { return false };
                        let _ = audio.send(pcm_samples(&bytes));
                    }
                    VoiceInput::Finish => return true,
                }
            }
            false
        });
        let mut read = false;
        loop {
            tokio::select! {
                finished = &mut reading, if !read => {
                    if !finished.unwrap_or(false) {
                        writing.abort();
                        return Ok(());
                    }
                    read = true;
                }
                Some(text) = previewed.recv() => write_frame(&mut send, &Message::VoiceText { text }).await?,
                written = &mut writing => {
                    let message = match written {
                        Ok(Ok(text)) => Message::VoiceDone { text },
                        Ok(Err(error)) => Message::Error { message: motile_protocol::error_text(&error) },
                        Err(error) => Message::Error { message: error.to_string() },
                    };
                    write_frame(&mut send, &message).await?;
                    send.finish()?;
                    return Ok(());
                }
            }
        }
    }

    async fn transcribe(&self, engine: VoiceEngine, samples: Vec<f32>, options: Options) -> anyhow::Result<String> {
        let provider = match engine {
            VoiceEngine::Local => return self.models.transcribe(samples, options).await,
            VoiceEngine::Cloud { provider } => provider,
        };
        let kept = lock(&self.kept).get(&provider).cloned().unwrap_or_default();
        let key = kept.key.with_context(|| format!("Add a key for {} on this server first.", name(provider)))?;
        let model = kept.model.unwrap_or_else(|| default_models(provider)[0].to_string());
        let wav = wav(&samples);
        let text = match provider {
            Provider::Openai => openai(&key, &model, wav, &options).await?,
            Provider::Grok => grok(&key, wav, &options).await?,
            Provider::Openrouter => openrouter(&key, &model, &wav, &options).await?,
            Provider::Elevenlabs => elevenlabs(&key, &model, wav, &options).await?,
        };
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

fn name(provider: Provider) -> &'static str {
    match provider {
        Provider::Openai => "OpenAI",
        Provider::Grok => "Grok",
        Provider::Openrouter => "OpenRouter",
        Provider::Elevenlabs => "ElevenLabs",
    }
}

/// The models offered before the provider lists its own, the first by default.
fn default_models(provider: Provider) -> &'static [&'static str] {
    match provider {
        Provider::Openai => &["gpt-4o-transcribe", "gpt-4o-mini-transcribe", "whisper-1"],
        Provider::Grok => &["grok-stt"],
        Provider::Openrouter => &["google/gemini-2.5-flash", "openai/gpt-4o-audio-preview"],
        Provider::Elevenlabs => &["scribe_v1"],
    }
}

fn client() -> anyhow::Result<reqwest::Client> {
    motile_protocol::tls::install();
    Ok(reqwest::Client::builder().timeout(TIMEOUT).build()?)
}

/// Samples at `SAMPLE_RATE` as a WAVE file of 16-bit samples.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data = pcm_bytes(samples);
    let rate = motile_protocol::voice::SAMPLE_RATE;
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

fn audio_part(wav: Vec<u8>) -> anyhow::Result<reqwest::multipart::Part> {
    Ok(reqwest::multipart::Part::bytes(wav).file_name("dictation.wav").mime_str("audio/wav")?)
}

/// The primary language of a BCP 47 code, as the providers take it.
fn primary(language: Option<&str>) -> Option<String> {
    language.and_then(|code| code.split(['-', '_']).next()).map(str::to_lowercase)
}

async fn answer(response: reqwest::Response, provider: Provider) -> anyhow::Result<Value> {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    if !status.is_success() {
        let said = body["error"]["message"].as_str().or(body["detail"]["message"].as_str()).or(body["error"].as_str());
        bail!("{} answered {status}{}", name(provider), said.map(|said| format!(": {said}")).unwrap_or_default());
    }
    Ok(body)
}

async fn openai(key: &str, model: &str, wav: Vec<u8>, options: &Options) -> anyhow::Result<String> {
    let translating = options.translate && model == "whisper-1";
    let mut form = reqwest::multipart::Form::new().part("file", audio_part(wav)?).text("model", model.to_string());
    if let Some(language) = primary(options.language.as_deref()).filter(|_| !translating) {
        form = form.text("language", language);
    }
    if let Some(prompt) = options.prompt.clone() {
        form = form.text("prompt", prompt);
    }
    let endpoint = if translating { "translations" } else { "transcriptions" };
    let url = format!("https://api.openai.com/v1/audio/{endpoint}");
    let response = client()?.post(url).bearer_auth(key).multipart(form).send().await?;
    Ok(answer(response, Provider::Openai).await?["text"].as_str().unwrap_or_default().to_string())
}

async fn grok(key: &str, wav: Vec<u8>, options: &Options) -> anyhow::Result<String> {
    let mut form = reqwest::multipart::Form::new().part("file", audio_part(wav)?);
    if let Some(language) = primary(options.language.as_deref()) {
        form = form.text("language", language);
    }
    let response = client()?.post("https://api.x.ai/v1/stt").bearer_auth(key).multipart(form).send().await?;
    Ok(answer(response, Provider::Grok).await?["text"].as_str().unwrap_or_default().to_string())
}

async fn openrouter(key: &str, model: &str, wav: &[u8], options: &Options) -> anyhow::Result<String> {
    let mut asked = "Write out this recording word for word. Answer with the transcript only.".to_string();
    if options.translate {
        asked = "Write out this recording in English, translating it. Answer with the transcript only.".to_string();
    }
    if let Some(prompt) = &options.prompt {
        asked.push_str(&format!(" It may name: {prompt}."));
    }
    let body = json!({
        "model": model,
        "messages": [{"role": "user", "content": [
            {"type": "text", "text": asked},
            {"type": "input_audio", "input_audio": {"data": BASE64.encode(wav), "format": "wav"}},
        ]}],
        "provider": {"data_collection": "deny", "zdr": true},
    });
    let response =
        client()?.post("https://openrouter.ai/api/v1/chat/completions").bearer_auth(key).json(&body).send().await?;
    let answer = answer(response, Provider::Openrouter).await?;
    Ok(answer["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string())
}

async fn elevenlabs(key: &str, model: &str, wav: Vec<u8>, options: &Options) -> anyhow::Result<String> {
    let mut form = reqwest::multipart::Form::new().part("file", audio_part(wav)?).text("model_id", model.to_string());
    if let Some(language) = primary(options.language.as_deref()) {
        form = form.text("language_code", language);
    }
    let response = client()?
        .post("https://api.elevenlabs.io/v1/speech-to-text")
        .header("xi-api-key", key)
        .multipart(form)
        .send()
        .await?;
    Ok(answer(response, Provider::Elevenlabs).await?["text"].as_str().unwrap_or_default().to_string())
}

/// A dictionary as it is kept: the terms trimmed, the empty ones and the repeated aliases left out.
pub fn checked_words(words: Vec<VoiceWord>) -> anyhow::Result<Vec<VoiceWord>> {
    let words: Vec<VoiceWord> = words
        .into_iter()
        .map(|word| {
            let mut aliases: Vec<String> = Vec::new();
            for alias in word.aliases.iter().map(|alias| alias.trim()).filter(|alias| !alias.is_empty()) {
                if !aliases.iter().any(|kept| kept.eq_ignore_ascii_case(alias)) {
                    aliases.push(alias.to_string());
                }
            }
            VoiceWord { term: word.term.trim().to_string(), aliases }
        })
        .filter(|word| !word.term.is_empty())
        .collect();
    if words.len() > MAX_WORDS {
        bail!("A dictionary has at most {MAX_WORDS} words.");
    }
    if words.iter().any(|word| word.term.chars().count() > 100 || word.aliases.len() > 20) {
        bail!("A word is at most 100 characters, with at most 20 ways it is misheard.");
    }
    Ok(words)
}

/// The longest dictation the writer cleans up, in bytes: more than the longest recording says.
pub const MAX_CLEANUP: usize = 20_000;

/// What the writer is asked to make of a dictation.
pub fn cleanup_prompt(text: &str, draft: Option<&str>, cue: Option<&str>) -> String {
    let mut prompt = String::from(
        "You clean up dictated text before it goes into a message. Fix its punctuation and capitals, write \
         numbers, dates and times as people write them, and where the speaker corrected themselves, keep only \
         what they meant in the end. Keep their words, their language and their meaning otherwise; don't answer \
         it, summarize it or add to it.",
    );
    if let Some(cue) = cue.map(str::trim).filter(|cue| !cue.is_empty()) {
        prompt.push_str(&format!(
            " When they say \"{cue}\", drop it and what they said just before it that it takes back."
        ));
    }
    if let Some(draft) = draft.map(str::trim).filter(|draft| !draft.is_empty()) {
        let draft = crate::generate::capped(draft, 4000);
        prompt.push_str(&format!(
            "\n\nIt goes into this draft, which is only there to read:\n<draft>\n{draft}\n</draft>"
        ));
    }
    prompt.push_str(&format!("\n\nThe dictation:\n<dictation>\n{text}\n</dictation>"));
    prompt
}

pub fn cleanup_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"text": {"type": "string", "description": "The cleaned-up dictation."}},
        "required": ["text"],
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictionary_is_trimmed_and_capped() {
        let words = vec![
            VoiceWord { term: " Motile ".into(), aliases: vec!["motel".into(), " Motel ".into(), "".into()] },
            VoiceWord { term: "  ".into(), aliases: vec!["nothing".into()] },
        ];
        let kept = checked_words(words).unwrap();
        assert_eq!(kept, vec![VoiceWord { term: "Motile".into(), aliases: vec!["motel".into()] }]);
        let many = (0..=MAX_WORDS).map(|n| VoiceWord { term: n.to_string(), aliases: Vec::new() }).collect();
        assert!(checked_words(many).is_err());
    }

    #[test]
    fn a_recording_is_sent_as_a_wave_file() {
        let file = wav(&[0.0, 0.5]);
        assert_eq!((&file[..4], &file[8..12], file.len()), (&b"RIFF"[..], &b"WAVE"[..], 48));
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 16_000);
    }
}
