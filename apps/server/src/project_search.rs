//! Searching the files of the folder a thread works in: by path, fuzzily, for going to a file,
//! and by contents, line by line, as ripgrep does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use globset::{GlobBuilder, GlobMatcher};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, SearcherBuilder, Sink, SinkMatch};
use motile_protocol::wire::{ContentFile, ContentLine, ContentOptions, Message, PathMatch};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Utf32Str};

use crate::agents::environment::Environment;
use crate::files;

/// The files of a folder that are searched by path, at most.
const MAX_PATHS: usize = 25_000;
/// A folder's files are listed again when they were listed longer ago than this.
const FRESH: Duration = Duration::from_secs(10);
/// A listing nobody searched for this long is let go.
const IDLE: Duration = Duration::from_secs(15 * 60);
const MAX_QUERY: usize = 256;
/// The matches of one file that are sent, at most.
const MAX_FILE_MATCHES: usize = 100;
/// Bigger files aren't searched through.
const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;
/// A search through the contents stops here and says it was cut short.
const BUDGET: Duration = Duration::from_secs(2);

/// The files of each folder, kept a little while between the keys typed.
#[derive(Default)]
pub struct Listings {
    folders: Mutex<HashMap<String, Listing>>,
}

#[derive(Clone)]
struct Listing {
    at: Instant,
    used: Instant,
    files: Arc<Vec<Listed>>,
    truncated: bool,
}

struct Listed {
    path: String,
    modified: SystemTime,
}

impl Listings {
    async fn files(&self, folder: &str, environment: &Environment) -> (Arc<Vec<Listed>>, bool) {
        let now = Instant::now();
        {
            let mut folders = self.folders.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            folders.retain(|_, listing| now.duration_since(listing.used) < IDLE);
            if let Some(listing) = folders.get_mut(folder).filter(|listing| now.duration_since(listing.at) < FRESH) {
                listing.used = now;
                return (listing.files.clone(), listing.truncated);
            }
        }
        let paths = files::listed(folder, environment).await;
        let root = PathBuf::from(folder);
        let (files, truncated) = tokio::task::spawn_blocking(move || stat(&root, paths)).await.unwrap_or_default();
        let listing = Listing { at: now, used: now, files: Arc::new(files), truncated };
        let shown = (listing.files.clone(), truncated);
        self.folders.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(folder.to_string(), listing);
        shown
    }
}

/// The files that are there, with when each last changed, at most `MAX_PATHS` of them.
fn stat(root: &Path, mut paths: Vec<String>) -> (Vec<Listed>, bool) {
    paths.sort();
    paths.dedup();
    let truncated = paths.len() > MAX_PATHS;
    let files = paths
        .into_iter()
        .take(MAX_PATHS)
        .filter_map(|path| {
            let metadata = std::fs::metadata(root.join(&path)).ok().filter(std::fs::Metadata::is_file)?;
            Some(Listed { modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH), path })
        })
        .collect();
    (files, truncated)
}

/// The files whose paths fit `query`, best first: fuzzily, with `*.rs` and other globs narrowing
/// and `!word` leaving out. The most recently changed first for an empty query.
pub async fn search_paths(
    listings: &Listings,
    folder: &str,
    environment: &Environment,
    query: &str,
    limit: usize,
) -> Message {
    let (files, truncated) = listings.files(folder, environment).await;
    let query = cut(query, MAX_QUERY).to_string();
    let (paths, more) =
        tokio::task::spawn_blocking(move || ranked_paths(&files, &query, limit)).await.unwrap_or_default();
    Message::PathMatches { paths, truncated: truncated || more }
}

fn ranked_paths(files: &[Listed], query: &str, limit: usize) -> (Vec<PathMatch>, bool) {
    let (globs, words) = split_query(query);
    let globbed = |path: &str| globs.iter().all(|glob| glob.matches(path));
    if words.trim().is_empty() {
        let mut found: Vec<&Listed> = files.iter().filter(|file| globbed(&file.path)).collect();
        found.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
        let more = found.len() > limit;
        let paths =
            found.into_iter().take(limit).map(|file| PathMatch { path: file.path.clone(), matched: Vec::new() });
        return (paths.collect(), more);
    }
    let pattern = Pattern::parse(&words, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = nucleo_matcher::Matcher::new(Config::DEFAULT.match_paths());
    let mut buffer = Vec::new();
    let mut scored: Vec<(u32, &Listed)> = files
        .iter()
        .filter(|file| globbed(&file.path))
        .filter_map(|file| {
            let score = pattern.score(Utf32Str::new(&file.path, &mut buffer), &mut matcher)?;
            Some((score + name_bonus(&pattern, &file.path, &mut matcher, &mut buffer), file))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| a.1.path.len().cmp(&b.1.path.len())).then_with(|| a.1.path.cmp(&b.1.path))
    });
    let more = scored.len() > limit;
    let paths = scored.into_iter().take(limit).map(|(_, file)| {
        let mut matched = Vec::new();
        pattern.indices(Utf32Str::new(&file.path, &mut buffer), &mut matcher, &mut matched);
        matched.sort_unstable();
        matched.dedup();
        PathMatch { path: file.path.clone(), matched }
    });
    (paths.collect(), more)
}

/// A file whose own name fits counts for more than one whose folders do.
fn name_bonus(pattern: &Pattern, path: &str, matcher: &mut nucleo_matcher::Matcher, buffer: &mut Vec<char>) -> u32 {
    let name = path.rsplit('/').next().unwrap_or(path);
    pattern.score(Utf32Str::new(name, buffer), matcher).map_or(0, |score| score / 2)
}

/// The globs of a query, and its other words.
fn split_query(query: &str) -> (Vec<Glob>, String) {
    let query = query.trim().trim_start_matches('@').trim_start_matches("./").trim_start_matches('/');
    let mut globs = Vec::new();
    let mut words = Vec::new();
    for word in query.split_whitespace() {
        let glob = word.contains(['*', '?', '[', '{']).then(|| Glob::new(word)).flatten();
        match glob {
            Some(glob) => globs.push(glob),
            None => words.push(word),
        }
    }
    (globs, words.join(" "))
}

/// A glob a path must fit, or must not with `!`. Without a `/` it is matched against the file's name.
struct Glob {
    matcher: GlobMatcher,
    name_only: bool,
    negated: bool,
}

impl Glob {
    fn new(word: &str) -> Option<Glob> {
        let (negated, glob) = match word.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, word),
        };
        let matcher =
            GlobBuilder::new(glob).case_insensitive(true).literal_separator(false).build().ok()?.compile_matcher();
        Some(Glob { matcher, name_only: !glob.contains('/'), negated })
    }

    fn matches(&self, path: &str) -> bool {
        let target = if self.name_only { path.rsplit('/').next().unwrap_or(path) } else { path };
        self.matcher.is_match(target) != self.negated
    }
}

/// The lines of the folder's files that fit `query`, file by file in the order of their paths, as
/// ripgrep finds them: through what git doesn't ignore, without binary files and the biggest.
pub async fn search_contents(folder: &str, query: &str, options: ContentOptions, limit: usize) -> Message {
    let (folder, query) = (PathBuf::from(folder), cut(query, MAX_QUERY).to_string());
    let searched = tokio::task::spawn_blocking(move || contents(&folder, &query, options, limit)).await;
    let (files, truncated, invalid_regex) = searched.unwrap_or_default();
    Message::ContentMatches { files, truncated, invalid_regex }
}

fn contents(folder: &Path, query: &str, options: ContentOptions, limit: usize) -> (Vec<ContentFile>, bool, bool) {
    if query.is_empty() {
        return (Vec::new(), false, false);
    }
    let (matcher, invalid_regex) = match content_matcher(query, options, options.regex) {
        Ok(matcher) => (matcher, false),
        Err(_) => match content_matcher(query, options, false) {
            Ok(matcher) => (matcher, options.regex),
            Err(_) => return (Vec::new(), false, false),
        },
    };
    let started = Instant::now();
    let mut searcher = SearcherBuilder::new().line_number(true).binary_detection(BinaryDetection::quit(0)).build();
    let walk = ignore::WalkBuilder::new(folder)
        .hidden(false)
        .require_git(false)
        .max_filesize(Some(MAX_FILE_SIZE))
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let (mut found, mut lines, mut truncated) = (Vec::new(), 0, false);
    for entry in walk.flatten() {
        if started.elapsed() > BUDGET || lines >= limit {
            truncated = true;
            break;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(folder) else { continue };
        let room = (limit - lines).min(MAX_FILE_MATCHES);
        let mut sink = Lines { matcher: &matcher, lines: Vec::new(), count: 0, room, dropped: false };
        if searcher.search_path(&matcher, entry.path(), &mut sink).is_err() || sink.count == 0 {
            continue;
        }
        truncated |= sink.dropped;
        lines += sink.lines.len();
        let path = relative.to_string_lossy().replace('\\', "/");
        found.push(ContentFile { path, count: sink.count, lines: sink.lines });
    }
    (found, truncated, invalid_regex)
}

fn content_matcher(query: &str, options: ContentOptions, regex: bool) -> Result<RegexMatcher, grep_regex::Error> {
    RegexMatcherBuilder::new()
        .fixed_strings(!regex)
        .case_smart(!options.case_sensitive)
        .case_insensitive(false)
        .word(options.whole_word)
        .build(query)
}

/// Keeps a file's matching lines, with where in each the matches are, and counts every match.
struct Lines<'a> {
    matcher: &'a RegexMatcher,
    lines: Vec<ContentLine>,
    count: u32,
    room: usize,
    /// Lines that fit were left out for want of room.
    dropped: bool,
}

impl Sink for Lines<'_> {
    type Error = std::io::Error;

    fn matched(&mut self, _: &grep_searcher::Searcher, found: &SinkMatch<'_>) -> Result<bool, std::io::Error> {
        let bytes = found.bytes();
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        let mut ranges = Vec::new();
        let _ = self.matcher.find_iter(bytes, |found| {
            ranges.push([found.start() as u32, found.end() as u32]);
            true
        });
        self.count += ranges.len().max(1) as u32;
        if self.lines.len() >= self.room {
            self.dropped = true;
            return Ok(true);
        }
        let (text, ranges) = shown_line(bytes, ranges);
        self.lines.push(ContentLine { line: found.line_number().unwrap_or(0) as u32, text, ranges });
        Ok(true)
    }
}

/// The line as text cut to `ContentLine::MAX_LINE` bytes, with the matches that are inside what is
/// kept. A line that isn't UTF-8 keeps no ranges, as its bytes no longer line up.
fn shown_line(bytes: &[u8], ranges: Vec<[u32; 2]>) -> (String, Vec<[u32; 2]>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        let text = String::from_utf8_lossy(bytes);
        return (cut(&text, ContentLine::MAX_LINE).to_string(), Vec::new());
    };
    let text = cut(text, ContentLine::MAX_LINE);
    let end = text.len() as u32;
    (text.to_string(), ranges.into_iter().filter(|range| range[1] <= end).collect())
}

/// `text` cut to at most `max` bytes, on a character's boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(paths: &[&str]) -> Vec<Listed> {
        paths
            .iter()
            .enumerate()
            .map(|(at, path)| Listed {
                path: path.to_string(),
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(at as u64),
            })
            .collect()
    }

    fn paths(found: (Vec<PathMatch>, bool)) -> Vec<String> {
        found.0.into_iter().map(|found| found.path).collect()
    }

    #[test]
    fn a_path_search_puts_the_file_named_so_first_and_marks_what_matched() {
        let files = listed(&["src/main.rs", "docs/maintenance/notes.md", "apps/server/src/main.rs", "README.md"]);
        let found = ranked_paths(&files, "main", 10);
        assert_eq!(paths(ranked_paths(&files, "main", 10))[..2], ["src/main.rs", "apps/server/src/main.rs"]);
        assert_eq!(found.0[0].matched, [4, 5, 6, 7]);
        assert_eq!(paths(ranked_paths(&files, "srvmain", 10)), ["apps/server/src/main.rs"]);
    }

    #[test]
    fn globs_narrow_and_exclusions_leave_out() {
        let files = listed(&["src/main.rs", "src/lib.rs", "web/main.ts", "dist/main.rs"]);
        assert_eq!(paths(ranked_paths(&files, "main *.rs", 10)), ["src/main.rs", "dist/main.rs"]);
        assert_eq!(paths(ranked_paths(&files, "main *.rs !dist/*", 10)), ["src/main.rs"]);
        assert_eq!(paths(ranked_paths(&files, "*.ts", 10)), ["web/main.ts"]);
    }

    #[test]
    fn no_query_lists_the_most_recently_changed_first_up_to_the_limit() {
        let files = listed(&["a.rs", "b.rs", "c.rs"]);
        let found = ranked_paths(&files, "", 2);
        assert_eq!(paths(found), ["c.rs", "b.rs"]);
        assert!(ranked_paths(&files, "", 2).1);
    }

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn contents_are_found_by_line_with_their_ranges_past_ignored_and_binary_files() {
        let dir = folder(&[
            (".gitignore", "ignored/\n"),
            ("src/a.rs", "fn main() {\n    let Main = 1; main();\n}\n"),
            ("ignored/b.rs", "main\n"),
            ("blob.bin", "main\0\0\0"),
        ]);
        let (files, truncated, invalid) = contents(dir.path(), "main", ContentOptions::default(), 500);
        assert!(!truncated && !invalid);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].count, 3);
        assert_eq!(files[0].lines[0], ContentLine { line: 1, text: "fn main() {".into(), ranges: vec![[3, 7]] });
        assert_eq!(files[0].lines[1].ranges, vec![[8, 12], [18, 22]]);

        let count = |query: &str, options| contents(dir.path(), query, options, 500).0[0].count;
        assert_eq!(count("Main", ContentOptions::default()), 1);
        assert_eq!(count("main", ContentOptions { case_sensitive: true, ..Default::default() }), 2);
    }

    #[test]
    fn whole_words_regexes_and_a_regex_that_doesnt_parse() {
        let dir = folder(&[("a.txt", "mainly main\nfoo(bar\n")]);
        let whole = ContentOptions { whole_word: true, ..Default::default() };
        assert_eq!(contents(dir.path(), "main", whole, 500).0[0].lines[0].ranges, vec![[7, 11]]);
        let regex = ContentOptions { regex: true, ..Default::default() };
        assert_eq!(contents(dir.path(), "ma.n", regex, 500).0[0].lines[0].ranges, vec![[0, 4], [7, 11]]);
        let (files, _, invalid) = contents(dir.path(), "foo(", regex, 500);
        assert!(invalid);
        assert_eq!(files[0].lines[0].line, 2);
    }

    #[test]
    fn a_search_stops_at_its_limit_and_says_so() {
        let text = "hit\n".repeat(150);
        let dir = folder(&[("a.txt", &text), ("b.txt", "hit\n")]);
        let (files, truncated, _) = contents(dir.path(), "hit", ContentOptions::default(), 500);
        assert_eq!(files[0].count, 150);
        assert_eq!(files[0].lines.len(), MAX_FILE_MATCHES);
        assert_eq!(files[1].lines.len(), 1);
        assert!(truncated);
        let (files, truncated, _) = contents(dir.path(), "hit", ContentOptions::default(), 50);
        assert_eq!(files.len(), 1);
        assert!(truncated);
    }
}
