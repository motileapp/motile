//! Colours the files of a diff on several threads, and keeps the colours of the diffs a thread
//! showed last, for the files that are the same when it is read again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread;

use sha2::{Digest, Sha256};

use super::diff::{self, FileDiff};

/// The spans of each line of a file.
type Lines = Vec<Vec<u32>>;
type Work = Box<dyn FnOnce() + Send>;

const MAX_THREADS: usize = 4;
/// The cores left to everything else.
const SPARED_CORES: usize = 4;
const PHONE_THREADS: usize = 2;

/// How many of a thread's last diffs a file's colours are kept for once it is in none of them.
const KEPT_DIFFS: u64 = 4;
const KEPT_BYTES: usize = 8 * 1024 * 1024;
const KEPT_FILES: usize = 2000;

/// The threads that wait for a diff to colour. They and the helpers stay, as the highlighter keeps
/// memory for every new thread it runs on.
static IDLE: Mutex<Vec<Sender<Work>>> = Mutex::new(Vec::new());
static HELPERS: Mutex<Helpers> = Mutex::new(Helpers { running: 0, newest: Weak::new() });
static ASKED: Condvar = Condvar::new();

/// The threads that help with the diff that was asked for last.
struct Helpers {
    running: usize,
    newest: Weak<Diff>,
}

struct Diff {
    files: Vec<FileDiff>,
    helpers: usize,
    queue: Queue,
    kept: Arc<Kept>,
    /// Which of the thread's diffs it is.
    number: u64,
}

/// How many threads colour a diff on this machine.
pub fn threads() -> usize {
    if cfg!(any(target_os = "ios", target_os = "android")) {
        return PHONE_THREADS;
    }
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    cores.saturating_sub(SPARED_CORES).clamp(1, MAX_THREADS)
}

/// Does the work behind the caller, on one of the threads kept for diffs.
pub fn behind(work: impl FnOnce() + Send + 'static) {
    let idle = lock(&IDLE).pop();
    let _ = idle.unwrap_or_else(new_thread).send(Box::new(work));
}

fn new_thread() -> Sender<Work> {
    let (sender, works) = mpsc::channel::<Work>();
    let idle = sender.clone();
    thread::spawn(move || {
        for work in works {
            work();
            lock(&IDLE).push(idle.clone());
        }
    });
    sender
}

/// Colours the files, and tells each one that has colours: those whose colours are kept at once, the
/// others in the order of the files.
///
/// This thread colours them one after the other, and up to `threads - 1` helpers take files ahead of
/// it. It never waits for a helper, which may hardly run on a busy machine: it only works ahead
/// itself while less is behind it than comes before the file to tell next, and else colours that
/// one, even if a helper is at it.
pub fn colour(files: Vec<FileDiff>, kept: Arc<Kept>, threads: usize, mut tell: impl FnMut(usize, Lines)) {
    let mut tell = |index: usize, lines: Lines| {
        if lines.iter().any(|spans| !spans.is_empty()) {
            tell(index, lines);
        }
    };
    let reads_again = kept.bytes() > 0;
    let work: Vec<Vec<usize>> = files.iter().map(diff::work).collect();
    let diff = Arc::new(Diff {
        helpers: threads.min(files.len()).saturating_sub(1),
        queue: Queue { coloured: files.iter().map(|_| AtomicBool::new(false)).collect(), ..Queue::default() },
        number: kept.next_diff(),
        files,
        kept,
    });
    let Diff { files, queue, kept, .. } = &*diff;
    let mut taken = if reads_again { None } else { queue.take(|_| true) };
    ask_for_help(&diff);
    for (index, file) in files.iter().enumerate().filter(|_| reads_again) {
        if let Some(lines) = kept.get(&key(file), diff.number) {
            let was_first = queue.put(index, Some(Lines::new()));
            tell(index, if was_first { lines } else { queue.get(index) });
        }
    }
    // The file to tell next, the work the files before it took, and the work this thread did.
    let (mut first, mut before, mut spent) = (0, 0, 0);
    let mut tell_coloured = |first: &mut usize, before: &mut usize| {
        while *first < files.len() && queue.is_coloured(*first) {
            tell(*first, queue.get(*first));
            *before += work[*first].iter().sum::<usize>();
            *first += 1;
        }
    };
    loop {
        tell_coloured(&mut first, &mut before);
        if first == files.len() {
            return;
        }
        let ahead = |next: usize| spent + work[next].iter().sum::<usize>() <= before;
        let index = taken.take().or_else(|| queue.take(|next| next == first || ahead(next))).unwrap_or(first);
        let lines = kept.colours(&files[index], diff.number, |at| {
            tell_coloured(&mut first, &mut before);
            spent += work[index][at];
            !queue.is_coloured(index)
        });
        queue.put(index, lines);
    }
}

fn ask_for_help(diff: &Arc<Diff>) {
    if diff.helpers == 0 {
        return;
    }
    let mut helpers = lock(&HELPERS);
    while helpers.running < diff.helpers {
        let number = helpers.running;
        if thread::Builder::new().name("diff-colours".into()).spawn(move || help(number)).is_err() {
            break;
        }
        helpers.running += 1;
    }
    helpers.newest = Arc::downgrade(diff);
    ASKED.notify_all();
}

fn help(number: usize) {
    make_way();
    let mut helpers = lock(&HELPERS);
    loop {
        let newest = helpers.newest.upgrade().filter(|diff| number < diff.helpers);
        let Some((index, diff)) = newest.and_then(|diff| Some((diff.queue.take(|_| true)?, diff))) else {
            helpers = ASKED.wait(helpers).unwrap_or_else(|poisoned| poisoned.into_inner());
            continue;
        };
        drop(helpers);
        let goes_on = |_| !diff.queue.is_coloured(index);
        diff.queue.put(index, diff.kept.colours(&diff.files[index], diff.number, goes_on));
        drop(diff);
        helpers = lock(&HELPERS);
    }
}

/// The files of a diff that wait to be coloured, and those that were.
#[derive(Default)]
struct Queue {
    next: Mutex<usize>,
    coloured: Vec<AtomicBool>,
    colours: Mutex<HashMap<usize, Lines>>,
}

impl Queue {
    fn take(&self, wanted: impl FnOnce(usize) -> bool) -> Option<usize> {
        let mut next = lock(&self.next);
        while *next < self.coloured.len() && self.is_coloured(*next) {
            *next += 1;
        }
        let index = Some(*next).filter(|index| *index < self.coloured.len() && wanted(*index))?;
        *next += 1;
        Some(index)
    }

    fn is_coloured(&self, index: usize) -> bool {
        self.coloured[index].load(Ordering::Acquire)
    }

    /// Takes the file's colours, unless another thread was first or it was given up.
    fn put(&self, index: usize, lines: Option<Lines>) -> bool {
        let Some(lines) = lines else { return false };
        let mut colours = lock(&self.colours);
        if self.is_coloured(index) {
            return false;
        }
        colours.insert(index, lines);
        self.coloured[index].store(true, Ordering::Release);
        true
    }

    fn get(&self, index: usize) -> Lines {
        lock(&self.colours).remove(&index).unwrap_or_default()
    }
}

/// The colours of a thread's last diffs, by the path, the lines and what each line is.
#[derive(Default)]
pub struct Kept(Mutex<Files>);

#[derive(Default)]
struct Files {
    /// How many diffs were coloured.
    diffs: u64,
    bytes: usize,
    files: HashMap<[u8; 32], File>,
}

/// A file's spans, one line's after the other's, and where each line's end.
struct File {
    spans: Box<[u32]>,
    ends: Box<[u32]>,
    /// The last diff it was in.
    diff: u64,
}

impl Kept {
    pub fn bytes(&self) -> usize {
        lock(&self.0).bytes
    }

    fn next_diff(&self) -> u64 {
        let mut kept = lock(&self.0);
        kept.diffs += 1;
        let diff = kept.diffs;
        kept.files.retain(|_, file| file.diff + KEPT_DIFFS >= diff);
        kept.bytes = kept.files.values().map(File::bytes).sum();
        diff
    }

    fn get(&self, key: &[u8; 32], diff: u64) -> Option<Lines> {
        let mut kept = lock(&self.0);
        let file = kept.files.get_mut(key)?;
        file.diff = file.diff.max(diff);
        Some(file.lines())
    }

    /// The file's colours, None when `goes_on` gave it up.
    fn colours(&self, file: &FileDiff, diff: u64, goes_on: impl FnMut(usize) -> bool) -> Option<Lines> {
        let key = key(file);
        if let Some(lines) = self.get(&key, diff) {
            return Some(lines);
        }
        let lines = diff::highlight_while(file, goes_on)?;
        let kept = File::new(&lines, diff);
        lock(&self.0).keep(key, kept);
        Some(lines)
    }
}

impl Files {
    /// Keeps the file in place of those that were in no diff since, as far as there is room.
    fn keep(&mut self, key: [u8; 32], file: File) {
        self.remove(&key);
        while self.bytes + file.bytes() > KEPT_BYTES || self.files.len() >= KEPT_FILES {
            let oldest = self.files.iter().filter(|(_, kept)| kept.diff < file.diff).min_by_key(|(_, kept)| kept.diff);
            let Some(oldest) = oldest.map(|(key, _)| *key) else { return };
            self.remove(&oldest);
        }
        self.bytes += file.bytes();
        self.files.insert(key, file);
    }

    fn remove(&mut self, key: &[u8; 32]) {
        if let Some(file) = self.files.remove(key) {
            self.bytes -= file.bytes();
        }
    }
}

impl File {
    fn new(lines: &Lines, diff: u64) -> Self {
        let mut end = 0;
        let ends = lines.iter().map(|spans| {
            end += spans.len() as u32;
            end
        });
        Self { ends: ends.collect(), spans: lines.concat().into(), diff }
    }

    fn lines(&self) -> Lines {
        let mut start = 0;
        let line = |end: &u32| self.spans[std::mem::replace(&mut start, *end as usize)..*end as usize].to_vec();
        self.ends.iter().map(line).collect()
    }

    fn bytes(&self) -> usize {
        size_of_val(&*self.spans) + size_of_val(&*self.ends) + size_of::<([u8; 32], Self)>()
    }
}

/// Names what a file's colours come from.
fn key(file: &FileDiff) -> [u8; 32] {
    let mut hash = Sha256::new();
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    part(file.path.as_bytes());
    part(&file.kinds);
    file.lines.iter().for_each(|line| part(line.as_bytes()));
    hash.finalize().into()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Has the system run this thread after those that draw, answer the user and render replies.
fn make_way() {
    #[cfg(target_vendor = "apple")]
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::super::diff::{ADDED, REMOVED, highlight, parse};
    use super::*;

    fn patch() -> String {
        let written = |path: &str, lines: &[&str]| {
            let lines: String = lines.iter().map(|line| format!("+{line}\n")).collect();
            let count = lines.lines().count();
            format!(
                "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{count} @@\n{lines}"
            )
        };
        let long = format!("let minified = \"{}\";", "x".repeat(5000));
        let mut patch = [
            written(
                "src/greet.rs",
                &["/* Greets", "by name. */", "fn greet(name: &str) {", "    todo!(\"soon\")", "}"],
            ),
            written("notes.txt", &["Nothing here has colours."]),
            written("Greet.swift", &["/// Greets.", "func greet() -> String { \"hello 😀\" } // done"]),
            written("Greet.kt", &["fun greet(name: String) = \"hello $name\""]),
            written("greet.py", &["def greet(name):", "    \"\"\"Greets", "    by name.\"\"\"", "    return 1"]),
            written("greet.tsx", &["export const Greet = () => <b title=\"hi\">{1}</b>;"]),
            written("page.html", &["<style>b { color: red; }</style>", "<script>let a = 1;</script>"]),
            written("ci.yml", &["on: push # always", "jobs: { check: 1 }"]),
            written("data.json", &["{ \"name\": \"greet\", \"count\": 2 }"]),
            written("README.md", &["# Greet", "", "```rust", "fn main() {}", "```"]),
            written("dist/app.js", &["let before = 1;", &long, "let after = 2;"]),
            written("no-such.language", &["x = 1"]),
        ]
        .concat();
        patch += "diff --git a/old.rs b/new.rs
similarity index 90%
rename from old.rs
rename to new.rs
--- a/old.rs
+++ b/new.rs
@@ -1,2 +1,2 @@
 /* open
-fn old() {} */
+fn new() {} */
@@ -20 +20 @@ fn main() {
-let old = 1;
+let new = 1;
diff --git a/moved.rs b/away.rs
similarity index 100%
rename from moved.rs
rename to away.rs
diff --git a/gone.py b/gone.py
deleted file mode 100644
--- a/gone.py
+++ /dev/null
@@ -1,2 +0,0 @@
-import os
-print(\"gone\")
diff --git a/logo.png b/logo.png
Binary files a/logo.png and b/logo.png differ
";
        patch + &written("src/greet.rs", &["fn greet() -> u32 { 1 }", "// The same path again."])
    }

    fn one_after_the_other(files: &[FileDiff]) -> Vec<(usize, Lines)> {
        let coloured = files.iter().map(highlight).enumerate();
        coloured.filter(|(_, lines)| lines.iter().any(|spans| !spans.is_empty())).collect()
    }

    fn told(files: &[FileDiff], kept: &Arc<Kept>, threads: usize) -> Vec<(usize, Lines)> {
        let mut told = Vec::new();
        colour(files.to_vec(), kept.clone(), threads, |file, lines| told.push((file, lines)));
        told
    }

    #[test]
    fn every_file_is_told_as_when_coloured_one_after_the_other() {
        let files = parse(&patch().repeat(8));
        let expected = one_after_the_other(&files);
        assert!(expected.len() > 80 && expected.len() < files.len());
        for threads in [1, 2, 8] {
            let kept = Arc::default();
            assert_eq!(told(&files, &kept, threads), expected);
            let mut again = told(&files, &kept, threads);
            again.sort();
            assert_eq!(again, expected, "read again");
        }
        assert!(told(&[], &Arc::default(), 8).is_empty());
    }

    #[test]
    fn a_diff_read_again_with_some_files_changed_is_told_whole() {
        let files = parse(&patch().repeat(8));
        let mut changed = files.clone();
        for file in changed.iter_mut().step_by(7) {
            file.lines.push("fn more() {} // \"more\"".into());
            file.kinds.push(ADDED);
        }
        for threads in [1, 2, 8] {
            let kept = Arc::default();
            told(&files, &kept, threads);
            let mut again = told(&changed, &kept, threads);
            again.sort();
            assert_eq!(again, one_after_the_other(&changed));
        }
    }

    #[test]
    fn kept_colours_are_only_used_for_the_same_file() {
        let files = parse(&patch());
        let greet = &files[0];
        let changed = |change: &dyn Fn(&mut FileDiff)| {
            let mut file = greet.clone();
            change(&mut file);
            file
        };
        let others = [
            changed(&|file| file.path = "src/greet.py".into()),
            changed(&|file| file.lines[0] = "// Greets".into()),
            changed(&|file| file.kinds[1] = REMOVED),
            changed(&|file| {
                file.lines.remove(0);
                file.kinds.remove(0);
            }),
            changed(&|file| {
                file.lines.push("/* more */".into());
                file.kinds.push(ADDED);
            }),
        ];
        let kept = Arc::default();
        told(&files, &kept, 1);
        for other in others {
            assert_ne!(highlight(&other), highlight(greet));
            let other = [other];
            assert_eq!(told(&other, &kept, 1), one_after_the_other(&other));
        }
    }

    #[test]
    fn a_file_in_none_of_the_last_diffs_is_forgotten() {
        let files = parse(&patch());
        let kept = Arc::default();
        told(&files, &kept, 2);
        let whole = kept.bytes();
        for _ in 0..KEPT_DIFFS {
            told(&files[..1], &kept, 2);
            assert_eq!(kept.bytes(), whole);
        }
        told(&files[..1], &kept, 2);
        assert!(kept.bytes() > 0 && kept.bytes() < whole);
    }

    #[test]
    fn what_is_kept_has_room_for_the_newest_diff_first() {
        let file = |bytes: usize, diff| File { spans: vec![0; bytes / 4].into(), ends: Box::default(), diff };
        let mut kept = Files::default();
        kept.keep([1; 32], file(KEPT_BYTES / 2, 1));
        kept.keep([2; 32], file(KEPT_BYTES / 4, 2));
        kept.keep([3; 32], file(KEPT_BYTES / 2, 3));
        assert!(!kept.files.contains_key(&[1; 32]) && kept.files.contains_key(&[2; 32]));
        kept.keep([4; 32], file(KEPT_BYTES, 3));
        assert!(!kept.files.contains_key(&[4; 32]) && kept.files.contains_key(&[3; 32]));
        assert!(kept.bytes <= KEPT_BYTES);

        let mut kept = Files::default();
        for name in 0..KEPT_FILES + 10 {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&name.to_le_bytes());
            kept.keep(key, file(4, name as u64));
        }
        assert_eq!(kept.files.len(), KEPT_FILES);
    }
}
