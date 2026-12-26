//! What the app remembers between runs: a JSON object in a file, read once and written in the
//! background a moment after something changes, so that a burst of changes, like a window
//! being resized, is written once and never turned into text on the main thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Clones share the values and the file.
#[derive(Clone)]
pub struct Prefs {
    file: PathBuf,
    /// The values, shared with the thread that writes them.
    values: Arc<Mutex<Map<String, Value>>>,
    /// A write is on its way, which takes every change made until it starts.
    writing: Arc<Mutex<bool>>,
    /// Held by a write from before it copies the values until it has replaced the file, so that an
    /// older write never ends after a newer one. Never taken while holding `values`.
    writer: Arc<Mutex<()>>,
    #[cfg(test)]
    watch: Option<Watch>,
}

/// Told by a write once it has copied the values and again once the file is replaced, so that a
/// test can hold it there.
#[cfg(test)]
type Watch = Arc<dyn Fn(Step) + Send + Sync>;

#[cfg(test)]
enum Step {
    Copied,
    Replaced,
}

impl Prefs {
    pub fn load(file: PathBuf) -> Self {
        let values = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            values: Arc::new(Mutex::new(values)),
            writing: Arc::default(),
            writer: Arc::default(),
            #[cfg(test)]
            watch: None,
        }
    }

    fn values(&self) -> MutexGuard<'_, Map<String, Value>> {
        self.values.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.values().get(key).cloned()?;
        serde_json::from_value(value).ok()
    }

    /// What the object kept under `key` has for `name`, without reading the rest of it.
    pub fn entry(&self, key: &str, name: &str) -> Option<String> {
        self.values().get(key)?.get(name)?.as_str().map(String::from)
    }

    pub fn all(&self) -> Map<String, Value> {
        self.values().clone()
    }

    pub fn string(&self, key: &str) -> Option<String> {
        self.get(key)
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).unwrap_or(false)
    }

    pub fn f32_or(&self, key: &str, default: f32) -> f32 {
        self.get(key).unwrap_or(default)
    }

    pub fn set<T: Serialize>(&mut self, key: &str, value: T) {
        let value = serde_json::to_value(value).unwrap_or(Value::Null);
        {
            let mut values = self.values();
            if value.is_null() {
                if values.remove(key).is_none() {
                    return;
                }
            } else if values.get(key) == Some(&value) {
                return;
            } else {
                values.insert(key.to_string(), value);
            }
        }
        self.save();
    }

    pub fn remove(&mut self, key: &str) {
        if self.values().remove(key).is_some() {
            self.save();
        }
    }

    fn save(&self) {
        {
            let mut writing = self.writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if *writing {
                return;
            }
            *writing = true;
        }
        let prefs = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let turn = prefs.writer_turn();
            *prefs.writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = false;
            prefs.write(&turn);
        });
    }

    /// Writes the values at once, for when the app is about to end.
    pub fn write_now(&self) {
        self.write(&self.writer_turn());
    }

    fn writer_turn(&self) -> MutexGuard<'_, ()> {
        self.writer.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self, _turn: &MutexGuard<'_, ()>) {
        let kept = self.all();
        #[cfg(test)]
        self.reached(Step::Copied);
        replace(&self.file, &kept);
        #[cfg(test)]
        self.reached(Step::Replaced);
    }

    #[cfg(test)]
    fn reached(&self, step: Step) {
        if let Some(watch) = &self.watch {
            watch(step);
        }
    }
}

fn replace(file: &Path, kept: &Map<String, Value>) {
    let Ok(text) = serde_json::to_string_pretty(kept) else { return };
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let temporary = file.with_extension("json.new");
    if std::fs::write(&temporary, text).is_ok() {
        let _ = std::fs::rename(&temporary, file);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use super::*;

    /// How long a writer that must wait is given to show that it doesn't. A machine slower than
    /// this misses the bug, and never fails without it.
    const OVERTAKING: Duration = Duration::from_secs(1);
    /// Longer than any machine takes: only a deadlock or a lost write lasts this long.
    const STUCK: Duration = Duration::from_secs(60);

    /// Preferences whose first write stalls once it has copied the values, until it is let go.
    struct Stalling {
        prefs: Prefs,
        stalled: Receiver<()>,
        let_go: Sender<()>,
        /// A message for each write that has replaced the file.
        replaced: Receiver<()>,
        overlapped: Arc<AtomicBool>,
    }

    impl Stalling {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("motile-prefs-{}", uuid::Uuid::new_v4()));
            let mut prefs = Prefs::load(folder.join("preferences.json"));
            let (stalls, stalled) = channel();
            let (let_go, going) = channel();
            let (replaces, replaced) = channel();
            let overlapped = Arc::new(AtomicBool::new(false));
            let first = Mutex::new(Some((stalls, going)));
            let (writers, overlap) = (AtomicUsize::new(0), overlapped.clone());
            prefs.watch = Some(Arc::new(move |step| match step {
                Step::Copied => {
                    if writers.fetch_add(1, Ordering::SeqCst) > 0 {
                        overlap.store(true, Ordering::SeqCst);
                    }
                    let Some((stalls, going)) = first.lock().unwrap().take() else { return };
                    stalls.send(()).unwrap();
                    going.recv_timeout(STUCK).expect("the first write is never let go");
                }
                Step::Replaced => {
                    writers.fetch_sub(1, Ordering::SeqCst);
                    let _ = replaces.send(());
                }
            }));
            Self { prefs, stalled, let_go, replaced, overlapped }
        }

        /// Lets the first write go once a later one had the time to overtake it, waits for both,
        /// and checks that the file then has the newest values.
        fn finish(self) {
            let overtaken = self.replaced.recv_timeout(OVERTAKING).is_ok();
            self.let_go.send(()).unwrap();
            for _ in usize::from(overtaken)..2 {
                self.replaced.recv_timeout(STUCK).expect("a change made while a write goes on is written too");
            }
            let text = std::fs::read_to_string(&self.prefs.file).unwrap();
            std::fs::remove_dir_all(self.prefs.file.parent().unwrap()).unwrap();
            let kept: Map<String, Value> = serde_json::from_str(&text).expect("the file is whole");
            assert_eq!(kept, self.prefs.all(), "the file has the newest values");
            assert!(!self.overlapped.load(Ordering::SeqCst), "two writes used the temporary file at once");
        }
    }

    #[test]
    fn changes_made_while_a_write_stalls_are_written_after_it() {
        let mut stalling = Stalling::new();
        let mut other_window = stalling.prefs.clone();
        stalling.prefs.set("drafts", "older");
        stalling.stalled.recv_timeout(STUCK).unwrap();
        stalling.prefs.set("drafts", "newer");
        other_window.set("selection", "thread");
        assert_eq!(stalling.prefs.string("drafts").as_deref(), Some("newer"));
        stalling.finish();
    }

    #[test]
    fn quitting_while_a_write_stalls_keeps_the_newest_values() {
        let mut stalling = Stalling::new();
        let quitting = stalling.prefs.clone();
        stalling.prefs.set("drafts", "older");
        stalling.stalled.recv_timeout(STUCK).unwrap();
        // The timed write of this change is still 200 ms away, as at a quit right after typing.
        *stalling.prefs.writing.lock().unwrap() = true;
        stalling.prefs.set("drafts", "newer");
        let quit = std::thread::spawn(move || quitting.write_now());
        stalling.finish();
        quit.join().unwrap();
    }
}
