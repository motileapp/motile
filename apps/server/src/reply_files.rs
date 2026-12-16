//! Where the files are that a reply names. As the reply is written, those that are where it says:
//! in the thread's folder, in a folder the agent `cd`ed into, or at their absolute paths. Once its
//! turn ends, the others by name: in the thread's folder, then in the other projects, then in the
//! folders the agent `cd`ed into.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use motile_protocol::{file_links, paths};
use tokio::task::JoinSet;

use crate::agents::environment::Environment;
use crate::files::{self, Readable};

/// How long a folder's list of files is used before it is listed again.
const LISTING_KEPT: Duration = Duration::from_secs(30);
/// How many of the folders the agent `cd`ed into are searched, the last first.
const SEARCHED_WORKED_IN: usize = 4;

/// Where the file a reply names is, when it is where the name says: inside `folder` by its path
/// there, elsewhere absolute. A relative name is looked for in `folder`, then in the folders the
/// agent `worked_in`, in order.
pub fn find(readable: &Readable, named: &str, folder: &str, worked_in: &[PathBuf]) -> Option<String> {
    let candidates: Vec<PathBuf> = match readable.absolute(named) {
        Some(absolute) => vec![absolute],
        None => std::iter::once(Path::new(folder))
            .chain(worked_in.iter().map(PathBuf::as_path))
            .map(|base| base.join(named))
            .collect(),
    };
    candidates.iter().find_map(|candidate| {
        let candidate = file_links::normal(candidate.to_str()?)?;
        match file_links::within(&candidate, folder).or_else(|| within_really(&candidate, folder)) {
            Some(inside) => files::inside(folder, &inside).is_ok_and(|found| found.is_file()).then_some(inside),
            None => readable.file(&candidate).is_ok().then_some(candidate),
        }
    })
}

/// Where the path is inside the folder once both are resolved, as `/tmp` is `/private/tmp` on a Mac.
fn within_really(path: &str, folder: &str) -> Option<String> {
    let path = crate::platform::canonicalize(path).ok()?;
    let folder = crate::platform::canonicalize(folder).ok()?;
    file_links::within(path.to_str()?, folder.to_str()?)
}

/// The folders a shell command changes into with `cd`, the last first, from `cwd`. A folder the
/// shell would have to expand is left out, and so is what follows it.
pub fn changed_into(command: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let mut current = Some(cwd.to_path_buf());
    for step in command.split(['&', '|', ';', '\n', '(', ')']) {
        let mut words = step.split_whitespace();
        let changes = words.next().is_some_and(|word| {
            matches!(word.to_ascii_lowercase().as_str(), "cd" | "chdir" | "set-location" | "sl" | "pushd")
        });
        if !changes {
            continue;
        }
        let Some(operand) = words.find(|word| !word.starts_with('-') && !word.eq_ignore_ascii_case("/d")) else {
            continue;
        };
        let operand = operand.trim_matches(['"', '\'']);
        let expanded = operand.contains(['$', '`', '*', '?', '[', '{', '%']) || operand.starts_with('~');
        let windows = motile_protocol::paths::from_git_bash(operand);
        if cfg!(windows) && !expanded && motile_protocol::paths::is_drive_path(&windows) {
            current = Some(PathBuf::from(windows));
            folders.extend(current.clone());
            continue;
        }
        current = match current.filter(|_| !expanded) {
            Some(at) => file_links::normal(&at.join(operand).to_string_lossy()).map(PathBuf::from),
            None if !expanded && operand.starts_with('/') => file_links::normal(operand).map(PathBuf::from),
            None => None,
        };
        folders.extend(current.clone());
    }
    folders.reverse();
    folders
}

/// Whether a name that wasn't where it says can be searched for: a path relative to nothing in
/// particular, as `hub.rs` or `cloud/http.ts` is.
pub fn searchable(named: &str) -> bool {
    !named.starts_with(['/', '~']) && !named.starts_with("./") && !named.starts_with("../")
}

/// The files of `files`, by their paths inside `root`, that `named` may stand for: those of its
/// file name, of any case when none has it as written; or the one it names past a repeated end of
/// `root`, or else those whose path ends with it.
fn matches<'a>(named: &str, root: &str, files: &'a [String]) -> Vec<&'a String> {
    let file_name = |path: &'a String| path.rsplit('/').next().unwrap_or(path);
    if !named.contains('/') {
        let exact: Vec<&String> = files.iter().filter(|path| file_name(path) == named).collect();
        if !exact.is_empty() {
            return exact;
        }
        let folded = named.to_lowercase();
        return files.iter().filter(|path| file_name(path).to_lowercase() == folded).collect();
    }
    if let Some(past) = past_repeated_end(named, root)
        && let Some(found) = files.iter().find(|path| **path == past)
    {
        return vec![found];
    }
    let ending = format!("/{named}");
    files.iter().filter(|path| *path == named || path.ends_with(&ending)).collect()
}

/// `named` without the folders it starts with that `root` ends with: `api/src/a.rs` in `/srv/api`.
fn past_repeated_end(named: &str, root: &str) -> Option<String> {
    let parts: Vec<&str> = named.split('/').collect();
    let root = motile_protocol::paths::components(root);
    (1..=root.len().min(parts.len() - 1))
        .rev()
        .find(|count| root[root.len() - count..] == parts[..*count])
        .map(|count| parts[count..].join("/"))
}

/// The one file of `files` in `root` that `named` stands for.
fn pick(named: &str, root: &str, files: &[String]) -> Option<String> {
    match matches(named, root, files)[..] {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// The folders' lists of their files, kept a while, so that a turn that names many files lists
/// each folder once.
#[derive(Clone, Default)]
pub struct Listings(Arc<Mutex<HashMap<String, Listing>>>);

/// A folder's files, by their paths inside it, and when they were listed.
type Listing = (Instant, Arc<Vec<String>>);

impl Listings {
    async fn of(self, root: String, environment: Environment) -> (String, Arc<Vec<String>>) {
        let kept = self.0.lock().unwrap().get(&root).filter(|(at, _)| at.elapsed() < LISTING_KEPT).cloned();
        if let Some((_, listed)) = kept {
            return (root, listed);
        }
        let listed = Arc::new(files::listed(&root, &environment).await);
        self.0.lock().unwrap().insert(root.clone(), (Instant::now(), listed.clone()));
        (root, listed)
    }

    /// The lists of the `roots`' files, in their order, listed at once.
    async fn all_of(&self, roots: Vec<String>, environment: &Environment) -> Vec<(String, Arc<Vec<String>>)> {
        let mut listing = JoinSet::new();
        for root in roots.iter().cloned() {
            listing.spawn(self.clone().of(root, environment.clone()));
        }
        let mut listed = listing.join_all().await;
        listed.sort_by_key(|(root, _)| roots.iter().position(|wanted| wanted == root));
        listed
    }
}

/// Where the files a reply names are, searched for by name: inside `folder` by their paths there,
/// elsewhere absolute.
pub struct Search<'a> {
    pub folder: &'a str,
    /// The other projects' folders.
    pub projects: Vec<String>,
    /// The folders the agent `cd`ed into, the last first.
    pub worked_in: &'a [PathBuf],
    pub readable: &'a Readable,
    pub listings: &'a Listings,
    pub environment: &'a Environment,
}

impl Search<'_> {
    /// The file each of `names` stands for: the one of the thread's folder, else the one every
    /// other project agrees on, else the one of the last folder the agent worked in that has one.
    pub async fn find(self, names: &[String]) -> HashMap<String, String> {
        let mut found = HashMap::new();
        let own = self.listings.all_of(vec![self.folder.to_string()], self.environment).await;
        for named in names {
            if let Some(path) = own.first().and_then(|(root, listed)| pick(named, root, listed)) {
                found.insert(named.clone(), path);
            }
        }
        let left = |found: &HashMap<String, String>| -> Vec<String> {
            names.iter().filter(|named| !found.contains_key(*named)).cloned().collect()
        };
        let unfound = left(&found);
        if !unfound.is_empty() && !self.projects.is_empty() {
            let projects = self.listings.all_of(self.projects.clone(), self.environment).await;
            for named in &unfound {
                let mut agreed: Vec<String> = projects
                    .iter()
                    .flat_map(|(root, listed)| {
                        matches(named, root, listed).into_iter().map(move |path| paths::join(root, path))
                    })
                    .collect();
                agreed.sort();
                agreed.dedup();
                if let [one] = &agreed[..]
                    && self.readable.file(one).is_ok()
                {
                    found.insert(named.clone(), one.clone());
                }
            }
        }
        let unfound = left(&found);
        if !unfound.is_empty() && !self.worked_in.is_empty() {
            let roots = self.worked_in.iter().take(SEARCHED_WORKED_IN).map(|root| root.to_string_lossy().into_owned());
            let worked_in = self.listings.all_of(roots.collect(), self.environment).await;
            for named in &unfound {
                let first =
                    worked_in.iter().find_map(|(root, listed)| Some(paths::join(root, &pick(named, root, listed)?)));
                if let Some(path) = first.filter(|path| self.readable.file(path).is_ok()) {
                    found.insert(named.clone(), path);
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(paths: &[PathBuf]) {
        for path in paths {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
    }

    #[test]
    fn a_named_file_is_found_in_the_folder_then_where_the_agent_worked() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonicalize(temporary.path()).unwrap();
        let folder = dir.join("project");
        let clone = dir.join("clone");
        write(&[folder.join("src/hub.rs"), clone.join("src/hub.rs"), clone.join("packages/keys.ts")]);
        let readable = Readable::new("/nowhere", &dir.join("data"), &[]);
        let folder = folder.to_string_lossy().into_owned();
        let find = |named: &str| find(&readable, named, &folder, std::slice::from_ref(&clone));

        assert_eq!(find("src/hub.rs").as_deref(), Some("src/hub.rs"));
        assert_eq!(find(&format!("{folder}/src/hub.rs")).as_deref(), Some("src/hub.rs"));
        assert_eq!(find("packages/keys.ts").map(PathBuf::from), Some(clone.join("packages/keys.ts")));
        assert_eq!(find("../clone/packages/keys.ts"), find("packages/keys.ts"));
        assert_eq!(find("src/gone.rs"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_folders_a_command_changes_into_are_read_from_its_cds() {
        let cwd = Path::new("/srv/api");
        let command = "mkdir -p /tmp/r && cd /tmp/r && (test -d t3 || git clone x) && cd t3; cd ../t3/src && ls";
        assert_eq!(changed_into(command, cwd), ["/tmp/r/t3/src", "/tmp/r/t3", "/tmp/r"].map(PathBuf::from));
        assert_eq!(changed_into("cd \"$HOME/x\" && cd y && cd /a", cwd), [PathBuf::from("/a")]);
        assert!(changed_into("git status", cwd).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn the_folders_a_command_changes_into_are_read_from_its_cds() {
        let cwd = Path::new(r"C:\srv\api");
        let command = r"mkdir C:\tmp\r && cd C:\tmp\r && cd t3; cd ../t3/src && dir";
        assert_eq!(changed_into(command, cwd), [r"C:\tmp\r\t3\src", r"C:\tmp\r\t3", r"C:\tmp\r"].map(PathBuf::from));
        assert_eq!(changed_into("cd /d D:\\work && cd /c/Users", cwd), [r"C:\Users", r"D:\work"].map(PathBuf::from));
        assert!(changed_into("git status", cwd).is_empty());
    }

    #[test]
    fn a_name_stands_for_the_one_file_of_its_name_or_ending() {
        let files: Vec<String> =
            ["src/hub.rs", "src/a/mod.rs", "src/b/mod.rs", "web/cloud/http.ts", "web/README.md", "api/src/x.rs"]
                .map(String::from)
                .into();
        let pick = |named: &str| pick(named, "/srv/api", &files);

        assert_eq!(pick("hub.rs").as_deref(), Some("src/hub.rs"));
        assert_eq!(pick("readme.md").as_deref(), Some("web/README.md"));
        assert_eq!(pick("cloud/http.ts").as_deref(), Some("web/cloud/http.ts"));
        assert_eq!(pick("api/src/hub.rs").as_deref(), Some("src/hub.rs"));
        assert_eq!(pick("api/src/x.rs").as_deref(), Some("api/src/x.rs"));
        for unsure in ["mod.rs", "gone.rs", "other/hub.rs"] {
            assert_eq!(pick(unsure), None, "{unsure}");
        }
    }

    #[tokio::test]
    async fn names_are_searched_in_the_folder_then_the_projects_then_where_the_agent_worked() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonicalize(temporary.path()).unwrap();
        let (folder, web, docs, clone) = (dir.join("api"), dir.join("web"), dir.join("docs"), dir.join("clone"));
        write(&[
            folder.join("src/hub.rs"),
            web.join("src/hub.rs"),
            web.join("cloud/http.ts"),
            docs.join("guide/style.md"),
            web.join("guide/style.md"),
            clone.join("packages/keys.ts"),
        ]);
        let at = |path: PathBuf| path.to_string_lossy().into_owned();
        let readable = Readable::new("/nowhere", &dir.join("data"), &[]);
        let worked_in = [clone.clone()];
        let search = Search {
            folder: &at(folder),
            projects: vec![at(web.clone()), at(docs)],
            worked_in: &worked_in,
            readable: &readable,
            listings: &Listings::default(),
            environment: &Environment::fixed(HashMap::new(), HashMap::new()),
        };
        let names = ["hub.rs", "http.ts", "style.md", "keys.ts", "gone.rs"].map(String::from);
        let found = search.find(&names).await;

        assert_eq!(found.get("hub.rs").map(String::as_str), Some("src/hub.rs"));
        assert_eq!(found.get("http.ts").map(PathBuf::from), Some(web.join("cloud/http.ts")));
        assert_eq!(found.get("keys.ts").map(PathBuf::from), Some(clone.join("packages/keys.ts")));
        assert_eq!((found.get("style.md"), found.get("gone.rs")), (None, None));
    }
}
