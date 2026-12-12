//! Voice input: the device's settings and dictionary, the Whisper models on this device, and the
//! dictations the clients record, written out on this device, by a server or by a cloud provider
//! through a server, then polished here.

pub mod polish;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use motile_protocol::voice::{Provider, VoiceEngine, VoiceWord};
use motile_protocol::wire::{Message, Request};
use motile_voice::{Models, Options, audio, catalog};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::link::Link;

/// Where the settings are kept in the cache.
pub const SETTINGS_KEY: &str = "voice_settings";

/// Who writes out what is said.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Device,
    Server { server: String },
    Cloud { server: String, provider: Provider },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutMode {
    /// A tap starts and stops; holding records until the key is let go.
    #[default]
    Auto,
    Hold,
    Toggle,
}

/// This device's voice settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// None until the user picks one.
    pub target: Option<Target>,
    /// `auto` or a BCP 47 code.
    pub language: String,
    pub translate: bool,
    pub skip_silence: bool,
    pub remove_fillers: bool,
    pub cleanup: bool,
    /// What the user says to take back what came just before.
    pub correction_cue: Option<String>,
    pub shortcut_mode: ShortcutMode,
    /// The microphones to use, the first connected one first.
    pub microphones: Vec<String>,
    /// The personal dictionary.
    pub words: Vec<VoiceWord>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            target: None,
            language: "auto".to_string(),
            translate: false,
            skip_silence: true,
            remove_fillers: false,
            cleanup: false,
            correction_cue: None,
            shortcut_mode: ShortcutMode::Auto,
            microphones: Vec::new(),
            words: Vec::new(),
        }
    }
}

/// The settings a `voice_set` changes; those left out stay.
#[derive(Deserialize, Debug, Default)]
pub struct Change {
    #[serde(default)]
    pub target: Option<Target>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub translate: Option<bool>,
    #[serde(default)]
    pub skip_silence: Option<bool>,
    #[serde(default)]
    pub remove_fillers: Option<bool>,
    #[serde(default)]
    pub cleanup: Option<bool>,
    #[serde(default)]
    pub correction_cue: Option<String>,
    #[serde(default)]
    pub shortcut_mode: Option<ShortcutMode>,
    #[serde(default)]
    pub microphones: Option<Vec<String>>,
    #[serde(default)]
    pub words: Option<Vec<VoiceWord>>,
}

impl Settings {
    pub fn apply(&mut self, change: Change) {
        self.target = change.target.or(self.target.take());
        self.language = change.language.map(|language| language.trim().to_string()).unwrap_or(self.language.clone());
        if self.language.is_empty() {
            self.language = "auto".to_string();
        }
        self.translate = change.translate.unwrap_or(self.translate);
        self.skip_silence = change.skip_silence.unwrap_or(self.skip_silence);
        self.remove_fillers = change.remove_fillers.unwrap_or(self.remove_fillers);
        self.cleanup = change.cleanup.unwrap_or(self.cleanup);
        if let Some(cue) = change.correction_cue {
            self.correction_cue = Some(cue.trim().to_string()).filter(|cue| !cue.is_empty());
        }
        self.shortcut_mode = change.shortcut_mode.unwrap_or(self.shortcut_mode);
        self.microphones = change.microphones.unwrap_or(std::mem::take(&mut self.microphones));
        if let Some(words) = change.words {
            self.words = polish::merge(&words, &[]);
        }
    }

    /// The language for the engines: `None` finds out.
    pub fn language(&self) -> Option<String> {
        Some(self.language.clone()).filter(|language| language != "auto")
    }

    /// The settings alike on every device, as preferences by name.
    pub fn shared(&self) -> Vec<(String, Value)> {
        let Ok(Value::Object(all)) = serde_json::to_value(self) else { return Vec::new() };
        SHARED.iter().filter_map(|field| Some((format!("voice.{field}"), all.get(*field)?.clone()))).collect()
    }

    /// Takes the account's values of the settings alike on every device. Whether any changed.
    pub fn take_shared(&mut self, account: &BTreeMap<String, Value>) -> bool {
        let Ok(Value::Object(mut all)) = serde_json::to_value(&*self) else { return false };
        for field in SHARED {
            if let Some(value) = account.get(&format!("voice.{field}")) {
                all.insert(field.to_string(), value.clone());
            }
        }
        let Ok(taken) = serde_json::from_value::<Settings>(Value::Object(all)) else { return false };
        if taken == *self {
            return false;
        }
        *self = taken;
        true
    }
}

/// How long a dictation waits for its cleanup before it goes in as heard.
const CLEANUP_WITHIN: Duration = Duration::from_secs(20);

/// The settings alike on every device; who writes out what is said, how the shortcut records and
/// the microphones are this device's.
const SHARED: [&str; 7] =
    ["language", "translate", "skip_silence", "remove_fillers", "cleanup", "correction_cue", "words"];

/// The models of this device: Whisper for whisper.cpp, or on Apple's systems the WhisperKit model
/// the client runs itself. Windows on ARM runs none.
pub fn device_models(data_dir: &Path) -> Arc<Models> {
    let dir = data_dir.join("voice");
    #[cfg(target_vendor = "apple")]
    return Models::new(std::slice::from_ref(&catalog::WHISPERKIT_TURBO), dir, None, true);
    #[cfg(all(windows, target_arch = "aarch64"))]
    return Models::new(catalog::GGML_MODELS, dir, None, false);
    #[cfg(not(any(target_vendor = "apple", all(windows, target_arch = "aarch64"))))]
    {
        let engine: Arc<dyn motile_voice::Transcriber> = Arc::new(motile_voice::whisper::Whisper::default());
        Models::new(catalog::GGML_MODELS, dir, Some(engine), motile_voice::whisper::supported())
    }
}

/// A dictation on its way: its audio goes to whoever writes it out.
pub struct Session {
    sample_rate: u32,
    audio: Option<mpsc::UnboundedSender<Vec<f32>>>,
    writing: Option<JoinHandle<anyhow::Result<String>>>,
    heard: bool,
    skip: Arc<Notify>,
    /// `None` answers with the text as it was written out.
    polish: Option<Polish>,
}

/// What a dictation's text goes through.
#[derive(Clone)]
pub struct Polish {
    pub words: Vec<VoiceWord>,
    /// The server that cleans it up.
    pub writer: Option<Arc<Link>>,
}

/// A project, on its server.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectRef {
    pub server: String,
    pub project: String,
}

pub type Sessions = Arc<Mutex<HashMap<String, Session>>>;

fn lock(sessions: &Sessions) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
    sessions.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where a dictation goes, with what it needs there.
pub enum Route {
    Device(Arc<Models>),
    Server(Arc<Link>, VoiceEngine),
}

/// Starts a dictation of samples at `sample_rate`; `text` hears what is written out as it goes.
/// Without `polish` it answers with the text as it was written out, as a test of the model does.
pub fn start(
    sessions: &Sessions,
    route: Route,
    settings: &Settings,
    polish: Option<Polish>,
    sample_rate: u32,
    text: impl FnMut(String) + Send + 'static,
) -> anyhow::Result<String> {
    anyhow::ensure!(
        (8_000..=192_000).contains(&sample_rate),
        "A sample rate of {sample_rate} Hz isn't one to record at."
    );
    let options = Options {
        language: settings.language(),
        translate: settings.translate,
        prompt: polish.as_ref().and_then(|polish| polish::prompt(&polish.words)),
        preview: false,
    };
    let (audio, heard) = mpsc::unbounded_channel();
    let writing = match route {
        Route::Device(models) => {
            if cfg!(target_vendor = "apple") {
                anyhow::bail!("This client writes out dictation on this device itself.");
            }
            let streaming = models.streaming();
            let pass = move |samples: Vec<f32>, preview: bool| {
                let (models, options) = (models.clone(), Options { preview, ..options.clone() });
                async move { models.transcribe(samples, options).await }
            };
            tokio::spawn(motile_voice::dictate::dictate(heard, streaming, pass, text))
        }
        Route::Server(link, engine) => {
            let request = Request::Voice {
                engine,
                language: options.language,
                translate: options.translate,
                prompt: options.prompt,
            };
            tokio::spawn(async move { link.dictate(&request, heard, text).await })
        }
    };
    let id = uuid::Uuid::new_v4().to_string();
    let session = Session {
        sample_rate,
        audio: Some(audio),
        writing: Some(writing),
        heard: false,
        skip: Arc::new(Notify::new()),
        polish,
    };
    lock(sessions).insert(id.clone(), session);
    Ok(id)
}

/// Passes on 16-bit samples, at the session's rate, in base64.
pub fn audio(sessions: &Sessions, id: &str, pcm: &str) -> anyhow::Result<()> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(pcm.trim()).context("The audio isn't base64.")?;
    let mut sessions = lock(sessions);
    let session = sessions.get_mut(id).context("That dictation has ended.")?;
    let samples =
        audio::resample(&motile_protocol::voice::pcm_samples(&bytes), session.sample_rate, audio::SAMPLE_RATE);
    session.heard |= audio::has_sound(&samples);
    if let Some(audio) = &session.audio {
        let _ = audio.send(samples);
    }
    Ok(())
}

/// Drops the dictation; what writes it out stops.
pub fn cancel(sessions: &Sessions, id: &str) {
    let Some(mut session) = lock(sessions).remove(id) else { return };
    if let Some(writing) = session.writing.take() {
        writing.abort();
    }
}

pub fn skip_cleanup(sessions: &Sessions, id: &str) {
    if let Some(session) = lock(sessions).get(id) {
        session.skip.notify_one();
    }
}

/// What a finishing dictation is doing, for `voice_phase`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Transcribing,
    CleaningUp,
}

/// What a dictation comes to: its text, and a line for the user when the cleanup failed and the
/// text went in as heard.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

impl Written {
    fn heard(text: String) -> Self {
        Self { text, notice: None }
    }
}

/// Ends the dictation: its whole text, written out and polished as the settings say, telling
/// `phase` what it does. Empty when nothing was said; an error only when it couldn't be written
/// out.
pub async fn finish(
    sessions: Sessions,
    id: String,
    settings: Settings,
    draft: Option<String>,
    phase: impl Fn(Phase),
) -> anyhow::Result<Written> {
    let (writing, heard, polishing, skip) = {
        let mut sessions = lock(&sessions);
        let session = sessions.get_mut(&id).context("That dictation has ended.")?;
        session.audio = None;
        let writing = session.writing.take().context("That dictation is finishing already.")?;
        (writing, session.heard, session.polish.clone(), session.skip.clone())
    };
    let finished = async {
        if settings.skip_silence && !heard {
            writing.abort();
            return Ok(Written::default());
        }
        phase(Phase::Transcribing);
        let raw = writing.await.context("The dictation stopped.")??;
        let Some(polishing) = polishing else { return Ok(Written::heard(raw)) };
        let text = polish::polish(&raw, &polishing.words, settings.remove_fillers);
        Ok(clean_up(text, &settings, draft, polishing.writer, &skip, || phase(Phase::CleaningUp)).await)
    };
    let written = finished.await;
    lock(&sessions).remove(&id);
    written
}

/// The text as the server's writer cleans it up, when the settings ask for it and a server can,
/// telling `started` once it starts. Skipped, failed or not back within `CLEANUP_WITHIN`, it is the
/// text as it is; failed or late, with a notice.
pub async fn clean_up(
    text: String,
    settings: &Settings,
    draft: Option<String>,
    writer: Option<Arc<Link>>,
    skip: &Notify,
    started: impl FnOnce(),
) -> Written {
    if !settings.cleanup || text.is_empty() {
        return Written::heard(text);
    }
    let Some(writer) = writer else { return Written::heard(text) };
    started();
    let request = Request::VoiceCleanup { text: text.clone(), draft, cue: settings.correction_cue.clone() };
    let answer = tokio::select! {
        answer = writer.request(&request) => answer,
        () = skip.notified() => return Written::heard(text),
        () = tokio::time::sleep(CLEANUP_WITHIN) => {
            tracing::warn!("the cleanup of a dictation took longer than {}s", CLEANUP_WITHIN.as_secs());
            return Written { text, notice: Some("The cleanup took too long, so it went in as heard.".into()) };
        }
    };
    match answer {
        Ok(Message::VoiceCleaned { text }) => Written::heard(text),
        failed => {
            tracing::warn!("the cleanup of a dictation failed: {failed:?}");
            Written { text, notice: Some("The cleanup didn't work, so it went in as heard.".into()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_takes_the_accounts_shared_settings_and_keeps_its_own() {
        let mut settings = Settings { microphones: vec!["usb".into()], ..Settings::default() };
        let account = BTreeMap::from([
            ("voice.language".to_string(), serde_json::json!("tr")),
            ("voice.microphones".to_string(), serde_json::json!(["other"])),
            ("voice.words".to_string(), serde_json::json!([{"term": "Motile", "aliases": []}])),
        ]);
        assert!(settings.take_shared(&account));
        assert_eq!(settings.language, "tr");
        assert_eq!(settings.words.len(), 1);
        assert_eq!(settings.microphones, ["usb"], "the microphones are this device's");
        assert!(!settings.take_shared(&account));
        let names: Vec<String> = settings.shared().into_iter().map(|(name, _)| name).collect();
        assert!(names.contains(&"voice.words".to_string()) && !names.contains(&"voice.microphones".to_string()));
    }

    #[test]
    fn a_change_keeps_what_it_leaves_out() {
        let mut settings = Settings::default();
        let change: Change = serde_json::from_value(serde_json::json!({
            "target": {"kind": "cloud", "server": "s", "provider": "openai"},
            "language": "tr-TR",
            "correction_cue": " scratch that ",
            "words": [{"term": "Motile", "aliases": ["motel"]}],
        }))
        .unwrap();
        settings.apply(change);
        settings.apply(Change { remove_fillers: Some(true), ..Change::default() });

        assert_eq!(settings.target, Some(Target::Cloud { server: "s".into(), provider: Provider::Openai }));
        assert_eq!(
            (settings.language(), settings.correction_cue.as_deref()),
            (Some("tr-TR".into()), Some("scratch that"))
        );
        assert!(settings.remove_fillers && settings.skip_silence && !settings.cleanup);
        assert_eq!(settings.words.len(), 1);
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["shortcut_mode"], "auto");
        assert_eq!(json["target"]["kind"], "cloud");
    }

    #[test]
    fn the_commands_and_events_have_the_shape_the_clients_read() {
        use crate::api::{Command, Event};
        let set = serde_json::json!({"type": "voice_set", "remove_fillers": true, "shortcut_mode": "hold"});
        let Command::VoiceSet { change } = serde_json::from_value(set).unwrap() else { panic!("not a voice_set") };
        assert_eq!(
            (change.remove_fillers, change.shortcut_mode, change.cleanup),
            (Some(true), Some(ShortcutMode::Hold), None)
        );
        let start = serde_json::json!({
            "type": "voice_start", "target": {"kind": "server", "server": "s"}, "sample_rate": 48000,
            "project": {"server": "s", "project": "p"}, "raw": true,
        });
        let Command::VoiceStart { target, project, sample_rate, raw } = serde_json::from_value(start).unwrap() else {
            panic!("not a voice_start")
        };
        assert_eq!((target, sample_rate, raw), (Target::Server { server: "s".into() }, 48_000, true));
        assert_eq!(project, Some(ProjectRef { server: "s".into(), project: "p".into() }));
        let download = serde_json::json!({"type": "voice_model_download", "machine": null, "model": "tiny"});
        assert!(matches!(serde_json::from_value(download).unwrap(), Command::VoiceModelDownload { machine: None, .. }));

        let dir = tempfile::tempdir().unwrap();
        let models = Models::with_url(catalog::GGML_MODELS, dir.path().to_path_buf(), None, true, None).view();
        let event = serde_json::to_value(Event::VoiceModels { machine: None, models }).unwrap();
        assert_eq!(
            (&event["type"], &event["machine"], &event["device"]),
            (&"voice_models".into(), &json_null(), &"auto".into())
        );
        let turbo = event["models"].as_array().unwrap().iter().find(|model| model["id"] == "large-v3-turbo").unwrap();
        assert_eq!(
            (&turbo["status"], &turbo["selected"], &turbo["error"]),
            (&"missing".into(), &true.into(), &json_null())
        );
        let settings = serde_json::to_value(Event::VoiceSettings { settings: Settings::default() }).unwrap();
        assert_eq!(
            (&settings["type"], &settings["target"], &settings["language"]),
            (&"voice_settings".into(), &json_null(), &"auto".into())
        );
    }

    fn json_null() -> serde_json::Value {
        serde_json::Value::Null
    }

    /// Hears what it is given and answers how many samples came.
    struct Counting;

    impl motile_voice::Transcriber for Counting {
        fn load(&self, _: &Path, _: bool) -> anyhow::Result<()> {
            Ok(())
        }

        fn transcribe(&self, _: &Path, _: bool, samples: &[f32], options: &Options) -> anyhow::Result<String> {
            let said = format!("uh, motel {} {}", samples.len(), options.prompt.clone().unwrap_or_default());
            Ok(said)
        }

        fn unload(&self) {}

        fn is_loaded(&self) -> bool {
            false
        }
    }

    fn models_with_a_file(dir: &Path) -> Arc<Models> {
        let file = dir.join("model.bin");
        std::fs::write(&file, b"whisper").unwrap();
        let engine: Arc<dyn motile_voice::Transcriber> = Arc::new(Counting);
        let models = Models::with_url(catalog::GGML_MODELS, dir.join("voice"), Some(engine), true, None);
        models.set(None, None, Some(false));
        models.use_existing(file.to_str().unwrap()).unwrap();
        models
    }

    fn pcm(samples: &[f32]) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(motile_protocol::voice::pcm_bytes(samples))
    }

    #[tokio::test]
    #[cfg_attr(target_vendor = "apple", ignore = "Apple's clients write out dictation on the device themselves")]
    async fn a_device_dictation_is_resampled_written_out_and_polished() {
        let dir = tempfile::tempdir().unwrap();
        let models = models_with_a_file(dir.path());
        let sessions = Sessions::default();
        let settings = Settings { remove_fillers: true, ..Settings::default() };
        let words = vec![VoiceWord { term: "Motile".into(), aliases: vec!["motel".into()] }];
        let route = Route::Device(models);
        let polish = Some(Polish { words, writer: None });
        let id = start(&sessions, route, &settings, polish, 48_000, |_| {}).unwrap();

        let tone: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        for _ in 0..10 {
            audio(&sessions, &id, &pcm(&tone)).unwrap();
        }
        let written = finish(sessions.clone(), id.clone(), settings, None, |_| {}).await.unwrap();

        assert_eq!(written, Written::heard("Motile 16000 Motile".into()));
        assert!(lock(&sessions).is_empty());
    }

    #[tokio::test]
    async fn silence_writes_nothing_when_it_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let models = models_with_a_file(dir.path());
        let sessions = Sessions::default();
        let settings = Settings::default();
        let started = start(&sessions, Route::Device(models), &settings, None, 16_000, |_| {});
        if cfg!(target_vendor = "apple") {
            return assert!(started.is_err(), "Apple's clients write out dictation on the device themselves");
        }
        let id = started.unwrap();
        audio(&sessions, &id, &pcm(&[0.0; 16_000])).unwrap();

        let written = finish(sessions.clone(), id, settings, None, |_| panic!("nothing to write out")).await.unwrap();
        assert_eq!(written, Written::default());
        assert!(audio(&sessions, "gone", &pcm(&[0.0])).is_err());
    }
}
