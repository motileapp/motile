//! Voice input as the core says it stands: where dictation writes out (this device, a server, or a
//! cloud provider through a server), each machine's Whisper models, each server's providers, and the
//! settings the core applies to what is heard. The core's `voice_*` commands are sent as their JSON,
//! the one thing the clients and the core agree on.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::*;
use motile_core::api::Command;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ComposerScope, Reply, Store};
use crate::dictation::{self, MICROPHONES, Recorder};
use crate::models::THIS_DEVICE;

/// How long the sidebar says a model is ready.
const READY_FOR: Duration = Duration::from_secs(4);
/// How long Test Microphone records before it plays it back, and Test Model before it writes it out.
const MIC_TEST: Duration = Duration::from_secs(10);
const MODEL_TEST: Duration = Duration::from_secs(5);
/// The model a machine downloads when none is chosen yet.
const DEFAULT_MODEL: &str = "large-v3-turbo";
/// How many words the personal and the project's dictionaries hold together.
pub const MAX_WORDS: usize = 100;
/// The cloud providers, by the core's ids, with their names.
pub const PROVIDERS: [(&str, &str); 4] =
    [("openai", "OpenAI"), ("grok", "Grok"), ("openrouter", "OpenRouter"), ("elevenlabs", "ElevenLabs")];

/// Where the audio goes to be written out.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Device,
    Server { server: String },
    Cloud { server: String, provider: String },
}

impl Target {
    /// The machine whose own model writes it out: `Some(None)` for this device.
    pub fn machine(&self) -> Option<Option<String>> {
        match self {
            Target::Device => Some(None),
            Target::Server { server } => Some(Some(server.clone())),
            Target::Cloud { .. } => None,
        }
    }

    /// The server the audio goes to.
    pub fn server(&self) -> Option<&str> {
        match self {
            Target::Device => None,
            Target::Server { server } | Target::Cloud { server, .. } => Some(server),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutMode {
    /// A tap toggles, a hold is push-to-talk.
    #[default]
    Auto,
    Hold,
    Toggle,
}

impl ShortcutMode {
    pub const ALL: [ShortcutMode; 3] = [ShortcutMode::Auto, ShortcutMode::Hold, ShortcutMode::Toggle];

    pub fn label(self) -> &'static str {
        match self {
            ShortcutMode::Auto => "Auto",
            ShortcutMode::Hold => "Hold",
            ShortcutMode::Toggle => "Toggle",
        }
    }
}

/// A word the engines get wrong: the term, and what they write for it instead.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Word {
    pub term: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct VoiceSettings {
    pub target: Option<Target>,
    /// `auto` or a BCP 47 language.
    pub language: String,
    pub translate: bool,
    pub skip_silence: bool,
    pub remove_fillers: bool,
    pub cleanup: bool,
    pub correction_cue: Option<String>,
    pub shortcut_mode: ShortcutMode,
    /// The kinds of microphone, the one used first.
    pub microphones: Vec<String>,
    pub words: Vec<Word>,
}

impl VoiceSettings {
    /// Every kind of microphone, in the order the user ranked them.
    pub fn ranked_microphones(&self) -> Vec<String> {
        let mut ranked: Vec<String> = self
            .microphones
            .iter()
            .filter(|kind| MICROPHONES.iter().any(|(known, _)| known == kind))
            .cloned()
            .collect();
        for (kind, _) in MICROPHONES {
            if !ranked.iter().any(|known| known == kind) {
                ranked.push(kind.to_string());
            }
        }
        ranked
    }
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            target: None,
            language: "auto".into(),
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

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelStatus {
    #[default]
    Missing,
    Downloading,
    Ready,
    Failed,
}

#[derive(Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// What it understands; none for every language.
    pub languages: Vec<String>,
    pub size: u64,
    pub status: ModelStatus,
    pub received: u64,
    pub error: Option<String>,
    pub selected: bool,
}

impl Model {
    pub fn fraction(&self) -> f64 {
        if self.size == 0 {
            return 0.;
        }
        (self.received as f64 / self.size as f64).min(1.)
    }

    pub fn speaks(&self, language: &str) -> bool {
        language == "auto" || self.languages.is_empty() || self.languages.iter().any(|known| known == language)
    }
}

/// Where a machine runs its model.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Compute {
    #[default]
    Auto,
    Gpu,
    Cpu,
}

/// A machine's Whisper models and how it runs them.
#[derive(Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Models {
    pub machine: Option<String>,
    pub supported: bool,
    pub models: Vec<Model>,
    pub device: Compute,
    pub idle_unload_secs: u64,
    pub streaming: bool,
    pub loaded: bool,
}

impl Models {
    /// The model it writes out with, or would download first.
    pub fn chosen(&self) -> Option<&Model> {
        self.models
            .iter()
            .find(|model| model.selected)
            .or_else(|| self.models.iter().find(|model| model.id == DEFAULT_MODEL))
            .or_else(|| self.models.first())
    }
}

#[derive(Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Provider {
    pub id: String,
    pub configured: bool,
    pub model: Option<String>,
    pub models: Vec<String>,
}

pub fn provider_name(id: &str) -> &str {
    PROVIDERS.iter().find(|(known, _)| *known == id).map_or(id, |(_, name)| name)
}

/// A cloud provider's logo, each a share of its square that looks as large as OpenAI's.
pub fn provider_symbol(id: &str) -> &'static str {
    match id {
        "openai" => "icons/openai.svg",
        "grok" => "icons/grok.svg",
        "openrouter" => "icons/openrouter.svg",
        "elevenlabs" => "icons/elevenlabs.svg",
        _ => "cloud",
    }
}

/// How dictation stands with where it writes out.
#[derive(Clone, PartialEq, Debug)]
pub enum Readiness {
    Ready,
    /// Nowhere is chosen and this device can't write it out itself.
    Unchosen,
    /// The machine has no model yet; it downloads this one first.
    Missing(Option<String>, Model),
    Downloading(Option<String>, Model),
    Failed(Option<String>, Model),
    /// The server it goes to isn't connected.
    Offline(String),
    /// The server doesn't run voice, or has no key for the provider.
    Unavailable,
}

#[derive(Default)]
pub struct Voice {
    pub settings: VoiceSettings,
    /// Each machine's models, `None` for this device's own.
    pub models: HashMap<Option<String>, Models>,
    pub providers: HashMap<String, Vec<Provider>>,
    /// The dictionaries of the projects, by server and project.
    pub project_words: HashMap<(String, String), Vec<Word>>,
    /// The machine whose model just finished downloading, which the sidebar says for a moment.
    pub just_ready: Option<Option<String>>,
    /// The microphones connected, by name and kind, as the settings last read them.
    pub microphones: Vec<(String, Option<&'static str>)>,
    pub mic_test: Option<MicTest>,
    pub model_test: Option<ModelTest>,
    _ready: Option<Task<()>>,
}

pub enum MicTest {
    Recording(Recorder, Instant),
    /// The recording plays back while the stream is kept.
    Playing {
        _stream: cpal::Stream,
    },
}

pub enum ModelTest {
    Recording(Recorder, Instant),
    Transcribing,
    Heard(Result<String, String>),
}

impl Voice {
    /// Where dictation writes out: the user's choice, or this device when it can.
    pub fn target(&self) -> Option<Target> {
        self.settings.target.clone().or_else(|| self.device_supported().then_some(Target::Device))
    }

    pub fn device_supported(&self) -> bool {
        self.models.get(&None).is_some_and(|models| models.supported)
    }

    /// Somewhere can write out what is said, which the microphone shows for.
    pub fn offered(&self) -> bool {
        self.models.values().any(|models| models.supported)
            || self.providers.values().flatten().any(|provider| provider.configured)
    }

    /// The machines that run models, this device first.
    pub fn machines(&self) -> Vec<Option<String>> {
        let mut machines: Vec<Option<String>> =
            self.models.iter().filter(|(_, models)| models.supported).map(|(machine, _)| machine.clone()).collect();
        machines.sort();
        machines
    }

    /// The model being downloaded or failed on the machine dictation writes out on.
    pub fn download(&self) -> Option<(Option<String>, &Model)> {
        let machine = self.target()?.machine()?;
        let model = self.models.get(&machine)?.chosen()?;
        matches!(model.status, ModelStatus::Downloading | ModelStatus::Failed).then_some((machine, model))
    }

    pub fn shows_row(&self) -> bool {
        self.download().is_some() || self.just_ready.is_some()
    }

    pub fn words_left(&self, project: Option<&(String, String)>) -> usize {
        let project = project.and_then(|key| self.project_words.get(key)).map_or(0, Vec::len);
        MAX_WORDS.saturating_sub(self.settings.words.len() + project)
    }
}

impl Store {
    /// What the core says of voice, as its `voice_*` events.
    pub(super) fn apply_voice(&mut self, event: Value, cx: &mut Context<Self>) {
        let kind = event["type"].as_str().unwrap_or_default().to_string();
        let voice = &mut self.voice;
        match kind.as_str() {
            "voice_settings" => voice.settings = serde_json::from_value(event).unwrap_or_default(),
            "voice_models" => {
                let Ok(models) = serde_json::from_value::<Models>(event) else { return };
                let was = voice.models.get(&models.machine).and_then(Models::chosen).map(|model| model.status);
                let now = models.chosen().map(|model| model.status);
                let finished = was == Some(ModelStatus::Downloading) && now == Some(ModelStatus::Ready);
                let machine = models.machine.clone();
                voice.models.insert(machine.clone(), models);
                if finished {
                    voice.just_ready = Some(machine);
                    voice._ready = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(READY_FOR).await;
                        let _ = this.update(cx, |store, cx| {
                            store.voice.just_ready = None;
                            cx.notify();
                        });
                    }));
                }
            }
            "voice_providers" => {
                let server = event["server"].as_str().unwrap_or_default().to_string();
                let providers = serde_json::from_value(event["providers"].clone()).unwrap_or_default();
                voice.providers.insert(server, providers);
            }
            "voice_project_words" => {
                let key = (
                    event["server"].as_str().unwrap_or_default().to_string(),
                    event["project"].as_str().unwrap_or_default().to_string(),
                );
                let words = serde_json::from_value(event["words"].clone()).unwrap_or_default();
                voice.project_words.insert(key, words);
            }
            "voice_text" => self.hear_dictation(&event["session"], event["text"].as_str().unwrap_or_default()),
            "voice_phase" => self.heard_dictation_phase(&event["session"], event["phase"].as_str().unwrap_or_default()),
            _ => {}
        }
    }

    /// Sends a `voice_*` command the core takes as JSON.
    pub fn voice_command(&mut self, command: Value) -> u64 {
        let Some(command) = self.voice_parse(command) else { return 0 };
        self.send(command)
    }

    pub fn voice_ask(&mut self, command: Value, then: impl FnOnce(&mut Store, Reply, &mut Context<Store>) + 'static) {
        let Some(command) = self.voice_parse(command) else { return };
        self.ask(command, then);
    }

    fn voice_parse(&mut self, command: Value) -> Option<Command> {
        match serde_json::from_value(command) {
            Ok(command) => Some(command),
            Err(error) => {
                tracing::warn!("the core doesn't take this voice command: {error}");
                self.fail("Dictation needs a newer version of Motile.");
                None
            }
        }
    }

    /// Changes the settings here at once and has the core keep them.
    pub fn set_voice(&mut self, change: impl FnOnce(&mut VoiceSettings)) {
        change(&mut self.voice.settings);
        let Ok(Value::Object(mut settings)) = serde_json::to_value(&self.voice.settings) else { return };
        settings.insert("type".into(), "voice_set".into());
        self.voice_command(Value::Object(settings));
    }

    pub fn set_project_words(&mut self, server: &str, project: &str, words: Vec<Word>) {
        self.voice.project_words.insert((server.to_string(), project.to_string()), words.clone());
        self.voice_command(
            json!({ "type": "voice_project_words", "server": server, "project": project, "words": words }),
        );
    }

    /// `voice_model_download`, `_cancel`, `_remove` or `_use` of one machine's model.
    pub fn voice_model(&mut self, action: &str, machine: &Option<String>, model: &str) {
        self.voice_command(json!({ "type": format!("voice_model_{action}"), "machine": machine, "model": model }));
    }

    /// Downloads the model of the machine dictation writes out on, after choosing it when it wasn't.
    pub fn download_voice_model(&mut self) {
        let Some(target) = self.voice.target() else { return };
        if self.voice.settings.target.is_none() {
            self.set_voice(|settings| settings.target = Some(target.clone()));
        }
        let Some(machine) = target.machine() else { return };
        let Some(model) = self.voice.models.get(&machine).and_then(Models::chosen).map(|model| model.id.clone()) else {
            return;
        };
        self.voice_model("download", &machine, &model);
    }

    pub fn cancel_voice_download(&mut self) {
        let Some((machine, model)) = self.voice.download().map(|(machine, model)| (machine, model.id.clone())) else {
            return;
        };
        self.voice_model("cancel", &machine, &model);
    }

    pub fn retry_voice_download(&mut self) {
        let Some((machine, model)) = self.voice.download().map(|(machine, model)| (machine, model.id.clone())) else {
            return;
        };
        self.voice_model("download", &machine, &model);
    }

    pub fn use_existing_voice_model(&mut self, machine: &Option<String>, path: String) {
        self.voice_command(json!({ "type": "voice_model_use_existing", "machine": machine, "path": path }));
    }

    pub fn unload_voice_model(&mut self, machine: &Option<String>) {
        self.voice_command(json!({ "type": "voice_model_unload", "machine": machine }));
    }

    /// Changes how a machine runs its model: `device`, `idle_unload_secs` or `streaming`.
    pub fn set_voice_models(&mut self, machine: &Option<String>, field: &str, value: Value) {
        if let Some(models) = self.voice.models.get_mut(machine) {
            match field {
                "device" => models.device = serde_json::from_value(value.clone()).unwrap_or_default(),
                "idle_unload_secs" => models.idle_unload_secs = value.as_u64().unwrap_or_default(),
                "streaming" => models.streaming = value.as_bool().unwrap_or_default(),
                _ => {}
            }
        }
        self.voice_command(json!({ "type": "voice_model_settings", "machine": machine, field: value }));
    }

    pub fn set_voice_provider(&mut self, server: &str, provider: &str, key: Option<String>, model: Option<String>) {
        let mut command = json!({ "type": "voice_provider_set", "server": server, "provider": provider });
        if let Some(key) = key {
            command["key"] = key.into();
        }
        if let Some(model) = model {
            command["model"] = model.into();
        }
        self.voice_command(command);
    }

    /// How dictation stands with where it writes out.
    pub fn voice_readiness(&self) -> Readiness {
        let voice = &self.voice;
        let Some(target) = voice.target() else { return Readiness::Unchosen };
        if let Some(server) = target.server()
            && !self.server(Some(server)).is_some_and(|server| server.connected())
        {
            return Readiness::Offline(server.to_string());
        }
        let Some(machine) = target.machine() else {
            let Target::Cloud { server, provider } = &target else { return Readiness::Unavailable };
            let configured = voice
                .providers
                .get(server)
                .is_some_and(|providers| providers.iter().any(|known| &known.id == provider && known.configured));
            return if configured { Readiness::Ready } else { Readiness::Unavailable };
        };
        let Some(model) = voice.models.get(&machine).filter(|models| models.supported).and_then(Models::chosen) else {
            return Readiness::Unavailable;
        };
        match model.status {
            ModelStatus::Ready => Readiness::Ready,
            ModelStatus::Missing => Readiness::Missing(machine, model.clone()),
            ModelStatus::Downloading => Readiness::Downloading(machine, model.clone()),
            ModelStatus::Failed => Readiness::Failed(machine, model.clone()),
        }
    }

    /// Where a machine is, as people read it: this device, or the server's name.
    pub fn machine_name(&self, machine: &Option<String>) -> String {
        match machine {
            None => THIS_DEVICE.to_string(),
            Some(server) => self.server_name(server),
        }
    }

    /// A machine's icon: this device's monitor, or the server's own.
    pub fn machine_symbol(&self, machine: &Option<String>) -> &'static str {
        match machine {
            None => "monitor",
            Some(server) => self.server_symbol(server),
        }
    }

    pub fn server_symbol(&self, server: &str) -> &'static str {
        self.server(Some(server)).map_or("server", |server| server.icon)
    }

    /// Where the audio goes, as its icon: the machine that writes it out, or the provider's logo.
    pub fn target_symbol(&self, target: &Target) -> &'static str {
        match target {
            Target::Device => self.machine_symbol(&None),
            Target::Server { server } => self.server_symbol(server),
            Target::Cloud { provider, .. } => provider_symbol(provider),
        }
    }

    pub fn server_name(&self, server: &str) -> String {
        self.server(Some(server)).map_or_else(|| "its server".to_string(), |server| server.short_name.clone())
    }

    /// Where the audio goes, as the destination picker names it.
    pub fn target_name(&self, target: &Target) -> String {
        match target {
            Target::Device => format!("On {THIS_DEVICE}"),
            Target::Server { server } => format!("On {}", self.server_name(server)),
            Target::Cloud { server, provider } => {
                format!("{} with the key on {}", provider_name(provider), self.server_name(server))
            }
        }
    }

    /// Every place the audio can go.
    pub fn voice_targets(&self) -> Vec<Target> {
        let voice = &self.voice;
        let mut targets: Vec<Target> = voice
            .machines()
            .into_iter()
            .map(|machine| match machine {
                None => Target::Device,
                Some(server) => Target::Server { server },
            })
            .collect();
        let mut servers: Vec<&String> = voice.providers.keys().collect();
        servers.sort();
        for server in servers {
            for provider in voice.providers[server].iter().filter(|provider| provider.configured) {
                targets.push(Target::Cloud { server: server.clone(), provider: provider.id.clone() });
            }
        }
        targets
    }

    /// Whether a connected server takes dictations, and so can clean them up.
    pub fn can_clean_up_dictation(&self) -> bool {
        self.servers.iter().any(|server| {
            server.connected() && self.voice.models.get(&Some(server.id.clone())).is_some_and(|models| models.supported)
        })
    }

    /// The project the composer's dictation takes its dictionary from, as the core names it.
    pub fn voice_project(&self, scope: &ComposerScope) -> Option<Value> {
        let project = self.composer_project(scope).filter(|project| !project.no_project)?;
        Some(json!({ "server": project.server_id, "project": project.id }))
    }

    /// Asks the server for the project's dictionary, which comes as a `voice_project_words` event.
    pub fn fetch_project_words(&mut self, server: &str, project: &str) {
        self.voice_command(json!({ "type": "voice_project_words_get", "server": server, "project": project }));
    }

    /// Reads which microphones are connected, off the main thread.
    pub fn read_microphones(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let microphones = cx.background_spawn(async move { dictation::microphones() }).await;
            let _ = this.update(cx, |store, cx| {
                store.voice.microphones = microphones;
                cx.notify();
            });
        })
        .detach();
    }

    /// Records ten seconds and plays them back, or stops either.
    pub fn test_microphone(&mut self, cx: &mut Context<Self>) {
        if self.voice.mic_test.take().is_some() {
            return;
        }
        let started = Instant::now();
        let recorder = self.record(cx, move |store, error| {
            if matches!(store.voice.mic_test, Some(MicTest::Recording(_, at)) if at == started) {
                store.voice.mic_test = None;
                store.fail(error);
            }
        });
        self.voice.mic_test = Some(MicTest::Recording(recorder, started));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MIC_TEST).await;
            let played = this.update(cx, |store, cx| {
                let Some(MicTest::Recording(recorder, _)) = store.voice.mic_test.take() else { return None };
                let samples = recorder.stop();
                let length = Duration::from_secs_f64(samples.len() as f64 / dictation::RATE as f64);
                match dictation::play_back(samples) {
                    Ok(stream) => store.voice.mic_test = Some(MicTest::Playing { _stream: stream }),
                    Err(error) => store.fail(error),
                }
                cx.notify();
                Some(length)
            });
            let Ok(Some(length)) = played else { return };
            cx.background_executor().timer(length).await;
            let _ = this.update(cx, |store, cx| {
                if matches!(store.voice.mic_test, Some(MicTest::Playing { .. })) {
                    store.voice.mic_test = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Records a few seconds and shows what the chosen destination heard, as it is, without the
    /// dictionary or cleanup.
    pub fn test_voice_model(&mut self, cx: &mut Context<Self>) {
        if let Some(ModelTest::Recording(..)) = self.voice.model_test {
            return self.finish_model_test();
        }
        let started = Instant::now();
        let recorder = self.record(cx, move |store, error| {
            if matches!(store.voice.model_test, Some(ModelTest::Recording(_, at)) if at == started) {
                store.voice.model_test = None;
                store.fail(error);
            }
        });
        self.voice.model_test = Some(ModelTest::Recording(recorder, started));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MODEL_TEST).await;
            let _ = this.update(cx, |store, cx| {
                store.finish_model_test();
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_model_test(&mut self) {
        let Some(ModelTest::Recording(recorder, _)) = self.voice.model_test.take() else { return };
        let Some(target) = self.voice.target() else {
            self.voice.model_test = Some(ModelTest::Heard(Err("Choose where dictation writes out first.".into())));
            return;
        };
        let samples = recorder.stop();
        self.voice.model_test = Some(ModelTest::Transcribing);
        let start = json!({ "type": "voice_start", "target": target, "sample_rate": dictation::RATE, "raw": true });
        self.voice_ask(start, move |store, reply, _| {
            let session = match reply {
                Ok(reply) => reply["session"].clone(),
                Err(error) => return store.voice.model_test = Some(ModelTest::Heard(Err(error.message))),
            };
            let pcm = dictation::pcm(&samples);
            store.voice_command(json!({ "type": "voice_audio", "session": session, "pcm": pcm }));
            store.voice_ask(json!({ "type": "voice_finish", "session": session }), |store, reply, _| {
                let heard = reply.map(|reply| reply["text"].as_str().unwrap_or_default().to_string());
                store.voice.model_test = Some(ModelTest::Heard(heard.map_err(|error| error.message)));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Model, Models, ShortcutMode, Target, VoiceSettings};

    #[test]
    fn targets_read_and_write_as_the_core_says_them() {
        let cloud = Target::Cloud { server: "s1".into(), provider: "openai".into() };
        assert_eq!(
            serde_json::to_value(&cloud).unwrap(),
            json!({ "kind": "cloud", "server": "s1", "provider": "openai" })
        );
        assert_eq!(serde_json::from_value::<Target>(json!({ "kind": "device" })).unwrap(), Target::Device);
        assert_eq!(cloud.machine(), None);
        assert_eq!(Target::Server { server: "s1".into() }.machine(), Some(Some("s1".into())));
    }

    #[test]
    fn a_machine_downloads_the_model_it_chose_else_large_v3_turbo() {
        let model = |id: &str, selected| Model { id: id.into(), selected, ..Model::default() };
        let mut models =
            Models { models: vec![model("tiny", false), model("large-v3-turbo", false)], ..Models::default() };
        assert_eq!(models.chosen().map(|model| model.id.as_str()), Some("large-v3-turbo"));
        models.models[0].selected = true;
        assert_eq!(models.chosen().map(|model| model.id.as_str()), Some("tiny"));
    }

    #[test]
    fn settings_missing_from_the_event_keep_their_defaults() {
        let settings: VoiceSettings = serde_json::from_value(
            json!({ "type": "voice_settings", "shortcut_mode": "hold", "cleanup": true, "correction_cue": null }),
        )
        .unwrap();
        assert_eq!(settings.shortcut_mode, ShortcutMode::Hold);
        assert!(settings.cleanup && settings.skip_silence);
        assert_eq!(settings.language, "auto");
    }

    #[test]
    fn the_kinds_of_microphone_not_ranked_yet_come_last() {
        let settings =
            VoiceSettings { microphones: vec!["bluetooth".into(), "car_play".into()], ..VoiceSettings::default() };
        assert_eq!(settings.ranked_microphones(), ["bluetooth", "built_in", "wired"]);
    }
}
