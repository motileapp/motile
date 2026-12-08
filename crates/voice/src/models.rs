//! A machine's voice models: which are here, downloading them, the one selected, and running it.
//! What changes is told through `watch`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::voice::{Device, ModelStatus, VoiceModel, VoiceModels};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::catalog::{self, Model};
use crate::download;

/// The model a file the user pointed at is listed as.
pub const EXISTING: &str = "existing";
const SETTINGS: &str = "settings.json";

/// How a recording is to be written out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// A BCP 47 code; `None` finds out.
    pub language: Option<String>,
    pub translate: bool,
    /// Words to expect.
    pub prompt: Option<String>,
    /// A quick pass while the recording goes on, rather than the last one.
    pub preview: bool,
}

/// What runs a model.
pub trait Transcriber: Send + Sync {
    fn load(&self, path: &Path, gpu: bool) -> anyhow::Result<()>;
    fn transcribe(&self, path: &Path, gpu: bool, samples: &[f32], options: &Options) -> anyhow::Result<String>;
    fn unload(&self);
    fn is_loaded(&self) -> bool;
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    selected: Option<String>,
    existing: Option<String>,
    device: Device,
    idle_unload_secs: u64,
    streaming: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { selected: None, existing: None, device: Device::Auto, idle_unload_secs: 180, streaming: true }
    }
}

struct Progress {
    status: ModelStatus,
    received: u64,
    error: Option<String>,
}

pub struct Models {
    catalog: &'static [Model],
    dir: PathBuf,
    /// Where the models are fetched from in place of Hugging Face.
    url: Option<String>,
    supported: bool,
    settings: Mutex<Settings>,
    progress: Mutex<HashMap<&'static str, Progress>>,
    downloads: Mutex<HashMap<&'static str, AbortHandle>>,
    engine: Option<Arc<dyn Transcriber>>,
    used: Mutex<Instant>,
    gpu_failed: AtomicBool,
    told: watch::Sender<VoiceModels>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Models {
    /// The models of `catalog` in `dir`, run by `engine`. `MOTILE_DICTATION_URL` fetches them from
    /// another place.
    pub fn new(
        catalog: &'static [Model],
        dir: PathBuf,
        engine: Option<Arc<dyn Transcriber>>,
        supported: bool,
    ) -> Arc<Self> {
        let url = std::env::var("MOTILE_DICTATION_URL").ok().filter(|url| !url.is_empty());
        Self::with_url(catalog, dir, engine, supported, url)
    }

    pub fn with_url(
        catalog: &'static [Model],
        dir: PathBuf,
        engine: Option<Arc<dyn Transcriber>>,
        supported: bool,
        url: Option<String>,
    ) -> Arc<Self> {
        let settings = std::fs::read(dir.join(SETTINGS))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let placeholder = VoiceModels {
            supported,
            models: Vec::new(),
            device: Device::Auto,
            idle_unload_secs: 0,
            streaming: false,
            loaded: false,
        };
        let models = Arc::new(Self {
            catalog,
            dir,
            url,
            supported,
            settings: Mutex::new(settings),
            progress: Mutex::default(),
            downloads: Mutex::default(),
            engine,
            used: Mutex::new(Instant::now()),
            gpu_failed: AtomicBool::new(false),
            told: watch::channel(placeholder).0,
        });
        models.publish();
        models
    }

    /// The models as they are now, then each change.
    pub fn watch(&self) -> watch::Receiver<VoiceModels> {
        self.told.subscribe()
    }

    pub fn view(&self) -> VoiceModels {
        let settings = lock(&self.settings).clone();
        let selected = self.selected_id();
        let selected = selected.as_str();
        let progress = lock(&self.progress);
        let mut models: Vec<VoiceModel> = self
            .catalog
            .iter()
            .map(|model| {
                let ready = download::is_complete(model, &self.dir);
                let (status, received, error) = match (ready, progress.get(model.id)) {
                    (true, _) => (ModelStatus::Ready, model.size(), None),
                    (false, Some(shown)) => (shown.status, shown.received, shown.error.clone()),
                    (false, None) => (ModelStatus::Missing, download::received(model, &self.dir), None),
                };
                VoiceModel {
                    id: model.id.to_string(),
                    name: model.name.to_string(),
                    languages: model.languages.iter().map(|code| code.to_string()).collect(),
                    size: model.size(),
                    status,
                    received,
                    error,
                    selected: model.id == selected,
                    path: ready.then(|| download::entry_path(model, &self.dir).to_string_lossy().into_owned()),
                }
            })
            .collect();
        if let Some(existing) = &settings.existing {
            let size = std::fs::metadata(existing).ok().filter(|meta| meta.is_file()).map(|meta| meta.len());
            let name = Path::new(existing).file_name().map(|name| name.to_string_lossy().into_owned());
            models.push(VoiceModel {
                id: EXISTING.to_string(),
                name: name.unwrap_or_else(|| existing.clone()),
                languages: Vec::new(),
                size: size.unwrap_or(0),
                status: if size.is_some() { ModelStatus::Ready } else { ModelStatus::Failed },
                received: size.unwrap_or(0),
                error: size.is_none().then(|| "The file is no longer there.".to_string()),
                selected: selected == EXISTING,
                path: Some(existing.clone()),
            });
        }
        VoiceModels {
            supported: self.supported,
            models,
            device: settings.device,
            idle_unload_secs: settings.idle_unload_secs,
            streaming: settings.streaming,
            loaded: self.engine.as_ref().is_some_and(|engine| engine.is_loaded()),
        }
    }

    fn publish(&self) {
        let view = self.view();
        self.told.send_if_modified(|told| {
            let changed = *told != view;
            *told = view;
            changed
        });
    }

    fn save(&self) {
        let settings = lock(&self.settings).clone();
        let _ = std::fs::create_dir_all(&self.dir);
        if let Err(error) =
            std::fs::write(self.dir.join(SETTINGS), serde_json::to_vec_pretty(&settings).unwrap_or_default())
        {
            tracing::warn!("couldn't keep the voice settings: {error}");
        }
    }

    fn model(&self, id: &str) -> anyhow::Result<&'static Model> {
        self.catalog.iter().find(|model| model.id == id).with_context(|| format!("There is no model {id:?}."))
    }

    pub fn streaming(&self) -> bool {
        lock(&self.settings).streaming
    }

    /// Starts fetching the model, or goes on from where the last attempt stopped.
    pub fn download(self: &Arc<Self>, id: &str) -> anyhow::Result<()> {
        let model = self.model(id)?;
        if lock(&self.downloads).get(model.id).is_some_and(|task| !task.is_finished()) {
            return Ok(());
        }
        if download::is_complete(model, &self.dir) {
            self.publish();
            return Ok(());
        }
        let received = download::received(model, &self.dir);
        let downloading = Progress { status: ModelStatus::Downloading, received, error: None };
        lock(&self.progress).insert(model.id, downloading);
        self.publish();
        let this = self.clone();
        let url = self.url.clone().unwrap_or_else(|| model.url.to_string());
        let task = tokio::spawn(async move {
            let progress = |received| {
                if let Some(shown) = lock(&this.progress).get_mut(model.id) {
                    shown.received = received;
                }
                this.publish();
            };
            let result = download::fetch(model, &url, &this.dir, progress).await;
            match result {
                Ok(()) => {
                    lock(&this.progress).remove(model.id);
                }
                Err(error) => {
                    tracing::warn!(model = model.id, "couldn't download the dictation model: {error:#}");
                    let received = download::received(model, &this.dir);
                    let failed =
                        Progress { status: ModelStatus::Failed, received, error: Some(download::failure_text(&error)) };
                    lock(&this.progress).insert(model.id, failed);
                }
            }
            this.publish();
        });
        lock(&self.downloads).insert(model.id, task.abort_handle());
        Ok(())
    }

    /// Stops fetching the model and removes what came of it. A model that is here stays.
    pub fn cancel(&self, id: &str) -> anyhow::Result<()> {
        let model = self.model(id)?;
        if let Some(task) = lock(&self.downloads).remove(model.id) {
            task.abort();
        }
        lock(&self.progress).remove(model.id);
        if !download::is_complete(model, &self.dir) {
            download::remove(model, &self.dir);
        }
        self.publish();
        Ok(())
    }

    /// Removes the model from this machine; the file the user pointed at is only forgotten.
    pub fn remove(&self, id: &str) -> anyhow::Result<()> {
        if self.selected_id() == id {
            self.unload();
        }
        if id == EXISTING {
            let mut settings = lock(&self.settings);
            settings.existing = None;
            if settings.selected.as_deref() == Some(EXISTING) {
                settings.selected = None;
            }
        } else {
            let model = self.model(id)?;
            if let Some(task) = lock(&self.downloads).remove(model.id) {
                task.abort();
            }
            lock(&self.progress).remove(model.id);
            download::remove(model, &self.dir);
        }
        self.save();
        self.publish();
        Ok(())
    }

    /// Selects a model that is here.
    pub fn use_model(&self, id: &str) -> anyhow::Result<()> {
        let ready = match id {
            EXISTING => {
                self.view().models.iter().any(|model| model.id == EXISTING && model.status == ModelStatus::Ready)
            }
            id => download::is_complete(self.model(id)?, &self.dir),
        };
        if !ready {
            bail!("Download the model first.");
        }
        if self.selected_id() != id {
            self.unload();
        }
        lock(&self.settings).selected = Some(id.to_string());
        self.save();
        self.publish();
        Ok(())
    }

    /// Selects a Whisper file on this machine.
    pub fn use_existing(&self, path: &str) -> anyhow::Result<()> {
        let path = path.trim();
        if !Path::new(path).is_absolute() || !std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
            bail!("There is no file at {path}.");
        }
        self.unload();
        {
            let mut settings = lock(&self.settings);
            settings.existing = Some(path.to_string());
            settings.selected = Some(EXISTING.to_string());
        }
        self.save();
        self.publish();
        Ok(())
    }

    /// Frees the memory the model takes.
    pub fn unload(&self) {
        if let Some(engine) = &self.engine {
            engine.unload();
        }
        self.publish();
    }

    pub fn set(&self, device: Option<Device>, idle_unload_secs: Option<u64>, streaming: Option<bool>) {
        let moved = {
            let mut settings = lock(&self.settings);
            let moved = device.is_some_and(|device| device != settings.device);
            settings.device = device.unwrap_or(settings.device);
            settings.idle_unload_secs = idle_unload_secs.unwrap_or(settings.idle_unload_secs);
            settings.streaming = streaming.unwrap_or(settings.streaming);
            moved
        };
        if moved {
            self.gpu_failed.store(false, Ordering::Relaxed);
            self.unload();
        }
        self.save();
        self.publish();
    }

    fn selected_id(&self) -> String {
        let default = self.catalog.iter().find(|model| model.id == catalog::DEFAULT).or(self.catalog.first());
        let default = default.map(|model| model.id.to_string()).unwrap_or_default();
        lock(&self.settings).selected.clone().unwrap_or(default)
    }

    /// The selected model's file, when it is here.
    pub fn selected_path(&self) -> Option<PathBuf> {
        let id = self.selected_id();
        let model = self.view().models.into_iter().find(|model| model.id == id)?;
        model.path.filter(|_| model.status == ModelStatus::Ready).map(PathBuf::from)
    }

    /// Loads the selected model, so that the next transcription starts at once.
    pub async fn prepare(self: &Arc<Self>) -> anyhow::Result<()> {
        let (engine, path) = self.runnable()?;
        let this = self.clone();
        let loaded = tokio::task::spawn_blocking(move || this.on_device(|gpu| engine.load(&path, gpu))).await?;
        self.publish();
        self.unload_later();
        loaded
    }

    /// Writes out samples at `audio::SAMPLE_RATE` with the selected model. One at a time: the others
    /// wait.
    pub async fn transcribe(self: &Arc<Self>, samples: Vec<f32>, options: Options) -> anyhow::Result<String> {
        let (engine, path) = self.runnable()?;
        let this = self.clone();
        let written = tokio::task::spawn_blocking(move || {
            this.on_device(|gpu| engine.transcribe(&path, gpu, &samples, &options))
        })
        .await?;
        self.publish();
        self.unload_later();
        written
    }

    fn runnable(&self) -> anyhow::Result<(Arc<dyn Transcriber>, PathBuf)> {
        let engine = self.engine.clone().context("This machine doesn't run Whisper models.")?;
        if !self.supported {
            bail!("This machine's processor can't run Whisper models.");
        }
        let path = self.selected_path().context("Download a dictation model first.")?;
        Ok((engine, path))
    }

    /// Runs `run` on the GPU or the CPU as the settings say; Auto goes on on the CPU once the GPU
    /// fails.
    fn on_device<T>(&self, run: impl Fn(bool) -> anyhow::Result<T>) -> anyhow::Result<T> {
        *lock(&self.used) = Instant::now();
        let device = lock(&self.settings).device;
        let gpu = match device {
            Device::Cpu => false,
            Device::Gpu => true,
            Device::Auto => !self.gpu_failed.load(Ordering::Relaxed),
        };
        let result = run(gpu);
        *lock(&self.used) = Instant::now();
        let Err(error) = result else { return result };
        if !(gpu && device == Device::Auto) {
            return Err(error);
        }
        tracing::warn!("the GPU couldn't run the dictation model, so the CPU does: {error:#}");
        self.gpu_failed.store(true, Ordering::Relaxed);
        run(false)
    }

    fn unload_later(self: &Arc<Self>) {
        let idle = Duration::from_secs(lock(&self.settings).idle_unload_secs);
        if idle.is_zero() {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(idle).await;
            if lock(&this.used).elapsed() >= idle {
                this.unload();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::tests::{serve, test_model};

    /// Says how many samples it heard, and on which device.
    #[derive(Default)]
    struct Counting {
        loaded: AtomicBool,
        gpu_fails: bool,
    }

    impl Transcriber for Counting {
        fn load(&self, _: &Path, gpu: bool) -> anyhow::Result<()> {
            if gpu && self.gpu_fails {
                bail!("no GPU");
            }
            self.loaded.store(true, Ordering::Relaxed);
            Ok(())
        }

        fn transcribe(&self, path: &Path, gpu: bool, samples: &[f32], _: &Options) -> anyhow::Result<String> {
            self.load(path, gpu)?;
            Ok(format!("{} samples on the {}", samples.len(), if gpu { "GPU" } else { "CPU" }))
        }

        fn unload(&self) {
            self.loaded.store(false, Ordering::Relaxed);
        }

        fn is_loaded(&self) -> bool {
            self.loaded.load(Ordering::Relaxed)
        }
    }

    async fn until(models: &Models, done: impl Fn(&VoiceModels) -> bool) -> VoiceModels {
        let mut watch = models.watch();
        let wait = watch.wait_for(|view| done(view));
        tokio::time::timeout(Duration::from_secs(10), wait).await.expect("the models didn't change").unwrap().clone()
    }

    #[tokio::test]
    async fn a_downloaded_model_is_selected_by_its_id_and_runs() {
        let body = vec![3u8; 50_000];
        let (url, _) = serve(body.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let catalog = std::slice::from_ref(test_model("large-v3-turbo", &body));
        let engine: Arc<dyn Transcriber> = Arc::new(Counting::default());
        let models = Models::with_url(catalog, dir.path().to_path_buf(), Some(engine), true, Some(url));
        assert_eq!(models.view().models[0].status, ModelStatus::Missing);
        assert!(models.transcribe(vec![0.1; 10], Options::default()).await.is_err());

        models.download("large-v3-turbo").unwrap();
        let view = until(&models, |view| view.models[0].status == ModelStatus::Ready).await;

        assert!(view.models[0].selected && view.models[0].path.is_some());
        let text = models.transcribe(vec![0.1; 10], Options::default()).await.unwrap();
        assert_eq!(text, "10 samples on the GPU");
        assert!(models.view().loaded);
        models.unload();
        assert!(!models.view().loaded);
    }

    #[tokio::test]
    async fn auto_goes_on_on_the_cpu_once_the_gpu_fails_and_a_file_of_the_users_can_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mine.bin");
        std::fs::write(&file, b"whisper").unwrap();
        let catalog = std::slice::from_ref(test_model("large-v3-turbo", b"x"));
        let engine: Arc<dyn Transcriber> = Arc::new(Counting { gpu_fails: true, ..Counting::default() });
        let models = Models::with_url(catalog, dir.path().join("voice"), Some(engine), true, None);

        models.use_existing(file.to_str().unwrap()).unwrap();
        let text = models.transcribe(vec![0.0; 4], Options::default()).await.unwrap();

        assert_eq!(text, "4 samples on the CPU");
        let existing = models.view().models.into_iter().find(|model| model.id == EXISTING).unwrap();
        assert_eq!((existing.name.as_str(), existing.selected, existing.size), ("mine.bin", true, 7));
        models.set(Some(Device::Gpu), None, None);
        assert!(models.transcribe(vec![0.0; 4], Options::default()).await.is_err());
        let reopened = Models::with_url(catalog, dir.path().join("voice"), None, true, None);
        assert_eq!(reopened.view().device, Device::Gpu);
        reopened.remove(EXISTING).unwrap();
        assert!(reopened.view().models.iter().all(|model| model.id != EXISTING) && file.exists());
    }
}
