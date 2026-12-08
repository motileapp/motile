//! Moving a thread to another server it links to: its conversation, its commits the remote doesn't
//! have, its uncommitted changes and its new files go over the link, and it goes on there in a
//! worktree of its own on its branch, while it stays here to read. Ignored files stay.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use iroh::endpoint::RecvStream;
use motile_protocol::error_text;
use motile_protocol::link::{LinkReply, LinkRequest, MovedThread};
use motile_protocol::wire::{Actor, ItemKind, NewThread, Project, ServerReason, Thread, ThreadAt};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use super::linked::refuse_if_moved;
use super::{Caller, Hub, Live, NewMessage, TitleSource, file_name, thread_worktree};
use crate::git;
use crate::links::Links;
use crate::store::StoredWorktree;

const NO_LINKS: &str = "This server can't reach the account's other servers.";
const WORK: &str = "work.tar";
/// The moves sent to a server that may have taken them, by thread, until it answers.
const MOVES_UNDER_WAY: &str = "moves_under_way";
/// How long a move whose answer didn't come waits before it is sent again, at first and at most.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(300);
/// How long a move sent again waits for the first one with its id, which may clone a repository.
const MOVE_RUNS_WITHIN: Duration = Duration::from_secs(crate::mcp::TOOL_TIMEOUT_SECS);

/// A move sent to `to` with its id, which the thread waits for: it runs nowhere until `to` answers.
#[derive(Serialize, Deserialize, Clone)]
struct UnderWay {
    to: String,
    transfer_id: String,
    by: Actor,
}

/// Keeps changes to the moves under way one at a time.
static UNDER_WAY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// How a move went.
enum Sent {
    Moved(String),
    /// The other server refused it, and has nothing of it.
    Refused(anyhow::Error),
    /// It never left.
    Unsent(anyhow::Error),
    /// It left, and no answer came: the other server may have it.
    Lost(anyhow::Error),
}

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
        // A server that knows a move by its id makes no second thread of it when it comes again, so
        // the move is kept before it goes, and the thread runs nowhere until the answer comes.
        let transfer_id = match links.keeps_ids(&to).await {
            true => {
                let transfer_id = uuid::Uuid::now_v7().to_string();
                let under_way = UnderWay { to: to.clone(), transfer_id: transfer_id.clone(), by: by.clone() };
                if let Err(error) = self.keep_under_way(thread_id, Some(under_way)) {
                    self.stop_moving(thread_id).await;
                    return Err(error);
                }
                Some(transfer_id)
            }
            false => None,
        };
        let kept = transfer_id.is_some();
        let sent = self.send_thread(&links, &to, &thread, by, transfer_id).await;
        if kept && matches!(sent, Sent::Lost(_)) {
            tokio::spawn(self.clone().finish_move(thread_id.to_string()));
        }
        self.settle_move(thread_id, &to, sent, kept).await
    }

    /// Takes in the answer to a move: the thread moved, or stays here, or waits for the server that
    /// may have it, to which `finish_move` sends it again until that server answers.
    async fn settle_move(&self, thread_id: &str, to: &str, sent: Sent, kept: bool) -> anyhow::Result<String> {
        let error = match sent {
            Sent::Moved(moved_id) => {
                if let Some(mut live) = self.live(thread_id).await {
                    live.moving = false;
                    let moved_to = ThreadAt { server: to.to_string(), thread_id: moved_id.clone() };
                    live.stored.thread.moved_to = Some(moved_to);
                    self.store.save_thread(&live.stored)?;
                    self.announce(&live.stored.thread);
                }
                self.keep_under_way(thread_id, None)?;
                return Ok(moved_id);
            }
            Sent::Lost(error) if kept => {
                return Err(error.context(
                    "The other server didn't answer, and may have the thread. The move is sent again until it \
                     answers, and the thread waits here meanwhile.",
                ));
            }
            Sent::Refused(error) | Sent::Unsent(error) | Sent::Lost(error) => error,
        };
        if kept {
            self.keep_under_way(thread_id, None)?;
        }
        self.stop_moving(thread_id).await;
        Err(error)
    }

    async fn stop_moving(&self, thread_id: &str) {
        if let Some(mut live) = self.live(thread_id).await {
            live.moving = false;
        }
    }

    /// The moves under way, by thread.
    fn moves_under_way(&self) -> HashMap<String, UnderWay> {
        self.store.setting(MOVES_UNDER_WAY).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }

    fn keep_under_way(&self, thread_id: &str, under_way: Option<UnderWay>) -> anyhow::Result<()> {
        let _one_at_a_time = UNDER_WAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut moves = self.moves_under_way();
        match under_way {
            Some(under_way) => moves.insert(thread_id.to_string(), under_way),
            None => moves.remove(thread_id),
        };
        let kept = (!moves.is_empty()).then(|| serde_json::to_string(&moves)).transpose()?;
        self.store.set_setting(MOVES_UNDER_WAY, kept.as_deref())?;
        Ok(())
    }

    /// Keeps the threads whose move was under way when the server stopped from running here, and
    /// sends them again until the servers they went to answer.
    pub(super) fn finish_moves(self: &Arc<Self>) {
        for thread_id in self.moves_under_way().into_keys() {
            if let Some(slot) = self.slot(&thread_id)
                && let Ok(mut live) = slot.live.try_lock()
            {
                live.moving = true;
            }
            tokio::spawn(self.clone().finish_move(thread_id));
        }
    }

    /// Sends the thread under way again, with the same id, until its server answers.
    async fn finish_move(self: Arc<Self>, thread_id: String) {
        let Some(links) = self.links() else { return };
        let mut pause = FIRST_RETRY;
        loop {
            let Some(under_way) = self.moves_under_way().remove(&thread_id) else { return };
            let thread = match self.live(&thread_id).await {
                Some(mut live) if live.stored.thread.moved_to.is_none() => {
                    live.moving = true;
                    live.stored.thread.clone()
                }
                _ => {
                    if let Err(error) = self.keep_under_way(&thread_id, None) {
                        tracing::error!(thread_id, "couldn't forget a move: {error:#}");
                    }
                    return;
                }
            };
            let UnderWay { to, transfer_id, by } = under_way;
            let sent = match self.send_thread(&links, &to, &thread, by, Some(transfer_id)).await {
                Sent::Unsent(error) | Sent::Lost(error) => {
                    tracing::info!(thread_id, "a moved thread's server didn't answer; sending it again: {error:#}");
                    tokio::time::sleep(pause).await;
                    pause = (pause * 2).min(LAST_RETRY);
                    continue;
                }
                settled => settled,
            };
            let Err(error) = self.settle_move(&thread_id, &to, sent, true).await else { return };
            let Some(mut live) = self.live(&thread_id).await else { return };
            let message = format!("The thread couldn't move: {}", error_text(&error));
            if let Err(error) = live.append(&self.store, ItemKind::Error { message, sign_in: None }) {
                tracing::error!(thread_id, "couldn't say a move failed: {error:#}");
            }
            return;
        }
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
    async fn send_thread(
        &self,
        links: &Links,
        to: &str,
        thread: &Thread,
        by: Actor,
        transfer_id: Option<String>,
    ) -> Sent {
        let (moved, _scratch, tar) = match self.pack_thread(thread, by, transfer_id).await {
            Ok(packed) => packed,
            Err(error) => return Sent::Unsent(error),
        };
        let (mut send, recv) = match links.open(to, &LinkRequest::Move { moved: Box::new(moved) }).await {
            Ok(stream) => stream,
            Err(error) => return Sent::Unsent(error),
        };
        let delivered = async {
            let mut file = tokio::fs::File::open(&tar).await?;
            tokio::io::copy(&mut file, &mut send).await?;
            send.finish()?;
            links.answer(recv).await
        };
        match delivered.await {
            Ok(LinkReply::Moved { thread_id }) => Sent::Moved(thread_id),
            Ok(LinkReply::Error { message }) => Sent::Refused(anyhow::anyhow!(message)),
            Ok(other) => Sent::Refused(anyhow::anyhow!("The other server answered {other:?}.")),
            Err(error) => Sent::Lost(error),
        }
    }

    /// The thread to move, and its work in a tar in a scratch folder of its own.
    async fn pack_thread(
        &self,
        thread: &Thread,
        by: Actor,
        transfer_id: Option<String>,
    ) -> anyhow::Result<(MovedThread, Scratch, PathBuf)> {
        let projects = self.projects_of(&self.projects.lock().await);
        let project = projects.into_iter().find(|project| project.id == thread.project_id);
        let project = project.context("The thread's project is no longer on this server.")?;
        let scratch = Scratch::new()?;
        let work = scratch.0.join("work");
        std::fs::create_dir_all(&work)?;
        let in_repository = !project.no_project && git::in_repository(&thread.cwd);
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
        let moved = MovedThread {
            thread: thread.clone(),
            items: self.store.items_since(&thread.id, 0)?,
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
            transfer_id,
        };
        Ok((moved, scratch, tar))
    }

    /// Takes in a thread `from` moves here: finds its project, makes it a worktree on its branch with
    /// its work, and starts it going on from its conversation. Refused, nothing here changes.
    pub(super) async fn receive_move(
        self: &Arc<Self>,
        from: &str,
        moved: MovedThread,
        recv: &mut RecvStream,
    ) -> anyhow::Result<String> {
        let _moving = crate::cutover::work_now("a thread moving here");
        let scratch = Scratch::new()?;
        let tar = scratch.0.join(WORK);
        let mut file = tokio::fs::File::create(&tar).await?;
        let copied = tokio::io::copy(&mut (&mut *recv).take(moved.work_bytes), &mut file).await?;
        if copied != moved.work_bytes {
            bail!("The thread's work didn't arrive whole.");
        }
        let once = moved.transfer_id.clone().map(|id| (format!("move:{from}"), id));
        if let Some((sender, id)) = &once {
            match self.take_once(sender, id, MOVE_RUNS_WITHIN).await {
                Ok(Some(thread_id)) => return Ok(thread_id),
                Ok(None) => {}
                // How the move with this id ended isn't known: the thread it made here says.
                Err(error) => return self.moved_here(from, &moved.thread.id).await.ok_or(error),
            }
        }
        let taken = self.take_in(from, moved, &scratch, once.as_ref()).await;
        if taken.is_err()
            && let Some((sender, id)) = &once
        {
            self.let_go_once(sender, id);
        }
        taken
    }

    /// The thread a move of `thread_id` from `from` made here, which a thread moves once.
    async fn moved_here(&self, from: &str, thread_id: &str) -> Option<String> {
        let made = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                let moved = thread.moved_from.as_ref()?;
                (moved.server == from && moved.thread_id == thread_id).then(|| thread.id.clone())
            })
            .await;
        made.into_iter().next()
    }

    /// Makes the moved thread here with its work, and starts it going on. Once the thread is here,
    /// its move is kept by its id, and a failure after that is only logged: the thread is here.
    async fn take_in(
        self: &Arc<Self>,
        from: &str,
        moved: MovedThread,
        scratch: &Scratch,
        once: Option<&(String, String)>,
    ) -> anyhow::Result<String> {
        let tar = scratch.0.join(WORK);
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
        };
        let mut stored = self.new_thread(new_thread, &source.title, &[], Some(folder)).await?;
        stored.thread.title = source.title.clone();
        stored.title_source = TitleSource::Generated;
        stored.thread.moved_from = Some(ThreadAt { server: from.to_string(), thread_id: source.id.clone() });
        let base = project.branch.clone().unwrap_or_default();
        stored.worktree = branch.map(|branch| StoredWorktree { branch, base, setup_due: false });
        self.store.save_thread(&stored)?;
        let thread_id = stored.thread.id.clone();
        if let Some((thread_id, worktree)) = thread_worktree(&stored) {
            self.lock_worktrees().insert(thread_id, worktree);
        }
        let mut live = Live::new(stored, self.media.clone());
        live.take_history(&self.store, moved.items)?;
        self.announce(&live.stored.thread);
        self.add_thread(live);
        if let Some((sender, id)) = once {
            self.keep_once(sender, id, &thread_id);
        }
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
            let by = Actor::Server { reason: ServerReason::Unknown };
            if let Err(error) = self.send(Some(thread_id.clone()), None, NewMessage::text(text, by)).await {
                tracing::error!(thread_id, "couldn't have a moved thread go on: {error:#}");
            }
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
            Some(repo) => self.clone_repo(repo).await?,
            None if origin.starts_with('/') => {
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

/// Whether the thread's agent has nothing left to do or ask.
fn idle(live: &Live) -> bool {
    let thread = &live.stored.thread;
    !live.busy() && !thread.running && !thread.monitoring && live.activity.approvals.is_empty()
}

/// Puts the work in a tar, and answers with its size.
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
