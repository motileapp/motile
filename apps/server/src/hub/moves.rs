//! Moving a thread to another server it links to: its conversation, its commits the remote doesn't
//! have, its uncommitted changes and its new files go over the link, and it goes on there in a
//! worktree of its own on its branch, while it stays here to read. Ignored files stay. The images,
//! videos and files it shows follow after it, as `moved_media.rs` has it.
//!
//! And moving one to another project of its own server, between a project and No project, where
//! its files stay.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use iroh::endpoint::RecvStream;
use motile_protocol::error_text;
use motile_protocol::link::{LinkReply, LinkRequest, MovedThread};
use motile_protocol::wire::{Actor, ItemKind, NewThread, Project, ServerReason, Thread, ThreadAt};
use tokio::io::AsyncReadExt;

use super::linked::refuse_if_moved;
use super::{Caller, Hub, Live, NewMessage, TitleSource, file_name, thread_worktree};
use crate::git;
use crate::links::Links;
use crate::relocate;
use crate::store::StoredWorktree;

const NO_LINKS: &str = "This server can't reach the account's other servers.";
const WORK: &str = "work.tar";

/// A folder of its own for a move's work, gone with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let folder = std::env::temp_dir().join(format!("motile-move-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Hub {
    /// Moves the idle thread to `to`, a server this one links to, and answers with its id there.
    pub async fn move_thread(self: &Arc<Self>, thread_id: &str, to: &str, by: Actor) -> anyhow::Result<String> {
        self.refuse_bot_chat(thread_id)?;
        let links = self.links().context(NO_LINKS)?;
        let to = self.other_server(Some(to)).await?.context("The thread is on that server already.")?;
        if !links.access.links_to(links.me(), &to).await {
            links.access.refresh().await;
        }
        if !links.access.links_to(links.me(), &to).await {
            bail!("This server isn't connected to that one. Connect them in Settings > Servers first.");
        }
        let thread = {
            let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
            refuse_if_moved(&live)?;
            if !idle(&live) {
                bail!("The thread is working. Move it once its turn has ended.");
            }
            live.flush(&self.store)?;
            live.let_go();
            live.moving = true;
            live.stored.thread.clone()
        };
        let sent = self.send_thread(&links, &to, &thread, by).await;
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        live.moving = false;
        let moved_id = sent?;
        live.stored.thread.moved_to = Some(ThreadAt { server: to, thread_id: moved_id.clone() });
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(moved_id)
    }

    /// Moves the idle thread to another project of this server: into the project's folder, or a new
    /// empty folder of its own for No project. Its files stay where they were. Unless its folder
    /// stays the same, its agent goes on in a new session that is told the conversation so far.
    pub async fn move_to_project(&self, thread_id: &str, project_id: &str) -> anyhow::Result<()> {
        self.refuse_bot_chat(thread_id)?;
        let projects = self.projects_of(&self.projects.lock().await);
        let project = projects.into_iter().find(|project| project.id == project_id);
        let project = project.context("That project is no longer on your server.")?;
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        refuse_project_move(&live)?;
        if live.stored.thread.project_id == project.id {
            bail!("The thread is in that project already.");
        }
        let thread = &live.stored.thread;
        let cwd = match project.no_project {
            true => self.make_no_project_folder(&thread.id, &thread.title, super::now())?,
            false => project.path,
        };
        live.let_go();
        if cwd != live.stored.thread.cwd {
            self.store.forget_sessions(thread_id)?;
            live.stored.session_id = None;
        }
        live.stored.thread.project_id = project.id;
        live.stored.thread.cwd = cwd;
        self.store.save_thread(&live.stored)?;
        self.refresh_context(&mut live)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// Moves the folder of the idle thread without a project among the projects, named after its
    /// words, adds it as a project and moves the thread into it, where it goes on in the same
    /// session. Answers with the project's id.
    pub async fn turn_into_project(&self, thread_id: &str) -> anyhow::Result<String> {
        self.refuse_bot_chat(thread_id)?;
        let cwd = {
            let live = self.live_or(thread_id, "That thread no longer exists.").await?;
            refuse_project_move(&live)?;
            live.stored.thread.cwd.clone()
        };
        if Path::new(&cwd).parent() != Some(self.no_project_folder.as_path()) {
            bail!("Only a thread without a project, in a folder of its own, can become a project.");
        }
        let working = self
            .each_thread(|live| (live.busy() && Path::new(&live.stored.thread.cwd).starts_with(&cwd)).then_some(()));
        if !working.await.is_empty() {
            bail!("Another thread is working in its folder. Try again once it stops.");
        }
        self.let_go_of_folder(thread_id).await;
        let root = self.projects_root()?;
        let name = relocate::free_name(&root, &relocate::project_name(file_name(&cwd)), |_| false);
        let folder = root.join(name).to_string_lossy().into_owned();
        crate::platform::rename(Path::new(&cwd), Path::new(&folder))
            .await
            .with_context(|| format!("{cwd} can't be moved to {folder}."))?;
        self.follow_folder(&cwd, &folder).await?;
        let project_id = self.add_project(&folder).await?;
        self.move_to_project(thread_id, &project_id).await?;
        Ok(project_id)
    }

    /// Has every thread that worked in `from` work where it moved to.
    async fn follow_folder(&self, from: &str, to: &str) -> anyhow::Result<()> {
        let moves = relocate::Moves::new(vec![(from.to_string(), to.to_string())]);
        let moved = self
            .each_thread(|live| {
                let cwd = moves.path(&live.stored.thread.cwd)?;
                live.stored.thread.cwd = cwd;
                Some((self.store.save_thread(&live.stored), live.stored.thread.clone()))
            })
            .await;
        for (saved, thread) in moved {
            saved?;
            self.announce(&thread);
        }
        Ok(())
    }

    /// Moves the thread its agent asked to move, now that its turn has ended, or says why it couldn't.
    pub(super) async fn move_once_idle(self: Arc<Self>, thread_id: String, to: String) {
        let by = self.agent_actor(&Caller::local(&thread_id)).await;
        let Err(error) = self.move_thread(&thread_id, &to, by).await else { return };
        let Some(mut live) = self.live(&thread_id).await else { return };
        let message = format!("The thread couldn't move: {}", error_text(&error));
        if let Err(error) = live.append(&self.store, ItemKind::Error { message, sign_in: None }) {
            tracing::error!(thread_id, "couldn't say a move failed: {error:#}");
        }
    }

    /// Sends the thread and its work to `to`, which answers with the thread's id there.
    async fn send_thread(&self, links: &Links, to: &str, thread: &Thread, by: Actor) -> anyhow::Result<String> {
        let projects = self.projects_of(&self.projects.lock().await);
        let project = projects.into_iter().find(|project| project.id == thread.project_id);
        let project = project.context("The thread's project is no longer on this server.")?;
        let scratch = Scratch::new()?;
        let work = scratch.0.join("work");
        std::fs::create_dir_all(&work)?;
        let in_repository = !project.no_project && self.in_repository(&thread.cwd);
        if in_repository {
            git::pack_work(&thread.cwd, &self.environment, &work).await?;
        } else if project.no_project {
            let (folder, files) = (PathBuf::from(&thread.cwd), work.join("files"));
            tokio::task::spawn_blocking(move || {
                std::fs::create_dir_all(&files).and_then(|()| copy_into(&folder, &files))
            })
            .await??;
        }
        let tar = scratch.0.join(WORK);
        let packed = (work.clone(), tar.clone());
        let work_bytes = tokio::task::spawn_blocking(move || pack(&packed.0, &packed.1)).await??;
        let items = self.store.items_since(&thread.id, 0)?;
        self.store.owe_media(to, &items)?;
        let moved = MovedThread {
            thread: thread.clone(),
            items,
            origin: project.origin.clone(),
            project_name: project.name.clone(),
            branch: match in_repository {
                true => git::branch_of(&thread.cwd, &self.environment).await,
                false => None,
            },
            head: match in_repository {
                true => git::head_commit(&thread.cwd, &self.environment).await,
                false => None,
            },
            work_bytes,
            no_project: project.no_project,
            by,
        };
        let (mut send, recv) = links.open(to, &LinkRequest::Move { moved: Box::new(moved) }).await?;
        let mut file = tokio::fs::File::open(&tar).await?;
        tokio::io::copy(&mut file, &mut send).await?;
        send.finish()?;
        match links.answer(recv).await? {
            LinkReply::Moved { thread_id } => Ok(thread_id),
            LinkReply::Error { message } => bail!(message),
            other => bail!("The other server answered {other:?}."),
        }
    }

    /// Takes in a thread `from` moves here: finds its project, makes it a worktree on its branch with
    /// its work, and starts it going on from its conversation. Refused, nothing here changes.
    pub(super) async fn receive_move(
        self: &Arc<Self>,
        from: &str,
        moved: MovedThread,
        recv: &mut RecvStream,
    ) -> anyhow::Result<String> {
        let scratch = Scratch::new()?;
        let tar = scratch.0.join(WORK);
        let mut file = tokio::fs::File::create(&tar).await?;
        let copied = tokio::io::copy(&mut (&mut *recv).take(moved.work_bytes), &mut file).await?;
        if copied != moved.work_bytes {
            bail!("The thread's work didn't arrive whole.");
        }
        if cfg!(windows) {
            let checked = tar.clone();
            if let Some(name) = tokio::task::spawn_blocking(move || name_windows_refuses(&checked)).await?? {
                bail!("{name} can't be kept on Windows, so the thread stays where it is.");
            }
        }
        let work = scratch.0.join("work");
        let unpacked = (tar.clone(), work.clone());
        tokio::task::spawn_blocking(move || tar::Archive::new(std::fs::File::open(&unpacked.0)?).unpack(&unpacked.1))
            .await??;
        let (project, folder, branch) = match moved.no_project {
            true => {
                let (project, folder) = self.place_without_project(&moved, &work).await?;
                (project, folder, None)
            }
            false => {
                let project = self.project_for_move(&moved).await?;
                let (folder, branch) = self.check_out_moved(&project, &moved, &work).await?;
                (project, folder, branch)
            }
        };
        let source = &moved.thread;
        let account = self.account_of(source);
        let new_thread = NewThread {
            id: None,
            project_id: project.id.clone(),
            agent: source.agent,
            agent_account: Some(account.id),
            model: source.model.clone(),
            effort: source.effort.clone(),
            access: source.access,
            worktree: None,
            from: None,
            side_chat_of: None,
            server_group: None,
        };
        let mut stored = self.new_thread(new_thread, &source.title, &[], Some(folder)).await?;
        stored.thread.title = source.title.clone();
        stored.title_source = TitleSource::Generated;
        stored.thread.last_run = source.last_run.clone();
        stored.thread.moved_from = Some(ThreadAt { server: from.to_string(), thread_id: source.id.clone() });
        let base = project.branch.clone().unwrap_or_default();
        stored.worktree = branch.map(|branch| StoredWorktree::new(branch, base));
        self.store.save_thread(&stored)?;
        let thread_id = stored.thread.id.clone();
        self.store.await_media(&thread_id, from, &moved.items)?;
        if let Some((thread_id, worktree)) = thread_worktree(&stored) {
            self.lock_worktrees().insert(thread_id, worktree);
        }
        let mut live = Live::new(stored, self.media.clone(), self.readable.clone());
        live.take_history(&self.store, moved.items)?;
        self.announce(&live.stored.thread);
        self.add_thread(live);
        self.moved_media_due.notify_one();
        // The agent asked to move to go on with its task here.
        if let Actor::Agent { .. } = moved.by {
            let server = match self.links() {
                Some(links) => links.access.account_servers().await.remove(from).map(|server| server.name),
                None => None,
            };
            let text = format!(
                "This thread moved here from {} with your work. Go on with your task.",
                server.unwrap_or_else(|| "another server".to_string())
            );
            let by = Actor::Server { reason: ServerReason::Moved };
            self.send(Some(thread_id.clone()), None, NewMessage::text(text, by)).await?;
        }
        Ok(thread_id)
    }

    /// The project here with the moved thread's repository, cloned when this server lacks it.
    async fn project_for_move(&self, moved: &MovedThread) -> anyhow::Result<Project> {
        let name = &moved.project_name;
        let origin = moved.origin.as_deref().with_context(|| {
            format!(
                "Can't move a thread whose project has no remote. Add a remote to {name} and push it, so the other server can get it, then move the thread."
            )
        })?;
        self.project_of_origin(origin, name).await
    }

    /// A moved thread without a project: a folder of its own among this server's, with its files.
    async fn place_without_project(&self, moved: &MovedThread, work: &Path) -> anyhow::Result<(Project, String)> {
        let projects = self.projects_of(&self.projects.lock().await);
        let project = projects
            .into_iter()
            .find(|project| project.no_project)
            .context("This server has no place for threads without a project.")?;
        let source = &moved.thread;
        let folder = self.make_no_project_folder(&source.id, &source.title, super::now())?;
        let files = work.join("files");
        if files.is_dir() {
            let (from, to) = (files, PathBuf::from(&folder));
            tokio::task::spawn_blocking(move || copy_into(&from, &to)).await??;
        }
        Ok((project, folder))
    }

    /// The project here whose repository `origin` is, cloned when this server lacks it.
    pub(super) async fn project_of_origin(&self, origin: &str, name: &str) -> anyhow::Result<Project> {
        let projects = self.projects_of(&self.projects.lock().await);
        if let Some(found) = projects.into_iter().find(|project| project.origin.as_deref() == Some(origin)) {
            return Ok(found);
        }
        let project_id = match origin.strip_prefix("github.com/") {
            Some(repo) => self.clone_repo(repo, None).await?,
            None if origin.starts_with('/') || motile_protocol::paths::is_drive_path(origin) => {
                let path = self.projects_root()?.join(file_name(origin));
                let folder = path.to_string_lossy().into_owned();
                match path.exists() {
                    true if git::origin_of(&folder).as_deref() == Some(origin) => {}
                    true => bail!("{folder} is already on this server and isn't {name}."),
                    false => git::clone(origin, &folder, &self.environment).await?,
                }
                self.add_project(&folder).await?
            }
            None => bail!("This server doesn't have {name}, and can only clone it from GitHub."),
        };
        self.project_named(&project_id).await
    }

    /// Makes the moved thread a worktree of the project at its commit, on its branch, or on one of
    /// its own when that is checked out here, with its work. Answers with the folder and its branch.
    async fn check_out_moved(
        &self,
        project: &Project,
        moved: &MovedThread,
        work: &Path,
    ) -> anyhow::Result<(String, Option<String>)> {
        let (repository, environment) = (project.path.as_str(), &self.environment);
        let head = moved.head.as_deref().context("The thread's folder has no commit to go on from.")?;
        if let Some(problem) = git::fetch(repository, environment).await {
            tracing::debug!("couldn't fetch before taking in a thread: {problem}");
        }
        let bundle = work.join("commits.bundle");
        if bundle.exists() {
            git::unbundle(repository, environment, &bundle).await?;
        }
        if !git::has_commit_named(repository, environment, head).await {
            bail!("This server can't find the thread's commit {}. Push it, then move the thread.", short(head));
        }
        let mut branch = moved.branch.clone();
        if let Some(name) = &moved.branch {
            let local = format!("refs/heads/{name}");
            if git::has_commit_named(repository, environment, &local).await
                && !git::is_ancestor(repository, environment, &local, head).await
            {
                bail!("{name} has commits on this server that the thread's doesn't. Bring them into its branch first.");
            }
            if git::checked_out_at(repository, environment, name).await.is_some() {
                branch = Some(git::free_branch_name(repository, environment, name).await);
            }
        }
        let worktree: String = uuid::Uuid::new_v4().simple().to_string().chars().take(8).collect();
        let folder = self.worktrees_folder.join(file_name(repository)).join(worktree);
        let folder = folder.to_string_lossy().into_owned();
        git::add_worktree_at(repository, environment, &folder, branch.as_deref(), head).await?;
        let applied = async {
            let patch = work.join("changes.patch");
            if patch.metadata().is_ok_and(|patch| patch.len() > 0) {
                git::apply_patch(&folder, environment, &patch).await?;
            }
            let files = work.join("files");
            if files.is_dir() {
                copy_into(&files, Path::new(&folder))?;
            }
            anyhow::Ok(())
        };
        if let Err(error) = applied.await {
            let _ = git::remove_worktree(repository, environment, &folder).await;
            return Err(error.context("The thread's changes don't apply here."));
        }
        Ok((folder, branch))
    }
}

/// Why the thread can't move to another project now, if it can't.
fn refuse_project_move(live: &Live) -> anyhow::Result<()> {
    refuse_if_moved(live)?;
    if live.stored.thread.side_chat_of().is_some() {
        bail!("A side chat stays in the folder of its thread.");
    }
    if live.stored.worktree.is_some() {
        bail!("A thread in a worktree stays in its project, with its branch.");
    }
    if !idle(live) {
        bail!("The thread is working. Move it once its turn has ended.");
    }
    Ok(())
}

/// Whether the thread's agent has nothing left to do or ask.
fn idle(live: &Live) -> bool {
    let thread = &live.stored.thread;
    !live.busy() && !thread.running && !thread.monitoring && live.activity.approvals.is_empty()
}

/// Puts the work in a tar, and answers with its size.
/// The first path in the archive Windows can't hold: a name with `\\ : * ? " < > |`, one of a
/// device, one ending in a dot or a space, or two that differ only by case.
fn name_windows_refuses(tar: &Path) -> std::io::Result<Option<String>> {
    let mut archive = tar::Archive::new(std::fs::File::open(tar)?);
    let mut seen = std::collections::HashSet::new();
    for entry in archive.entries()? {
        let entry = entry?;
        let path = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let refused = path.split('/').filter(|name| !name.is_empty() && *name != ".").any(|name| {
            let stem = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
            let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                || (stem.len() == 4 && ["com", "lpt"].contains(&&stem[..3]) && stem.as_bytes()[3].is_ascii_digit());
            device
                || name.ends_with(['.', ' '])
                || name.chars().any(|character| character.is_control() || "\\:*?\"<>|".contains(character))
        });
        if refused || !seen.insert(path.trim_end_matches('/').to_lowercase()) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn pack(work: &Path, into: &Path) -> std::io::Result<u64> {
    let mut builder = tar::Builder::new(std::fs::File::create(into)?);
    for name in ["commits.bundle", "changes.patch"] {
        if work.join(name).is_file() {
            builder.append_path_with_name(work.join(name), name)?;
        }
    }
    if work.join("files").is_dir() {
        builder.append_dir_all("files", work.join("files"))?;
    }
    builder.into_inner()?.metadata().map(|metadata| metadata.len())
}

fn copy_into(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_into(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}
