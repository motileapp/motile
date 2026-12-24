//! The files a moved thread takes along: gathered into `files/` beside `links.json`, which lists the
//! links among them, as an archive can't make links on Windows. Placed where the thread goes on.

use std::path::{Component, Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

const FILES: &str = "files";
pub const LINKS: &str = "links.json";

#[derive(Serialize, Deserialize)]
struct Link {
    path: String,
    /// Relative to the link when it leads into the folder it was gathered from.
    target: String,
}

/// Copies `paths` of `folder`, files, links or whole folders, into `work`.
pub fn gather(folder: &Path, paths: &[&str], work: &Path) -> anyhow::Result<()> {
    let mut links = Vec::new();
    for path in paths {
        gather_path(folder, Path::new(path), &work.join(FILES), &mut links)?;
    }
    if links.is_empty() {
        return Ok(());
    }
    std::fs::write(work.join(LINKS), serde_json::to_vec(&links)?)?;
    Ok(())
}

fn gather_path(folder: &Path, path: &Path, files: &Path, links: &mut Vec<Link>) -> anyhow::Result<()> {
    let (source, copy) = (folder.join(path), files.join(path));
    let failed = || format!("{} can't be copied.", source.display());
    let kind = std::fs::symlink_metadata(&source).with_context(failed)?.file_type();
    if kind.is_symlink() {
        let target = std::fs::read_link(&source).with_context(failed)?;
        links.push(Link { path: portable(path), target: portable(&relative_target(folder, path, &target)) });
        return Ok(());
    }
    if kind.is_dir() {
        std::fs::create_dir_all(&copy).with_context(failed)?;
        for entry in std::fs::read_dir(&source).with_context(failed)? {
            gather_path(folder, &path.join(entry.with_context(failed)?.file_name()), files, links)?;
        }
        return Ok(());
    }
    // Sockets and pipes mean nothing on another machine.
    if !kind.is_file() {
        return Ok(());
    }
    if let Some(parent) = copy.parent() {
        std::fs::create_dir_all(parent).with_context(failed)?;
    }
    std::fs::copy(&source, &copy).with_context(failed)?;
    Ok(())
}

/// An absolute target inside `folder` as seen from the link at `path`, so that it still leads there
/// in another folder. Any other as it is.
fn relative_target(folder: &Path, path: &Path, target: &Path) -> PathBuf {
    let target = dunce::simplified(target);
    let resolved = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let Ok(inside) = target.strip_prefix(folder).or_else(|_| target.strip_prefix(&resolved)) else {
        return target.to_path_buf();
    };
    let above = path.parent().into_iter().flat_map(Path::components).map(|_| Component::ParentDir);
    let relative: PathBuf = above.chain(inside.components()).collect();
    match relative.as_os_str().is_empty() {
        true => PathBuf::from("."),
        false => relative,
    }
}

fn portable(path: &Path) -> String {
    let path = path.to_string_lossy();
    match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path.into_owned(),
    }
}

/// Puts what `gather` left in `work` into `folder`: the links last, so no file is written through one.
pub fn place(work: &Path, folder: &Path) -> anyhow::Result<()> {
    let files = work.join(FILES);
    if files.is_dir() {
        copy_into(&files, folder)?;
    }
    let listed = work.join(LINKS);
    if !listed.is_file() {
        return Ok(());
    }
    let links: Vec<Link> = serde_json::from_slice(&std::fs::read(listed)?)?;
    for link in links {
        let path = Path::new(&link.path);
        if !path.components().all(|component| matches!(component, Component::Normal(_))) {
            anyhow::bail!("{} isn't in the thread's folder.", link.path);
        }
        let at = folder.join(path);
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::platform::place_link(Path::new(&link.target), &at)
            .with_context(|| format!("The link {} can't be made.", link.path))?;
    }
    Ok(())
}

fn copy_into(from: &Path, to: &Path) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_into(&entry.path(), &target)?;
            continue;
        }
        std::fs::copy(entry.path(), &target).with_context(|| format!("{} can't be written.", target.display()))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_folders_links_lead_to_the_same_files_where_it_moves_and_its_sockets_stay() {
        let (from, work, to) =
            (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = from.path().join("app/node_modules/.pnpm/svelte");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("index.js"), "svelte").unwrap();
        symlink(".pnpm/svelte", from.path().join("app/node_modules/svelte")).unwrap();
        symlink(&store, from.path().join("app/absolute")).unwrap();
        symlink("gone", from.path().join("dangling")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(from.path().join("socket")).unwrap();

        gather(from.path(), &[""], work.path()).unwrap();
        drop(from);
        place(work.path(), to.path()).unwrap();

        let at = |path: &str| to.path().join(path);
        assert_eq!(std::fs::read_link(at("app/node_modules/svelte")).unwrap(), Path::new(".pnpm/svelte"));
        assert_eq!(std::fs::read_to_string(at("app/node_modules/svelte/index.js")).unwrap(), "svelte");
        assert_eq!(std::fs::read_to_string(at("app/absolute/index.js")).unwrap(), "svelte");
        assert_eq!(std::fs::read_link(at("dangling")).unwrap(), Path::new("gone"));
        assert!(!at("socket").exists());
    }

    #[test]
    fn a_link_outside_the_folder_is_refused() {
        let (work, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(work.path().join(LINKS), r#"[{"path": "../out", "target": "in"}]"#).unwrap();

        assert!(place(work.path(), to.path()).is_err());
        assert!(!to.path().parent().unwrap().join("out").exists());
    }
}
