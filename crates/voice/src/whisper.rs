//! Whisper with whisper.cpp: one model in memory at a time, one transcription at a time.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::models::{Options, Transcriber};

#[derive(Default)]
pub struct Whisper {
    loaded: Mutex<Option<(WhisperContext, PathBuf, bool)>>,
    in_memory: AtomicBool,
}

impl Whisper {
    fn ensure_loaded<'a>(
        &self,
        loaded: &'a mut Option<(WhisperContext, PathBuf, bool)>,
        path: &Path,
        gpu: bool,
    ) -> anyhow::Result<&'a WhisperContext> {
        if loaded.as_ref().is_some_and(|(_, at, on_gpu)| at != path || *on_gpu != gpu) {
            *loaded = None;
        }
        if loaded.is_none() {
            whisper_rs::install_logging_hooks();
            let mut params = WhisperContextParameters::default();
            params.use_gpu(gpu);
            let file = path.to_str().context("The model's path isn't text.")?;
            let context =
                WhisperContext::new_with_params(file, params).context("The dictation model couldn't be loaded.")?;
            *loaded = Some((context, path.to_path_buf(), gpu));
            self.in_memory.store(true, Ordering::Relaxed);
        }
        Ok(&loaded.as_ref().context("The dictation model was unloaded.")?.0)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(WhisperContext, PathBuf, bool)>> {
        self.loaded.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Transcriber for Whisper {
    fn load(&self, path: &Path, gpu: bool) -> anyhow::Result<()> {
        self.ensure_loaded(&mut self.lock(), path, gpu).map(|_| ())
    }

    fn transcribe(&self, path: &Path, gpu: bool, samples: &[f32], options: &Options) -> anyhow::Result<String> {
        let mut loaded = self.lock();
        let context = self.ensure_loaded(&mut loaded, path, gpu)?;
        let mut state = context.create_state()?;
        let strategy = match options.preview {
            true => SamplingStrategy::Greedy { best_of: 1 },
            false => SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 },
        };
        let mut params = FullParams::new(strategy);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
        params.set_n_threads(threads as i32);
        let language = options.language.as_deref().and_then(|code| code.split(['-', '_']).next());
        params.set_language(Some(language.unwrap_or("auto")));
        params.set_translate(options.translate);
        if let Some(prompt) = options.prompt.as_deref().filter(|prompt| !prompt.is_empty()) {
            params.set_initial_prompt(prompt);
        }
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        params.set_no_context(true);
        params.set_suppress_nst(true);
        state.full(params, samples)?;
        let speech_end = crate::audio::speech_end(samples);
        let text: String = state
            .as_iter()
            .filter(|segment| segment.no_speech_probability() < 0.6)
            .filter_map(|segment| Some((segment.start_timestamp(), segment.to_str_lossy().ok()?.into_owned())))
            .filter(|(start, text)| !crate::audio::is_made_up(text, *start as f32 / 100.0, speech_end))
            .map(|(_, text)| text)
            .collect();
        Ok(crate::audio::clean(&text))
    }

    fn unload(&self) {
        *self.lock() = None;
        self.in_memory.store(false, Ordering::Relaxed);
    }

    fn is_loaded(&self) -> bool {
        self.in_memory.load(Ordering::Relaxed)
    }
}

/// Whether this processor has the instructions whisper.cpp is built for: what `.cargo/config.toml`
/// asks of it.
pub fn supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
        && std::arch::is_x86_feature_detected!("f16c")
        && std::arch::is_x86_feature_detected!("bmi2");
    #[cfg(target_arch = "aarch64")]
    return std::arch::is_aarch64_feature_detected!("dotprod") && std::arch::is_aarch64_feature_detected!("fp16");
    #[allow(unreachable_code)]
    false
}
