//! Threads, their transcripts and the projects, in SQLite.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use motile_protocol::link::LinkRequest;
use motile_protocol::voice::VoiceWord;
use motile_protocol::wire::{
    Access, Agent, Highlight, Item, ItemKind, Media, PLAN_TOOL, Queued, QueuedUpdate, SEND_TO_USER_TOOL, Thread,
    ThreadAt, ThreadParent, Tokens, UsageBucket,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::agents::ModelUsage;
use crate::ask::index::{self, Source};
use crate::forks::{self, SessionFork};

pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_project_icons.sql"),
    include_str!("../migrations/0003_media.sql"),
    include_str!("../migrations/0004_settings.sql"),
    include_str!("../migrations/0005_worktrees.sql"),
    include_str!("../migrations/0006_attachments.sql"),
    include_str!("../migrations/0007_thread_pull_requests.sql"),
    include_str!("../migrations/0008_queued.sql"),
    include_str!("../migrations/0009_watching.sql"),
    include_str!("../migrations/0010_usage.sql"),
    include_str!("../migrations/0011_usage_purpose.sql"),
    include_str!("../migrations/0012_interruptions.sql"),
    include_str!("../migrations/0013_agent_accounts.sql"),
    include_str!("../migrations/0014_thread_positions.sql"),
    include_str!("../migrations/0015_thread_sessions.sql"),
    include_str!("../migrations/0016_session_accounts.sql"),
    include_str!("../migrations/0017_drop_plan.sql"),
    include_str!("../migrations/0018_sync.sql"),
    include_str!("../migrations/0019_thread_parents.sql"),
    include_str!("../migrations/0020_ui_photos.sql"),
    include_str!("../migrations/0021_gateway.sql"),
    include_str!("../migrations/0022_message_search.sql"),
    include_str!("../migrations/0023_snooze.sql"),
    include_str!("../migrations/0024_thread_started_by.sql"),
    include_str!("../migrations/0025_project_origins.sql"),
    include_str!("../migrations/0026_activity.sql"),
    include_str!("../migrations/0027_ui_photos_named.sql"),
    include_str!("../migrations/0028_engaged.sql"),
    include_str!("../migrations/0029_turns_updated.sql"),
    include_str!("../migrations/0030_usage_by_thread.sql"),
    include_str!("../migrations/0031_working_positions.sql"),
    include_str!("../migrations/0032_side_chats.sql"),
    include_str!("../migrations/0033_worktree_setup_due.sql"),
    include_str!("../migrations/0034_links.sql"),
    include_str!("../migrations/0035_queued_updates.sql"),
    include_str!("../migrations/0036_usage_per_process.sql"),
    include_str!("../migrations/0037_voice_words.sql"),
    include_str!("../migrations/0038_copy_deletions.sql"),
    // Its tables went with updating in place; kept so that the servers that made them count the same.
    include_str!("../migrations/0039_requests_and_runs.sql"),
    include_str!("../migrations/0040_agent_calls.sql"),
    include_str!("../migrations/0041_remote_agents_root.sql"),
    include_str!("../migrations/0042_bots.sql"),
    include_str!("../migrations/0043_routines.sql"),
    include_str!("../migrations/0044_pages.sql"),
    include_str!("../migrations/0045_groups.sql"),
    include_str!("../migrations/0046_items_showing_media.sql"),
    include_str!("../migrations/0047_worktree_last_branch.sql"),
    include_str!("../migrations/0048_bot_memory.sql"),
    include_str!("../migrations/0049_user_messages.sql"),
    include_str!("../migrations/0050_routine_checked.sql"),
    include_str!("../migrations/0051_sync_bots.sql"),
    include_str!("../migrations/0052_thread_server_group.sql"),
    include_str!("../migrations/0053_thread_last_run.sql"),
    include_str!("../migrations/0054_session_uses_screen.sql"),
    include_str!("../migrations/0055_items_sent_media.sql"),
    include_str!("../migrations/0056_moved_media.sql"),
    include_str!("../migrations/0057_item_media.sql"),
    include_str!("../migrations/0058_forks.sql"),
    include_str!("../migrations/0059_highlights.sql"),
    include_str!("../migrations/0060_goals.sql"),
    include_str!("../migrations/0061_ask.sql"),
];

/// Enough that opening threads, paging through them and the agents reading them don't wait on
/// one another.
const READERS: usize = 4;

/// How long the keys of the notices heard from other servers are kept, in seconds: far longer than
/// a notice is sent again for.
const HEARD_KEPT: f64 = 30.0 * 24.0 * 60.0 * 60.0;

/// How long the files of a moved thread are waited for, and kept for the server it moved to, in seconds.
const MOVED_MEDIA_KEPT: f64 = 30.0 * 24.0 * 60.0 * 60.0;
/// A file over this many bytes comes after the smaller ones of every moved thread.
const LARGE_MEDIA: u64 = 5_000_000;

/// The messages with attached files. Those of a thread are found as `items_user_messages` is written.
/// Only a bot's chat has others: what the user sends while the bot saves its memory hangs under that.
const MESSAGES_WITH_ATTACHED: &str = "
    SELECT rowid, thread_id, payload FROM items
    WHERE json_extract(payload, '$.type') = 'user' AND json_extract(payload, '$.parent') IS NULL
        AND json_array_length(json_extract(payload, '$.attachments')) > 0
    UNION ALL
    SELECT rowid, thread_id, payload FROM items
    WHERE thread_id IN (SELECT id FROM threads WHERE bot_id IS NOT NULL)
        AND json_extract(payload, '$.type') = 'user' AND json_extract(payload, '$.parent') IS NOT NULL
        AND json_array_length(json_extract(payload, '$.attachments')) > 0";

pub struct Store {
    connection: Mutex<Connection>,
    /// Reads beside the writes, so that reading a transcript or searching waits for none of them
    /// and holds none up.
    readers: Vec<Mutex<Connection>>,
    next_reader: std::sync::atomic::AtomicUsize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleSource {
    /// Cut from the first message until a better one is generated.
    Placeholder,
    Generated,
    User,
}

impl TitleSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Placeholder => "placeholder",
            Self::Generated => "generated",
            Self::User => "user",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "generated" => Self::Generated,
            "user" => Self::User,
            _ => Self::Placeholder,
        }
    }
}

/// What tokens were spent on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    Turn,
    Title,
    Branch,
    Commit,
    PullRequest,
    /// Cleaning up what was dictated.
    Dictation,
    /// Reading what the user asks in the command panel.
    Ask,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Turn => "turn",
            Self::Title => "title",
            Self::Branch => "branch",
            Self::Commit => "commit",
            Self::PullRequest => "pull_request",
            Self::Dictation => "dictation",
            Self::Ask => "ask",
        }
    }
}

/// A thread with what only the server needs to know about it.
#[derive(Clone, Debug)]
pub struct StoredThread {
    pub thread: Thread,
    /// The session of the thread's continuation to resume, known once its first turn starts.
    pub session_id: Option<String>,
    pub title_source: TitleSource,
    pub next_seq: u64,
    /// Set when the thread works in a worktree of its own, which is its `cwd`.
    pub worktree: Option<StoredWorktree>,
    /// The agent that started the thread is told when the turn it gave the thread ends.
    pub reports: bool,
    /// The thread whose agent started this one, with start_agent or create_thread, which never
    /// changes. The user's threads have none, wherever they sit.
    pub started_by: Option<String>,
    /// The server that thread is on, by key, when it is another one, linked to this one.
    pub started_on: Option<String>,
    /// The bot whose chat this is, which is never listed as a thread.
    pub bot_id: Option<String>,
    /// The group chat whose chat this is, which is never listed as a thread either.
    pub group_id: Option<String>,
}

impl StoredThread {
    /// The chat of a bot or of a group chat, which is never listed or used as a thread.
    pub fn is_chat(&self) -> bool {
        self.bot_id.is_some() || self.group_id.is_some()
    }
}

/// An agent and the folder it keeps its sessions in, of a member: the bot whose session it is,
/// empty for a thread's. Accounts that share a folder take over each other's sessions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Continuation {
    pub agent: Agent,
    pub folder: String,
    pub member: String,
}

/// What the server knows of a thread's native session in one continuation.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Session {
    pub session_id: Option<String>,
    /// The model it last ran.
    pub model: Option<String>,
    /// The position of the last item it has seen.
    pub seen_through: u64,
    /// Set while it was given what it missed up to this position and hasn't taken it yet.
    pub pending_through: Option<u64>,
    pub context_used: Option<u64>,
    pub context_window: Option<u64>,
    /// When it last took a turn.
    pub last_turn_at: Option<f64>,
    /// The id of the account it last took a turn with.
    pub account: Option<String>,
    /// The latest version of its bot's memory it was told of, or read as it began.
    pub memory_seen: Option<i64>,
    /// It asked for the computer use driver's tools, which OpenCode's sessions start without.
    pub uses_screen: bool,
    /// The session of the thread this one was forked from that it goes on from, until a turn of its
    /// own was taken.
    pub fork: Option<SessionFork>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredWorktree {
    /// The branch made for the thread, which the worktree is made again with when it has gone.
    pub branch: String,
    /// The branch that one started from.
    pub base: String,
    /// Its build files were cleared, so the setup script runs again before its next turn.
    pub setup_due: bool,
    /// The branch it was last seen on, which its agent may have renamed or switched to, kept while
    /// it is on a detached HEAD. `None` until it is seen on another than `branch`.
    pub last_branch: Option<String>,
}

impl StoredWorktree {
    pub fn new(branch: String, base: String) -> Self {
        StoredWorktree { branch, base, setup_due: false, last_branch: None }
    }

    /// The branch it was last seen on.
    pub fn last_branch(&self) -> &str {
        self.last_branch.as_deref().unwrap_or(&self.branch)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredProject {
    pub id: String,
    pub path: String,
    pub created_at: f64,
    /// The image the project is shown with, a file on this machine.
    pub icon: Option<String>,
    /// The user picked the icon; it isn't looked for in the project's folder again.
    pub icon_chosen: bool,
    /// The shell script that runs in every new worktree.
    pub setup: Option<String>,
    /// Its dictionary for dictation.
    pub voice_words: Vec<VoiceWord>,
}

/// A file of a thread that moved here, which `server` still has to send.
#[derive(Clone, Debug, PartialEq)]
pub struct DueMedia {
    pub id: String,
    pub server: String,
    pub large: bool,
}

pub struct ThreadSummary {
    pub title: String,
    pub project: String,
    pub agent: Agent,
    pub model: Option<String>,
}

pub(crate) fn as_text<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|value| value.as_str().map(String::from)).unwrap_or_default()
}

pub(crate) fn from_text<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.to_string())).ok()
}

/// How many images and videos the item shows and how many of those are videos.
fn media_counts(item: &Item) -> (u32, u32) {
    item.shown_media().fold((0, 0), |(count, videos), media| (count + 1, videos + u32::from(media.video)))
}

fn due_media(row: &rusqlite::Row) -> rusqlite::Result<DueMedia> {
    Ok(DueMedia { id: row.get(0)?, server: row.get(1)?, large: row.get(2)? })
}

/// Read from `items_highlighted` alone, however many items there are.
const HIGHLIGHTED_THREADS: &str = "SELECT DISTINCT thread_id FROM items WHERE highlighted";

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        migrate(&connection)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let readers = (0..READERS)
            .map(|_| {
                let reader = Connection::open_with_flags(path, flags)?;
                reader.busy_timeout(std::time::Duration::from_secs(5))?;
                Ok(Mutex::new(reader))
            })
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self { connection: Mutex::new(connection), readers, next_reader: Default::default() })
    }

    pub(crate) fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A reader no one uses, or else the next one in turn.
    pub(crate) fn reader(&self) -> std::sync::MutexGuard<'_, Connection> {
        for reader in &self.readers {
            match reader.try_lock() {
                Ok(free) => return free,
                Err(std::sync::TryLockError::Poisoned(poisoned)) => return poisoned.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {}
            }
        }
        let next = self.next_reader.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % self.readers.len();
        self.readers[next].lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn load_threads(&self) -> rusqlite::Result<Vec<StoredThread>> {
        let threads = threads_where(&self.connection(), "", "", [])?;
        Ok(threads.into_iter().map(|(thread, _)| thread).collect())
    }

    pub fn save_thread(&self, stored: &StoredThread) -> rusqlite::Result<()> {
        Self::write_thread(&self.connection(), stored)
    }

    pub(crate) fn write_thread(connection: &Connection, stored: &StoredThread) -> rusqlite::Result<()> {
        let thread = &stored.thread;
        connection.execute(
            "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, model, effort, access,
                                  created_at, updated_at, done_at, needs_approval, turn_ended_at, position,
                                  worktree_branch, worktree_base, pull_request, watching, running, monitoring,
                                  interruption, agent_account, parent_thread, parent_tool, reports, snoozed_until,
                                  woke_at, started_by, working_position, parent_side, worktree_setup_due, parent_server,
                                  started_on, moved_to, moved_from, bot_id, group_id, worktree_last_branch, server_group,
                                  last_run, forked_from, merging, goal)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22,
                     ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 title_source = excluded.title_source,
                 agent = excluded.agent,
                 agent_account = excluded.agent_account,
                 model = excluded.model,
                 effort = excluded.effort,
                 access = excluded.access,
                 updated_at = excluded.updated_at,
                 done_at = excluded.done_at,
                 needs_approval = excluded.needs_approval,
                 turn_ended_at = excluded.turn_ended_at,
                 last_run = excluded.last_run,
                 position = excluded.position,
                 working_position = excluded.working_position,
                 worktree_branch = excluded.worktree_branch,
                 worktree_setup_due = excluded.worktree_setup_due,
                 worktree_last_branch = excluded.worktree_last_branch,
                 server_group = excluded.server_group,
                 pull_request = excluded.pull_request,
                 watching = excluded.watching,
                 running = excluded.running,
                 monitoring = excluded.monitoring,
                 interruption = excluded.interruption,
                 parent_tool = excluded.parent_tool,
                 reports = excluded.reports,
                 snoozed_until = excluded.snoozed_until,
                 woke_at = excluded.woke_at,
                 moved_to = excluded.moved_to,
                 merging = excluded.merging,
                 goal = excluded.goal",
            params![
                thread.id,
                thread.title,
                stored.title_source.as_str(),
                thread.project_id,
                thread.cwd,
                as_text(&thread.agent),
                thread.model,
                thread.effort,
                as_text(&thread.access),
                thread.created_at,
                thread.updated_at,
                thread.archived_at,
                thread.needs_approval,
                thread.turn_ended_at,
                thread.position,
                stored.worktree.as_ref().map(|worktree| &worktree.branch),
                stored.worktree.as_ref().map(|worktree| &worktree.base),
                thread.pull_request.as_ref().and_then(|found| serde_json::to_string(found).ok()),
                thread.watching,
                thread.running,
                thread.monitoring,
                thread.interruption.as_ref().and_then(|interruption| serde_json::to_string(interruption).ok()),
                thread.agent_account,
                thread.parent.as_ref().map(|parent| &parent.thread_id),
                thread.parent.as_ref().and_then(|parent| parent.tool_id.as_ref()),
                stored.reports,
                thread.snoozed_until,
                thread.woke_at,
                stored.started_by,
                thread.working_position,
                thread.parent.as_ref().is_some_and(|parent| parent.side),
                stored.worktree.as_ref().is_some_and(|worktree| worktree.setup_due),
                thread.parent.as_ref().and_then(|parent| parent.server.as_ref()),
                stored.started_on,
                thread.moved_to.as_ref().and_then(|at| serde_json::to_string(at).ok()),
                thread.moved_from.as_ref().and_then(|at| serde_json::to_string(at).ok()),
                stored.bot_id,
                stored.group_id,
                stored.worktree.as_ref().and_then(|worktree| worktree.last_branch.as_ref()),
                thread.server_group,
                thread.last_run.as_ref().and_then(|run| serde_json::to_string(run).ok()),
                thread.forked_from.as_ref().and_then(|forked| serde_json::to_string(forked).ok()),
                thread.merging.as_ref().and_then(|merging| serde_json::to_string(merging).ok()),
                thread.goal.as_ref().and_then(|goal| serde_json::to_string(goal).ok()),
            ],
        )?;
        Ok(())
    }

    /// The thread's sessions, in each continuation it has run in.
    pub fn sessions(&self, thread_id: &str) -> rusqlite::Result<Vec<(Continuation, Session)>> {
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT agent, sessions_folder, session_id, model, seen_through_seq, pending_through_seq, context_used,
                    context_window, last_turn_at, account, member, memory_seen, uses_screen, fork
             FROM thread_sessions WHERE thread_id = ?1",
        )?;
        let count = |row: &rusqlite::Row, index| row.get::<_, Option<i64>>(index).map(|count| count.map(|n| n as u64));
        let sessions = statement.query_map([thread_id], |row| {
            let continuation = Continuation {
                agent: from_text(&row.get::<_, String>(0)?).unwrap_or(Agent::Claude),
                folder: row.get(1)?,
                member: row.get(10)?,
            };
            let session = Session {
                session_id: row.get(2)?,
                model: row.get(3)?,
                seen_through: row.get::<_, i64>(4)? as u64,
                pending_through: count(row, 5)?,
                context_used: count(row, 6)?,
                context_window: count(row, 7)?,
                last_turn_at: row.get(8)?,
                account: row.get(9)?,
                memory_seen: row.get(11)?,
                uses_screen: row.get(12)?,
                fork: row.get::<_, Option<String>>(13)?.and_then(|json| serde_json::from_str(&json).ok()),
            };
            Ok((continuation, session))
        })?;
        sessions.collect()
    }

    pub fn session(&self, thread_id: &str, continuation: &Continuation) -> rusqlite::Result<Option<Session>> {
        let sessions = self.sessions(thread_id)?;
        Ok(sessions.into_iter().find(|(kept, _)| kept == continuation).map(|(_, session)| session))
    }

    pub fn save_session(
        &self,
        thread_id: &str,
        continuation: &Continuation,
        session: &Session,
    ) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT OR REPLACE INTO thread_sessions (thread_id, agent, sessions_folder, session_id, model,
                 seen_through_seq, pending_through_seq, context_used, context_window, last_turn_at, account, member,
                 memory_seen, uses_screen, fork)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                thread_id,
                as_text(&continuation.agent),
                continuation.folder,
                session.session_id,
                session.model,
                session.seen_through as i64,
                session.pending_through.map(|seq| seq as i64),
                session.context_used.map(|count| count as i64),
                session.context_window.map(|count| count as i64),
                session.last_turn_at,
                session.account,
                continuation.member,
                session.memory_seen,
                session.uses_screen,
                session.fork.as_ref().and_then(|fork| serde_json::to_string(fork).ok()),
            ],
        )?;
        Ok(())
    }

    /// Forgets the thread's sessions, so that its next turn starts a new one, told everything.
    pub fn forget_sessions(&self, thread_id: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE thread_sessions SET session_id = NULL, pending_through_seq = NULL, context_used = NULL, fork = NULL
             WHERE thread_id = ?1",
            [thread_id],
        )?;
        Ok(())
    }

    /// Moves the session a thread kept from before continuations into the one it works in, as
    /// having seen everything up to `seen_through`.
    pub fn adopt_session(
        &self,
        thread_id: &str,
        continuation: &Continuation,
        session_id: &str,
        seen_through: u64,
    ) -> rusqlite::Result<()> {
        if self.session(thread_id, continuation)?.is_none() {
            let session = Session {
                session_id: Some(session_id.to_string()),
                seen_through,
                last_turn_at: Some(motile_protocol::now()),
                ..Session::default()
            };
            self.save_session(thread_id, continuation, &session)?;
        }
        self.connection().execute("UPDATE threads SET session_id = NULL WHERE id = ?1", [thread_id])?;
        Ok(())
    }

    /// The thread's title, its project's folder, its agent and its model, for an agent that reads it.
    pub fn thread_summary(&self, thread_id: &str) -> rusqlite::Result<Option<ThreadSummary>> {
        let connection = self.connection();
        let summary = connection.query_row(
            "SELECT t.title, COALESCE(p.path, ''), t.agent, t.model
             FROM threads t LEFT JOIN projects p ON p.id = t.project_id WHERE t.id = ?1",
            [thread_id],
            |row| {
                Ok(ThreadSummary {
                    title: row.get(0)?,
                    project: row.get(1)?,
                    agent: from_text(&row.get::<_, String>(2)?).unwrap_or(Agent::Claude),
                    model: row.get(3)?,
                })
            },
        );
        summary.optional()
    }

    pub fn delete_thread(&self, thread_id: &str) -> rusqlite::Result<()> {
        let connection = self.connection();
        connection.execute("DELETE FROM threads WHERE id = ?1", [thread_id])?;
        connection.execute("DELETE FROM turn_marks WHERE thread_id = ?1", [thread_id])?;
        connection.execute("DELETE FROM journaled_turns WHERE thread_id = ?1", [thread_id])?;
        connection.execute("DELETE FROM journal_outbox WHERE thread_id = ?1", [thread_id])?;
        Ok(())
    }

    /// The id of the thread's latest turn and when it ended, as it was kept then.
    pub fn last_turn_end(&self, thread_id: &str) -> rusqlite::Result<Option<(String, f64)>> {
        self.reader()
            .query_row(
                "SELECT id, ended_at FROM turns WHERE thread_id = ?1 ORDER BY ended_at DESC, rowid DESC LIMIT 1",
                [thread_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
    }

    pub fn save_media(&self, thread_id: &str, media_id: &str) -> rusqlite::Result<()> {
        self.connection()
            .execute("INSERT OR IGNORE INTO media (thread_id, id) VALUES (?1, ?2)", [thread_id, media_id])?;
        Ok(())
    }

    pub fn media_of(&self, thread_id: &str) -> rusqlite::Result<Vec<String>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT id FROM media WHERE thread_id = ?1")?;
        let ids = statement.query_map([thread_id], |row| row.get(0))?;
        ids.collect()
    }

    /// Whether a thread of this id was deleted.
    pub fn thread_deleted(&self, thread_id: &str) -> rusqlite::Result<bool> {
        self.connection().query_row(
            "SELECT EXISTS (SELECT 1 FROM tombstones WHERE kind = 'thread' AND id = ?1)",
            [thread_id],
            |row| row.get(0),
        )
    }

    /// Whether any thread still shows the file, or a server one moved to has yet to get it.
    pub fn shows_media(&self, media_id: &str) -> rusqlite::Result<bool> {
        self.connection().query_row(
            "SELECT EXISTS (SELECT 1 FROM media WHERE id = ?1) OR EXISTS (SELECT 1 FROM owed_media WHERE id = ?1)",
            [media_id],
            |row| row.get(0),
        )
    }

    /// Keeps the files `items` show, latest first, as still to come from `server`, where their thread was.
    pub fn await_media(&self, thread_id: &str, server: &str, items: &[Item]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT OR IGNORE INTO due_media (thread_id, id, server, large, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for media in items.iter().rev().flat_map(|item| &item.media) {
                let files = media.poster.iter().map(|poster| (poster, false));
                for (id, large) in files.chain([(&media.id, media.size > LARGE_MEDIA)]) {
                    insert.execute(params![thread_id, id, server, large, motile_protocol::now()])?;
                }
            }
        }
        transaction.commit()
    }

    /// The first file still to come that `wanted` takes: the small ones first, then as they were kept.
    pub fn next_due_media(&self, wanted: impl Fn(&DueMedia) -> bool) -> rusqlite::Result<Option<DueMedia>> {
        let connection = self.reader();
        let mut statement = connection.prepare("SELECT id, server, large FROM due_media ORDER BY large, rowid")?;
        let mut due = statement.query_map([], due_media)?;
        due.find(|due| !matches!(due, Ok(due) if !wanted(due))).transpose()
    }

    /// The file, if it is still to come.
    pub fn media_due(&self, media_id: &str) -> rusqlite::Result<Option<DueMedia>> {
        self.connection()
            .query_row(
                "SELECT id, server, large FROM due_media WHERE id = ?1 ORDER BY at DESC LIMIT 1",
                [media_id],
                due_media,
            )
            .optional()
    }

    /// The file is here, or with `server`, won't come from it.
    pub fn forget_due_media(&self, media_id: &str, server: Option<&str>) -> rusqlite::Result<()> {
        self.connection().execute(
            "DELETE FROM due_media WHERE id = ?1 AND server = COALESCE(?2, server)",
            params![media_id, server],
        )?;
        Ok(())
    }

    /// Keeps the files `items` show for `server`, where their thread moves, until it has them.
    pub fn owe_media(&self, server: &str, items: &[Item]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        for id in items.iter().flat_map(Item::media_ids) {
            transaction.execute(
                "INSERT INTO owed_media (server, id, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(server, id) DO UPDATE SET at = excluded.at",
                params![server, id, motile_protocol::now()],
            )?;
        }
        transaction.commit()
    }

    /// Whether `server` may have the file: a thread that shows it moved there.
    pub fn owes_media(&self, server: &str, media_id: &str) -> rusqlite::Result<bool> {
        self.connection().query_row(
            "SELECT EXISTS (SELECT 1 FROM owed_media WHERE server = ?1 AND id = ?2)
                 OR EXISTS (SELECT 1 FROM media m JOIN threads t ON t.id = m.thread_id
                            WHERE m.id = ?2 AND json_extract(t.moved_to, '$.server') = ?1)",
            [server, media_id],
            |row| row.get(0),
        )
    }

    pub fn forget_owed_media(&self, server: &str, media_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM owed_media WHERE server = ?1 AND id = ?2", [server, media_id])?;
        Ok(())
    }

    /// Stops waiting for the files of moved threads that never came, and keeping those never asked for.
    pub fn forget_old_moved_media(&self) -> rusqlite::Result<()> {
        let before = motile_protocol::now() - MOVED_MEDIA_KEPT;
        let connection = self.connection();
        connection.execute("DELETE FROM due_media WHERE at < ?1", [before])?;
        connection.execute("DELETE FROM owed_media WHERE at < ?1", [before])?;
        Ok(())
    }

    /// The photos kept for a query. One that found none is asked again after a day.
    pub fn ui_photos(&self, query: &str) -> rusqlite::Result<Option<Vec<Media>>> {
        let kept: Option<String> = self
            .connection()
            .query_row(
                "SELECT media FROM ui_photos WHERE query = ?1 AND (media != '[]' OR kept_at > unixepoch() - 86400)",
                [query],
                |row| row.get(0),
            )
            .optional()?;
        Ok(kept.and_then(|media| serde_json::from_str(&media).ok()))
    }

    pub fn keep_ui_photos(&self, query: &str, media: &[Media]) -> rusqlite::Result<()> {
        let media = serde_json::to_string(media).unwrap_or_else(|_| "[]".to_string());
        self.connection().execute(
            "INSERT INTO ui_photos (query, media) VALUES (?1, ?2)
             ON CONFLICT(query) DO UPDATE SET media = excluded.media, kept_at = unixepoch()",
            [query, &media],
        )?;
        Ok(())
    }

    pub fn save_attachment(&self, thread_id: &str, path: &str) -> rusqlite::Result<()> {
        self.connection()
            .execute("INSERT OR IGNORE INTO attachments (thread_id, path) VALUES (?1, ?2)", [thread_id, path])?;
        Ok(())
    }

    /// The files attached to the thread's messages, or to those of every thread.
    pub fn attachments(&self, thread_id: Option<&str>) -> rusqlite::Result<Vec<String>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT path FROM attachments WHERE ?1 IS NULL OR thread_id = ?1")?;
        let paths = statement.query_map([thread_id], |row| row.get(0))?;
        paths.collect()
    }

    pub fn load_projects(&self) -> rusqlite::Result<Vec<StoredProject>> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT id, path, created_at, icon, icon_chosen, setup, voice_words FROM projects ORDER BY created_at",
        )?;
        let projects = statement.query_map([], |row| {
            Ok(StoredProject {
                id: row.get(0)?,
                path: row.get(1)?,
                created_at: row.get(2)?,
                icon: row.get(3)?,
                icon_chosen: row.get(4)?,
                setup: row.get(5)?,
                voice_words: row
                    .get::<_, Option<String>>(6)?
                    .and_then(|words| serde_json::from_str(&words).ok())
                    .unwrap_or_default(),
            })
        })?;
        projects.collect()
    }

    pub fn add_project(&self, project: &StoredProject) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO projects (id, path, created_at, icon, icon_chosen) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project.id, project.path, project.created_at, project.icon, project.icon_chosen],
        )?;
        Ok(())
    }

    pub fn save_project_icon(&self, project: &StoredProject) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE projects SET icon = ?2, icon_chosen = ?3 WHERE id = ?1",
            params![project.id, project.icon, project.icon_chosen],
        )?;
        Ok(())
    }

    pub fn save_project_setup(&self, project: &StoredProject) -> rusqlite::Result<()> {
        self.connection()
            .execute("UPDATE projects SET setup = ?2 WHERE id = ?1", params![project.id, project.setup])?;
        Ok(())
    }

    pub fn save_voice_words(&self, project: &StoredProject) -> rusqlite::Result<()> {
        let words = serde_json::to_string(&project.voice_words).unwrap_or_default();
        self.connection().execute("UPDATE projects SET voice_words = ?2 WHERE id = ?1", params![project.id, words])?;
        Ok(())
    }

    pub fn remove_project(&self, project_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM projects WHERE id = ?1", [project_id])?;
        Ok(())
    }

    pub fn setting(&self, name: &str) -> Option<String> {
        let connection = self.connection();
        connection.query_row("SELECT value FROM settings WHERE name = ?1", [name], |row| row.get(0)).ok()
    }

    /// Keeps the value, or forgets the setting when there is none.
    pub fn set_setting(&self, name: &str, value: Option<&str>) -> rusqlite::Result<()> {
        let connection = self.connection();
        match value {
            Some(value) => connection.execute(
                "INSERT INTO settings (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = ?2",
                params![name, value],
            )?,
            None => connection.execute("DELETE FROM settings WHERE name = ?1", [name])?,
        };
        Ok(())
    }

    /// Keeps what the thread's agent spent and returns what it says that cost, and the output tokens
    /// it added.
    pub fn save_usage(&self, at: f64, thread: &Thread, spent: &[ModelUsage]) -> rusqlite::Result<(Option<f64>, u64)> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        let (mut cost, mut output) = (None, 0);
        for usage in spent.iter().filter(|usage| usage.tokens != Tokens::default()) {
            output += usage.tokens.output;
            let spender = (thread.agent, thread.agent_account.as_str());
            insert_usage(&transaction, at, &thread.id, &thread.project_id, spender, Purpose::Turn, usage)?;
            if let Some(cost_usd) = usage.cost_usd {
                cost = Some(cost.unwrap_or(0.0) + cost_usd);
            }
        }
        transaction.commit()?;
        Ok((cost, output))
    }

    /// Keeps what writing something took. `thread_id` is missing for what was written outside
    /// a thread.
    pub fn save_written(
        &self,
        at: f64,
        project_id: &str,
        thread_id: Option<&str>,
        spender: (Agent, &str),
        purpose: Purpose,
        spent: &[ModelUsage],
    ) -> rusqlite::Result<()> {
        let connection = self.connection();
        for usage in spent.iter().filter(|usage| usage.tokens != Tokens::default()) {
            insert_usage(&connection, at, thread_id.unwrap_or_default(), project_id, spender, purpose, usage)?;
        }
        Ok(())
    }

    /// What the thread's agents spent on each model, with what they said it cost.
    pub fn thread_usage(&self, thread_id: &str) -> rusqlite::Result<Vec<ModelUsage>> {
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT model, SUM(input), SUM(cache_read), SUM(cache_write), SUM(output), SUM(cost_usd)
             FROM usage WHERE thread_id = ?1 GROUP BY model",
        )?;
        let usage = statement.query_map([thread_id], |row| {
            Ok(ModelUsage { model: row.get(0)?, tokens: tokens_at(row, 1)?, cost_usd: row.get(5)? })
        })?;
        usage.collect()
    }

    /// What was spent from `since` until `until`, by account, model and project, in buckets of
    /// `bucket_secs` that start where a clock `utc_offset_secs` ahead of UTC starts them. Each
    /// bucket's `account_name` is the account's id.
    pub fn usage(
        &self,
        since: f64,
        until: f64,
        bucket_secs: u32,
        utc_offset_secs: i32,
    ) -> rusqlite::Result<Vec<UsageBucket>> {
        self.usage_of(None, since, until, bucket_secs, utc_offset_secs)
    }

    /// `usage`, from the copy of `origin`'s usage when there is one.
    pub fn usage_of(
        &self,
        origin: Option<&str>,
        since: f64,
        until: f64,
        bucket_secs: u32,
        utc_offset_secs: i32,
    ) -> rusqlite::Result<Vec<UsageBucket>> {
        let source = match origin {
            Some(_) => "copied_usage",
            None => "(SELECT *, '' AS origin FROM usage)",
        };
        let connection = self.reader();
        let mut statement = connection.prepare(&format!(
            "SELECT CAST((at + ?3) / ?4 AS INTEGER) AS bucket, agent, model, project_id,
                    SUM(input), SUM(cache_read), SUM(cache_write), SUM(output), SUM(cost_usd),
                    purpose != 'turn' AS writing, agent_account
             FROM {source} WHERE at >= ?1 AND at < ?2 AND origin = ?5
             GROUP BY bucket, agent, agent_account, model, project_id, writing ORDER BY bucket"
        ))?;
        let (size, offset) = (f64::from(bucket_secs.max(60)), f64::from(utc_offset_secs));
        let origin = origin.unwrap_or_default();
        let buckets = statement.query_map(params![since, until, offset, size, origin], |row| {
            Ok(UsageBucket {
                start: row.get::<_, i64>(0)? as f64 * size - offset,
                agent: from_text(&row.get::<_, String>(1)?).unwrap_or(Agent::Claude),
                account_name: row.get(10)?,
                model: row.get(2)?,
                project_id: row.get(3)?,
                tokens: tokens_at(row, 4)?,
                cost_usd: row.get(8)?,
                costs: None,
                cache_savings_usd: 0.0,
                writing: row.get(9)?,
            })
        })?;
        buckets.collect()
    }

    /// The thread's own items that show images or videos, in transcript order: each one's id,
    /// how many it shows and how many of those are videos, plain files not counted.
    pub fn media_counts(&self, thread_id: &str, sent: bool) -> rusqlite::Result<Vec<(String, u32, u32)>> {
        let filter = if sent { "media_count > 0" } else { "media_count > 0 AND NOT media_sent" };
        let mut counts = Vec::new();
        forks::walk(
            &self.reader(),
            thread_id,
            ("id, media_count, video_count", filter),
            (0, u64::MAX),
            false,
            &mut |row, _| {
                counts.push((row.get(0)?, row.get(1)?, row.get(2)?));
                Ok(true)
            },
        )?;
        Ok(counts)
    }

    /// The thread's highlights, each with the id of its item.
    pub fn highlights(&self, thread_id: &str) -> rusqlite::Result<Vec<(String, Highlight)>> {
        let columns = "id, json_extract(payload, '$.highlights')";
        let mut highlights = Vec::new();
        let connection = self.reader();
        forks::walk(&connection, thread_id, (columns, "highlighted"), (0, u64::MAX), false, &mut |row, _| {
            let item: String = row.get(0)?;
            let held: Vec<Highlight> = serde_json::from_str(row.get_ref(1)?.as_str()?).unwrap_or_default();
            highlights.extend(held.into_iter().map(|highlight| (item.clone(), highlight)));
            Ok(true)
        })?;
        Ok(highlights)
    }

    /// The items with highlights of `threads`, each with the id of its thread, a fork's with those before
    /// it was forked.
    pub fn highlighted_items(&self, threads: &[Thread]) -> rusqlite::Result<Vec<(String, Item)>> {
        let holders: HashSet<String> = {
            let connection = self.reader();
            let mut statement = connection.prepare_cached(HIGHLIGHTED_THREADS)?;
            statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let has_some = |thread: &&Thread| {
            let history = thread.forked_from.iter().flat_map(|forked| &forked.history);
            holders.contains(&thread.id) || history.into_iter().any(|part| holders.contains(&part.thread_id))
        };
        let mut items = Vec::new();
        for thread in threads.iter().filter(has_some) {
            let highlighted = self.picked_items(&thread.id, "highlighted", u64::MAX)?;
            items.extend(highlighted.into_iter().map(|item| (thread.id.clone(), item)));
        }
        Ok(items)
    }

    /// Hands `each` what the user and the agent said in the thread, the latest first, until it answers false.
    pub fn walk_messages(&self, thread_id: &str, each: &mut dyn FnMut(Item) -> bool) -> rusqlite::Result<()> {
        // Written as `items_messages` is, so that it reads only those.
        let filter = "json_extract(payload, '$.parent') IS NULL
             AND (json_extract(payload, '$.type') IN ('user', 'assistant')
                  OR json_extract(payload, '$.call.name') IN ('mcp__motile__send_to_user', 'ExitPlanMode'))";
        forks::walk(&self.reader(), thread_id, ("payload", filter), (0, u64::MAX), true, &mut |row, span| {
            Ok(forks::read(row.get_ref(0)?.as_str()?, span).is_none_or(&mut *each))
        })
    }

    /// The items changed after revision `since`, in transcript order.
    pub fn items_since(&self, thread_id: &str, since: u64) -> rusqlite::Result<Vec<Item>> {
        Ok(self.items_since_at_most(thread_id, since, usize::MAX)?.unwrap_or_default())
    }

    /// `items_since`, or `None` when more than `most` items changed.
    pub fn items_since_at_most(&self, thread_id: &str, since: u64, most: usize) -> rusqlite::Result<Option<Vec<Item>>> {
        let connection = self.reader();
        let connection = connection.unchecked_transaction()?;
        let spans = forks::spans(&connection, thread_id)?;
        let mut items: Vec<Item> = Vec::new();
        // Its own first: what a fork changed of an item before them is read in that one's place.
        let mut changed: HashSet<String> = HashSet::new();
        for span in spans.iter().rev() {
            if span.rev.is_some_and(|rev| rev <= since) {
                continue;
            }
            let own = span.rev.is_none();
            let mut statement = connection.prepare(match own {
                true => "SELECT payload FROM items WHERE thread_id = ?1 AND rev > ?2 LIMIT ?3",
                false => {
                    "SELECT payload FROM items WHERE thread_id = ?1 AND rev > ?2 AND +seq BETWEEN ?4 AND ?5 LIMIT ?3"
                }
            })?;
            let limit = i64::try_from(most.saturating_add(1)).unwrap_or(i64::MAX);
            let mut rows = match own {
                true => statement.query(params![thread_id, since as i64, limit])?,
                false => {
                    let (from, through) = span.range();
                    statement.query(params![span.holder, since as i64, limit, from, through])?
                }
            };
            while let Some(row) = rows.next()? {
                let Some(item) = forks::read(row.get_ref(0)?.as_str()?, span) else { continue };
                if own && spans.len() > 1 {
                    changed.insert(item.id.clone());
                } else if changed.contains(&item.id) {
                    continue;
                }
                items.push(item);
                if items.len() > most {
                    return Ok(None);
                }
            }
        }
        items.sort_by_key(|item| item.seq);
        Ok(Some(items))
    }

    /// The thread's items `filter` picks, in transcript order.
    fn picked_items(&self, thread_id: &str, filter: &str, before: u64) -> rusqlite::Result<Vec<Item>> {
        let Some(through) = before.checked_sub(1) else { return Ok(Vec::new()) };
        let mut items = Vec::new();
        forks::walk(&self.reader(), thread_id, ("payload", filter), (0, through), false, &mut |row, span| {
            items.extend(forks::read(row.get_ref(0)?.as_str()?, span));
            Ok(true)
        })?;
        Ok(items)
    }

    /// The tool calls before `seq` that started agents, in transcript order.
    pub fn agent_calls_before(&self, thread_id: &str, seq: u64) -> rusqlite::Result<Vec<Item>> {
        // Written as `items_starting_agents` is, so that it reads only those.
        self.picked_items(thread_id, "json_extract(payload, '$.call.agent') IS NOT NULL", seq)
    }

    /// Hands `each` the thread's items from the one at `seq` on, going back when `back`, until it
    /// answers false.
    pub fn walk_items(
        &self,
        thread_id: &str,
        seq: u64,
        back: bool,
        mut each: impl FnMut(Item) -> bool,
    ) -> rusqlite::Result<()> {
        let range = if back { (0, seq) } else { (seq, u64::MAX) };
        forks::walk(&self.reader(), thread_id, ("payload", "TRUE"), range, back, &mut |row, span| {
            Ok(forks::read(row.get_ref(0)?.as_str()?, span).is_none_or(&mut each))
        })
    }

    /// The thread's items, the newest first, as they are stored.
    pub fn walk_payloads(&self, thread_id: &str, mut each: impl FnMut(&str) -> bool) -> rusqlite::Result<()> {
        forks::walk(&self.reader(), thread_id, ("payload", "TRUE"), (0, u64::MAX), true, &mut |row, _| {
            Ok(each(row.get_ref(0)?.as_str()?))
        })
    }

    /// The thread's own items from its last message on: what its last turn did. The messages
    /// `later` start the turn after it.
    pub fn last_turn(&self, thread_id: &str, later: &[String]) -> rusqlite::Result<Vec<Item>> {
        let mut items: Vec<Item> = Vec::new();
        self.walk_items(thread_id, u64::MAX, true, |item| {
            let starts = matches!(item.kind, ItemKind::User { .. } | ItemKind::Notice { .. });
            if starts && later.contains(&item.id) {
                return true;
            }
            // The turn before ended here, after a message given too late for it.
            let ends = |item: &Item| matches!(item.kind, ItemKind::TurnEnd { .. });
            if ends(&item) && items.iter().any(ends) {
                return false;
            }
            if item.parent.is_none() {
                items.push(item);
            }
            !starts
        })?;
        items.reverse();
        Ok(items)
    }

    /// The thread's own items with programs the user changed, and its messages that told the agent of
    /// some.
    pub fn program_states(&self, thread_id: &str) -> rusqlite::Result<Vec<Item>> {
        let filter = "json_extract(payload, '$.parent') IS NULL
             AND (json_extract(payload, '$.ui') IS NOT NULL OR json_extract(payload, '$.programs') IS NOT NULL)";
        self.picked_items(thread_id, filter, u64::MAX)
    }

    /// The thread's own messages, notices, turn ends, replies with a program in them, plans and
    /// `send_to_user` calls: what its programs and the turns that showed them are read from.
    pub fn program_items(&self, thread_id: &str) -> rusqlite::Result<Vec<Item>> {
        let filter = format!(
            "json_extract(payload, '$.parent') IS NULL
             AND (json_extract(payload, '$.type') IN ('user', 'notice', 'turn_end')
                  OR (json_extract(payload, '$.type') = 'assistant'
                      AND instr(json_extract(payload, '$.text'), 'openui') > 0)
                  OR json_extract(payload, '$.call.name') IN ('{SEND_TO_USER_TOOL}', '{PLAN_TOOL}'))"
        );
        self.picked_items(thread_id, &filter, u64::MAX)
    }

    /// How many tools the thread's own agent called.
    pub fn tool_count(&self, thread_id: &str) -> rusqlite::Result<u64> {
        let filter = "json_extract(payload, '$.type') = 'tool' AND json_extract(payload, '$.parent') IS NULL";
        let mut tools = 0;
        forks::walk(&self.reader(), thread_id, ("1", filter), (0, u64::MAX), false, &mut |_, _| {
            tools += 1;
            Ok(true)
        })?;
        Ok(tools)
    }

    /// The thread and id of each message whose attached files aren't all kept as media.
    pub fn messages_missing_attached(&self) -> rusqlite::Result<Vec<(String, String)>> {
        let connection = self.reader();
        let mut statement = connection.prepare(MESSAGES_WITH_ATTACHED)?;
        let mut rows = statement.query([])?;
        let mut missing = Vec::new();
        while let Some(row) = rows.next()? {
            let Ok(item) = serde_json::from_str::<Item>(row.get_ref(2)?.as_str()?) else { continue };
            let ItemKind::User { attachments, .. } = &item.kind else { continue };
            if attachments.iter().any(|path| !item.media.iter().any(|media| &media.src == path)) {
                missing.push((row.get::<_, i64>(0)?, row.get(1)?, item.id));
            }
        }
        missing.sort_unstable();
        Ok(missing.into_iter().map(|(_, thread_id, id)| (thread_id, id)).collect())
    }

    pub fn item(&self, thread_id: &str, item_id: &str) -> rusqlite::Result<Option<Item>> {
        let connection = self.reader();
        let connection = connection.unchecked_transaction()?;
        for span in forks::spans(&connection, thread_id)?.iter().rev() {
            let payload: Option<String> = connection
                .prepare_cached("SELECT payload FROM items WHERE thread_id = ?1 AND id = ?2")?
                .query_row([&span.holder, item_id], |row| row.get(0))
                .optional()?;
            let item = payload.and_then(|payload| forks::read(&payload, span));
            if let Some(item) = item.filter(|item| span.rev.is_none() || span.holds(item.seq)) {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }

    /// The messages that wait, by thread, in their order.
    pub fn load_queued(&self) -> rusqlite::Result<HashMap<String, Vec<Queued>>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT thread_id, payload FROM queued ORDER BY thread_id, position")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        let mut queued: HashMap<String, Vec<Queued>> = HashMap::new();
        for row in rows {
            let (thread_id, payload) = row?;
            let Ok(message) = serde_json::from_str(&payload) else { continue };
            queued.entry(thread_id).or_default().push(message);
        }
        Ok(queued)
    }

    /// Replaces the messages that wait for the thread's agent with these.
    pub fn save_queued(&self, thread_id: &str, queued: &[Queued]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM queued WHERE thread_id = ?1", [thread_id])?;
        for (position, message) in queued.iter().enumerate() {
            transaction.execute(
                "INSERT INTO queued (thread_id, id, position, payload) VALUES (?1, ?2, ?3, ?4)",
                params![thread_id, message.id, position as i64, serde_json::to_string(message).unwrap_or_default()],
            )?;
        }
        transaction.commit()
    }

    pub fn save_item(&self, thread_id: &str, item: &Item) -> rusqlite::Result<()> {
        Self::write_item(&self.connection(), thread_id, item)
    }

    pub(crate) fn write_item(connection: &Connection, thread_id: &str, item: &Item) -> rusqlite::Result<()> {
        let (media, videos) = media_counts(item);
        // Kept prepared: parsing it with every trigger on the items takes longer than most writes.
        let mut write = connection.prepare_cached(
            "INSERT INTO items (thread_id, id, seq, rev, payload, media_count, video_count, media_sent,
                                highlighted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(thread_id, id) DO UPDATE SET rev = excluded.rev, payload = excluded.payload,
             media_count = excluded.media_count, video_count = excluded.video_count, media_sent = excluded.media_sent,
             highlighted = excluded.highlighted
             RETURNING rowid",
        )?;
        let values = params![
            thread_id,
            item.id,
            item.seq as i64,
            item.rev as i64,
            serde_json::to_string(item).unwrap_or_default(),
            media,
            videos,
            media > 0 && item.is_sent_to_user(),
            !item.highlights.is_empty(),
        ];
        let row = write.query_row(values, |row| row.get(0))?;
        index::keep(connection, Source::Own, row, "", thread_id, item)
    }

    /// Keeps a request for `server` until it reaches it.
    /// Whether the notice `key` from `server` was heard.
    pub fn heard_link_notice(&self, server: &str, key: &str) -> rusqlite::Result<bool> {
        self.connection().query_row(
            "SELECT EXISTS (SELECT 1 FROM heard_link_notices WHERE server = ?1 AND key = ?2)",
            [server, key],
            |row| row.get(0),
        )
    }

    /// Notes that the notice `key` from `server` was heard, forgetting those heard long ago.
    pub fn note_link_notice_heard(&self, server: &str, key: &str) -> rusqlite::Result<()> {
        let connection = self.connection();
        let now = motile_protocol::now();
        connection.execute("DELETE FROM heard_link_notices WHERE heard_at < ?1", [now - HEARD_KEPT])?;
        connection.execute(
            "INSERT OR IGNORE INTO heard_link_notices (server, key, heard_at) VALUES (?1, ?2, ?3)",
            params![server, key, now],
        )?;
        Ok(())
    }

    pub fn save_link_notice(&self, server: &str, request: &LinkRequest) -> rusqlite::Result<()> {
        let request = serde_json::to_string(request).unwrap_or_default();
        self.connection().execute(
            "INSERT INTO link_notices (server, request, created_at) VALUES (?1, ?2, ?3)",
            params![server, request, motile_protocol::now()],
        )?;
        Ok(())
    }

    /// The requests that wait to reach other servers, oldest first, each with its id and server.
    pub fn link_notices(&self) -> rusqlite::Result<Vec<(i64, String, LinkRequest)>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT id, server, request FROM link_notices ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)))?;
        let rows = rows.collect::<rusqlite::Result<Vec<(i64, String, String)>>>()?;
        let read = rows
            .into_iter()
            .filter_map(|(id, server, request)| Some((id, server, serde_json::from_str(&request).ok()?)));
        Ok(read.collect())
    }

    /// Whether the notice `id` waits to be sent for longer than `seconds`.
    pub fn link_notice_older_than(&self, id: i64, seconds: f64) -> bool {
        let created: rusqlite::Result<f64> =
            self.connection().query_row("SELECT created_at FROM link_notices WHERE id = ?1", [id], |row| row.get(0));
        created.is_ok_and(|created| motile_protocol::now() - created > seconds)
    }

    pub fn forget_link_notice(&self, id: i64) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM link_notices WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Keeps an update for `server` until it is back, in place of the one kept before.
    pub fn queue_update(&self, server: &str, version: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO queued_updates (server, version, queued_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(server) DO UPDATE SET version = excluded.version, queued_at = excluded.queued_at",
            params![server, version, motile_protocol::now()],
        )?;
        Ok(())
    }

    pub fn queued_updates(&self) -> rusqlite::Result<Vec<QueuedUpdate>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT server, version FROM queued_updates ORDER BY queued_at")?;
        let rows = statement.query_map([], |row| Ok(QueuedUpdate { server: row.get(0)?, version: row.get(1)? }))?;
        rows.collect()
    }

    /// Drops the update kept for `server`; with `version`, only if it is still that one.
    pub fn forget_queued_update(&self, server: &str, version: Option<&str>) -> rusqlite::Result<bool> {
        let forgotten = match version {
            Some(version) => self
                .connection()
                .execute("DELETE FROM queued_updates WHERE server = ?1 AND version = ?2", [server, version])?,
            None => self.connection().execute("DELETE FROM queued_updates WHERE server = ?1", [server])?,
        };
        Ok(forgotten > 0)
    }
}

/// The threads, with `filter` after their `WHERE` and `tail` after it, each with the change that
/// last wrote it. Each thread's latest item is looked up in its indexes, never by reading its items.
pub(crate) fn threads_where<P: rusqlite::Params>(
    connection: &Connection,
    filter: &str,
    tail: &str,
    parameters: P,
) -> rusqlite::Result<Vec<(StoredThread, u64)>> {
    let filter = if filter.is_empty() { String::new() } else { format!("WHERE {filter}") };
    let mut statement = connection.prepare(&format!(
        "SELECT t.id, t.title, t.title_source, t.project_id, t.cwd, t.agent, t.model, t.effort, t.access,
                t.session_id, t.created_at, t.updated_at, t.done_at, t.needs_approval, t.turn_ended_at, t.position,
                COALESCE((SELECT MAX(rev) FROM items WHERE thread_id = t.id), 0),
                COALESCE((SELECT MAX(seq) FROM items WHERE thread_id = t.id) + 1, 0), t.worktree_branch, t.worktree_base,
                t.pull_request, t.watching, t.running, t.monitoring, t.interruption, t.agent_account, t.change,
                t.parent_thread, t.parent_tool, t.reports, t.snoozed_until, t.woke_at,
                t.started_by, COALESCE(NULLIF(t.working_position, 0), t.created_at), t.parent_side,
                t.worktree_setup_due, t.parent_server, t.started_on, t.moved_to, t.moved_from, t.bot_id,
                t.group_id, t.worktree_last_branch,
                (SELECT COUNT(*) FROM items
                 WHERE thread_id = t.id AND json_extract(payload, '$.type') = 'user'
                     AND json_extract(payload, '$.parent') IS NULL),
                t.server_group, t.last_run, t.forked_from, t.merging, t.goal
         FROM threads t
         {filter}
         {tail}"
    ))?;
    let threads = statement.query_map(parameters, |row| {
        let rev: i64 = row.get(16)?;
        let next_seq: i64 = row.get(17)?;
        let worktree: (Option<String>, Option<String>) = (row.get(18)?, row.get(19)?);
        let pull_request: Option<String> = row.get(20)?;
        let interruption: Option<String> = row.get(24)?;
        let last_run: Option<String> = row.get(45)?;
        let forked_from: Option<String> = row.get(46)?;
        let merging: Option<String> = row.get(47)?;
        let goal: Option<String> = row.get(48)?;
        let change: i64 = row.get(26)?;
        let parent: Option<String> = row.get(27)?;
        let at = |index| -> rusqlite::Result<Option<ThreadAt>> {
            let json: Option<String> = row.get(index)?;
            Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
        };
        let stored = StoredThread {
            thread: Thread {
                id: row.get(0)?,
                title: row.get(1)?,
                project_id: row.get(3)?,
                cwd: row.get(4)?,
                agent: from_text(&row.get::<_, String>(5)?).unwrap_or(Agent::Claude),
                agent_account: row.get(25)?,
                model: row.get(6)?,
                effort: row.get(7)?,
                access: from_text(&row.get::<_, String>(8)?).unwrap_or(Access::Full),
                created_at: row.get(10)?,
                updated_at: row.get(11)?,
                archived_at: row.get(12)?,
                snoozed_until: row.get(30)?,
                woke_at: row.get(31)?,
                position: row.get(15)?,
                working_position: row.get(33)?,
                running: row.get(22)?,
                monitoring: row.get(23)?,
                needs_approval: row.get(13)?,
                asking: None,
                agents: 0,
                user_messages: row.get(43)?,
                turn_ended_at: row.get(14)?,
                last_run: last_run.and_then(|json| serde_json::from_str(&json).ok()),
                pull_request: pull_request.and_then(|json| serde_json::from_str(&json).ok()),
                watching: row.get(21)?,
                git_stage: None,
                interruption: interruption.and_then(|json| serde_json::from_str(&json).ok()),
                parent: parent.map(|thread_id| ThreadParent {
                    thread_id,
                    server: row.get(36).ok().flatten(),
                    tool_id: row.get(28).ok().flatten(),
                    side: row.get(34).unwrap_or(false),
                }),
                moving: None,
                moved_to: at(38)?,
                moved_from: at(39)?,
                forked_from: forked_from.and_then(|json| serde_json::from_str(&json).ok()),
                merging: merging.and_then(|json| serde_json::from_str(&json).ok()),
                server_group: row.get(44)?,
                terminals: Vec::new(),
                dialogs: Vec::new(),
                goal: goal.and_then(|json| serde_json::from_str(&json).ok()),
                rev: rev as u64,
            },
            session_id: row.get(9)?,
            title_source: TitleSource::parse(&row.get::<_, String>(2)?),
            next_seq: next_seq as u64,
            worktree: match worktree {
                (Some(branch), Some(base)) => {
                    Some(StoredWorktree { branch, base, setup_due: row.get(35)?, last_branch: row.get(42)? })
                }
                _ => None,
            },
            reports: row.get(29)?,
            started_by: row.get(32)?,
            started_on: row.get(37)?,
            bot_id: row.get(40)?,
            group_id: row.get(41)?,
        };
        Ok((stored, change as u64))
    })?;
    threads.collect()
}

fn insert_usage(
    connection: &Connection,
    at: f64,
    thread_id: &str,
    project_id: &str,
    (agent, account): (Agent, &str),
    purpose: Purpose,
    usage: &ModelUsage,
) -> rusqlite::Result<()> {
    let tokens = usage.tokens;
    connection.execute(
        "INSERT INTO usage (at, thread_id, project_id, agent, model, input, cache_read, cache_write, output, cost_usd,
                            purpose, agent_account)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            at,
            thread_id,
            project_id,
            as_text(&agent),
            usage.model,
            tokens.input as i64,
            tokens.cache_read as i64,
            tokens.cache_write as i64,
            tokens.output as i64,
            usage.cost_usd,
            purpose.as_str(),
            account,
        ],
    )?;
    Ok(())
}

pub(crate) fn tokens_at(row: &rusqlite::Row, first: usize) -> rusqlite::Result<Tokens> {
    let count = |index: usize| row.get::<_, i64>(first + index).map(|count| count as u64);
    Ok(Tokens { input: count(0)?, cache_read: count(1)?, cache_write: count(2)?, output: count(3)? })
}

fn migrate(connection: &Connection) -> anyhow::Result<()> {
    let applied: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(applied as usize) {
        connection.execute_batch(&format!("BEGIN; {migration} PRAGMA user_version = {}; COMMIT;", index + 1))?;
    }
    renumber_agent_accounts(connection)
}

/// Accounts were once named after their names. Each gets a UUID, and its threads, usage and
/// models go with it. The usual accounts keep their agents' names, and the Gateway accounts the
/// ids the server gives them.
fn renumber_agent_accounts(connection: &Connection) -> anyhow::Result<()> {
    let setting = |name: &str| -> rusqlite::Result<Option<String>> {
        connection.query_row("SELECT value FROM settings WHERE name = ?1", [name], |row| row.get(0)).optional()
    };
    let Some(kept) = setting("agent_accounts")? else { return Ok(()) };
    let mut accounts: Vec<serde_json::Value> = serde_json::from_str(&kept)?;
    let mut renumbered = Vec::new();
    for account in &mut accounts {
        let Some(id) = account["id"].as_str().map(str::to_string) else { continue };
        let agent: Agent = serde_json::from_value(account["agent"].clone())?;
        let through_gateway = account["gateway"].as_bool() == Some(true) || account["proxy"].as_bool() == Some(true);
        if through_gateway || id == crate::agent_accounts::usual_id(agent) || uuid::Uuid::parse_str(&id).is_ok() {
            continue;
        }
        let new = uuid::Uuid::new_v4().to_string();
        account["id"] = new.clone().into();
        renumbered.push((id, new));
    }
    if renumbered.is_empty() {
        return Ok(());
    }
    let mut models: Vec<serde_json::Value> =
        setting("models")?.map(|models| serde_json::from_str(&models)).transpose()?.unwrap_or_default();
    for model in &mut models {
        let Some((_, new)) = renumbered.iter().find(|(old, _)| model["account"].as_str() == Some(old)) else {
            continue;
        };
        model["account"] = new.clone().into();
    }
    let transaction = connection.unchecked_transaction()?;
    for (old, new) in &renumbered {
        transaction.execute("UPDATE threads SET agent_account = ?2 WHERE agent_account = ?1", params![old, new])?;
        transaction.execute("UPDATE usage SET agent_account = ?2 WHERE agent_account = ?1", params![old, new])?;
    }
    let keep = "INSERT INTO settings (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = ?2";
    transaction.execute(keep, params!["agent_accounts", serde_json::to_string(&accounts)?])?;
    transaction.execute(keep, params!["models", serde_json::to_string(&models)?])?;
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::RunSettings;

    use super::*;

    #[test]
    fn a_notice_from_another_server_is_heard_once_however_often_it_comes() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        assert!(!store.heard_link_notice("s1", "k1").unwrap());
        store.note_link_notice_heard("s1", "k1").unwrap();
        store.note_link_notice_heard("s1", "k1").unwrap();
        assert!(store.heard_link_notice("s1", "k1").unwrap(), "sent again, its answer lost");
        assert!(!store.heard_link_notice("s2", "k1").unwrap(), "another server's");
    }

    #[test]
    fn a_threads_media_is_counted_by_message_leaving_out_files_its_agents_and_calls_that_sent_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        let media = |id: &str, video: bool, file: bool| serde_json::json!({ "id": id, "src": id, "video": video, "file": file, "size": 1 });
        let item = |id: &str, seq: u64, media: Vec<serde_json::Value>, parent: Option<&str>| -> Item {
            serde_json::from_value(serde_json::json!({
                "id": id, "seq": seq, "rev": seq, "created_at": 0.0, "type": "assistant", "text": "", "media": media, "parent": parent,
            }))
            .unwrap()
        };
        let tool = |id: &str, seq: u64| -> Item {
            serde_json::from_value(serde_json::json!({
                "id": id, "seq": seq, "rev": seq, "created_at": 0.0, "type": "tool", "media": [media("shot.png", false, false)],
                "call": {"id": id, "name": "screenshot", "input": "{}", "output": null, "status": "succeeded"},
            }))
            .unwrap()
        };
        let sent = |id: &str, seq: u64, status: &str| -> Item {
            serde_json::from_value(serde_json::json!({
                "id": id, "seq": seq, "rev": seq, "created_at": 0.0, "type": "tool",
                "media": [media("sent.png", false, false), media("sent.mp4", true, false)],
                "call": {"id": id, "name": SEND_TO_USER_TOOL, "input": "{\"message\":\"Look\"}", "output": null, "status": status},
            }))
            .unwrap()
        };
        let counts = |store: &Store, sent: bool| store.media_counts("t", sent).unwrap();
        {
            let connection = Connection::open(&path).unwrap();
            // Up to 0046, which counts them.
            for (index, migration) in MIGRATIONS.iter().take(45).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            connection
                .execute(
                    "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
                     VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0)",
                    [],
                )
                .unwrap();
            let before = [
                item("a", 0, vec![media("a.png", false, false), media("notes.txt", false, true)], None),
                item("b", 1, vec![], None),
                item("c", 2, vec![media("c.png", false, false)], Some("agent")),
                tool("screenshot", 3),
                sent("sent", 4, "succeeded"),
                sent("refused", 5, "failed"),
            ];
            for item in before {
                connection
                    .execute(
                        "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES ('t', ?1, ?2, ?2, ?3)",
                        params![item.id, item.seq as i64, serde_json::to_string(&item).unwrap()],
                    )
                    .unwrap();
            }
        }
        let store = Store::open(&path).unwrap();
        let (a, sent_before) = (("a".to_string(), 1, 0), ("sent".to_string(), 2, 1));
        assert_eq!(counts(&store, true), [a.clone(), sent_before.clone()], "counted when the server updates");
        assert_eq!(counts(&store, false), [a], "for a client that doesn't know of those sent");

        store
            .save_item("t", &item("d", 6, vec![media("d.mp4", true, false), media("e.png", false, false)], None))
            .unwrap();
        store.save_item("t", &item("a", 0, vec![], None)).unwrap();
        store.save_item("t", &tool("click", 7)).unwrap();
        store.save_item("t", &sent("after", 8, "succeeded")).unwrap();
        store.save_item("t", &sent("refused after", 9, "failed")).unwrap();

        let (d, after) = (("d".to_string(), 2, 1), ("after".to_string(), 2, 1));
        assert_eq!(counts(&store, true), [sent_before, d.clone(), after]);
        assert_eq!(counts(&store, false), [d]);
    }

    #[test]
    fn a_thread_counts_the_users_messages_leaving_out_replies_and_its_agents_prompts() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        store
            .connection()
            .execute(
                "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
                 VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0)",
                [],
            )
            .unwrap();
        let item = |id: &str, seq: u64, kind: &str, parent: Option<&str>| -> Item {
            serde_json::from_value(serde_json::json!({
                "id": id, "seq": seq, "rev": seq, "created_at": 0.0, "type": kind, "text": "", "attachments": [], "parent": parent,
            }))
            .unwrap()
        };
        for item in [
            item("a", 0, "user", None),
            item("b", 1, "assistant", None),
            item("c", 2, "user", Some("agent")),
            item("d", 3, "user", None),
        ] {
            store.save_item("t", &item).unwrap();
        }

        assert_eq!(store.load_threads().unwrap()[0].thread.user_messages, 2);
    }

    #[test]
    fn the_messages_missing_attached_files_are_those_reading_every_item_finds_while_a_write_goes_on() {
        fn read_all(store: &Store) -> Vec<(String, String)> {
            let connection = store.connection();
            let mut statement = connection.prepare("SELECT thread_id, payload FROM items ORDER BY rowid").unwrap();
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?))).unwrap();
            let items = rows.map(|row| row.unwrap()).map(|(thread, payload)| (thread, serde_json::from_str(&payload)));
            let missing = items.map(|(thread, item)| (thread, item.unwrap())).filter(|(_, item): &(String, Item)| {
                let ItemKind::User { attachments, .. } = &item.kind else { return false };
                attachments.iter().any(|path| !item.media.iter().any(|media| &media.src == path))
            });
            missing.map(|(thread, item)| (thread, item.id)).collect()
        }

        let mut state = 7_u64;
        let mut below = |end: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % end
        };
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        let (mut in_threads, mut under_a_parent) = (0, 0);
        for step in 0..1500 {
            // The even ones are bots' chats, the only ones where a message has a parent.
            let thread = below(8);
            let (id, bot) = (format!("t{thread}"), (thread % 2 == 0).then(|| format!("b{thread}")));
            if below(100) == 0 {
                store.delete_thread(&id).unwrap();
            }
            let insert = "INSERT OR IGNORE INTO threads (id, title, title_source, project_id, cwd, agent, access,
                                                         created_at, updated_at, bot_id)
                          VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, ?2)";
            store.connection().execute(insert, params![id, bot]).unwrap();
            let kind = if below(2) == 0 { "user" } else { "assistant" };
            let nested = below(3) == 0 && (bot.is_some() || kind == "assistant");
            let attached: Vec<String> = (0..below(3)).map(|file| format!("/uploads/{file}.png")).collect();
            let kept: Vec<_> = attached.iter().filter(|_| below(2) == 0).collect();
            let media: Vec<_> = kept
                .iter()
                .map(|src| serde_json::json!({ "id": "a.png", "src": src, "video": false, "size": 1 }))
                .collect();
            let item = serde_json::json!({
                "id": format!("i{}", below(40)), "seq": step, "rev": step, "created_at": 0.0, "type": kind,
                "text": r#"{"type":"user","attachments":["/uploads/said.png"]}"#, "attachments": attached,
                "media": media, "parent": nested.then_some("saving"),
            });
            store.save_item(&id, &serde_json::from_value(item).unwrap()).unwrap();
            if step % 10 != 0 {
                continue;
            }
            let expected = read_all(&store);
            for (thread, item) in &expected {
                match store.item(thread, item).unwrap().unwrap().parent {
                    Some(_) => under_a_parent += 1,
                    None => in_threads += 1,
                }
            }
            let _writing = store.connection();
            assert_eq!(store.messages_missing_attached().unwrap(), expected);
        }
        assert!(in_threads > 0 && under_a_parent > 0);
    }

    #[test]
    fn a_worktree_keeps_the_branch_it_was_last_seen_on() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        store
            .connection()
            .execute(
                "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at,
                                      worktree_branch, worktree_base)
                 VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'motile/t', 'main')",
                [],
            )
            .unwrap();
        let mut stored = store.load_threads().unwrap().remove(0);
        assert_eq!(stored.worktree.as_ref().unwrap().last_branch(), "motile/t");

        stored.worktree.as_mut().unwrap().last_branch = Some("spark-native".to_string());
        store.save_thread(&stored).unwrap();

        let loaded = store.load_threads().unwrap().remove(0).worktree.unwrap();
        assert_eq!((loaded.branch.as_str(), loaded.last_branch()), ("motile/t", "spark-native"));
    }

    #[test]
    fn a_thread_from_before_says_what_its_last_turn_ran_with() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(52).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            for id in ["ran", "new"] {
                let insert = "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, agent_account, model,
                                                   access, created_at, updated_at)
                              VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'claude', 'claude-opus-5-6', 'full', 0, 0)";
                connection.execute(insert, [id]).unwrap();
            }
            for (id, model, effort, ended_at) in
                [("b", "claude-opus-5-5", "", 20), ("a", "claude-sonnet-5-5", "low", 10)]
            {
                let insert = "INSERT INTO turns (id, thread_id, project_id, agent, agent_account, model, effort, access,
                                                 starter, started_at, ended_at, outcome, waited_secs, asks, steers, tools,
                                                 agents, subagents, output_tokens, reasoning_tokens)
                              VALUES (?1, 'ran', 'p', 'claude', 'work', ?2, ?3, 'full', 'user', 0, ?4, 'done', 0, 0, 0, 0,
                                      0, 0, 0, 0)";
                connection.execute(insert, params![id, model, effort, ended_at]).unwrap();
            }
        }
        let store = Store::open(&path).unwrap();
        let last_run = |id: &str| {
            let stored = store.load_threads().unwrap().into_iter().find(|stored| stored.thread.id == id).unwrap();
            store.save_thread(&stored).unwrap();
            store.load_threads().unwrap().into_iter().find(|stored| stored.thread.id == id).unwrap().thread.last_run
        };
        let ran = RunSettings {
            agent: Agent::Claude,
            agent_account: "work".into(),
            model: Some("claude-opus-5-5".into()),
            effort: None,
        };
        assert_eq!(last_run("ran"), Some(ran));
        assert_eq!(last_run("new"), None);
    }

    #[test]
    fn threads_and_usage_from_before_accounts_belong_to_their_agents_default_account() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(12).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            connection
                .execute_batch(
                    "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
                     VALUES ('t', 'Title', 'user', 'p', '/tmp', 'codex', 'full', 0, 0);
                     INSERT INTO usage (at, thread_id, project_id, agent, model, input, cache_read, cache_write, output)
                     VALUES (0, 't', 'p', 'codex', 'gpt-6', 1, 0, 0, 1);",
                )
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.load_threads().unwrap()[0].thread.agent_account, "codex");
        let buckets = store.usage(0.0, 1.0, 3600, 0).unwrap();
        assert_eq!(buckets[0].account_name, "codex");
    }

    #[test]
    fn accounts_named_after_their_names_get_uuids_with_their_threads_usage_and_models() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let store = Store::open(&path).unwrap();
            let accounts = r#"[{"id":"claude","agent":"claude","name":"Default","folder":""},
                {"id":"claude-work","agent":"claude","name":"Work","folder":"~/.claude-work"}]"#;
            let models =
                r#"[{"id":"claude-opus-5-5","name":"Opus","agent":"claude","account":"claude-work","efforts":[]}]"#;
            store.set_setting("agent_accounts", Some(accounts)).unwrap();
            store.set_setting("models", Some(models)).unwrap();
            store.connection().execute_batch(
                "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at, agent_account)
                 VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'claude-work');
                 INSERT INTO usage (at, thread_id, project_id, agent, model, input, cache_read, cache_write, output, agent_account)
                 VALUES (0, 't', 'p', 'claude', 'claude-opus-5-5', 1, 0, 0, 1, 'claude-work');",
            ).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let accounts: Vec<serde_json::Value> = serde_json::from_str(&store.setting("agent_accounts").unwrap()).unwrap();
        assert_eq!(accounts[0]["id"], "claude");
        let work = accounts[1]["id"].as_str().unwrap().to_string();
        assert!(uuid::Uuid::parse_str(&work).is_ok(), "{work}");
        assert_eq!(store.load_threads().unwrap()[0].thread.agent_account, work);
        let models: Vec<serde_json::Value> = serde_json::from_str(&store.setting("models").unwrap()).unwrap();
        assert_eq!(models[0]["account"], work);
        let usage: String =
            store.connection().query_row("SELECT agent_account FROM usage", [], |row| row.get(0)).unwrap();
        assert_eq!(usage, work);
        drop(store);
        let again: Vec<serde_json::Value> =
            serde_json::from_str(&Store::open(&path).unwrap().setting("agent_accounts").unwrap()).unwrap();
        assert_eq!(again[1]["id"], work, "an account keeps its id from then on");
    }

    #[test]
    fn a_thread_goes_on_after_its_last_item_and_its_latest_revision() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        let store = Store::open(&path).unwrap();
        {
            let connection = store.connection();
            for id in ["talked", "quiet"] {
                connection
                    .execute(
                        "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at,
                                              updated_at, agent_account)
                         VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'claude')",
                        [id],
                    )
                    .unwrap();
            }
            // The first item was changed last, so the latest revision isn't the last item's.
            for (id, seq, rev) in [("a", 0, 9), ("b", 1, 2), ("c", 2, 3)] {
                connection
                    .execute(
                        "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES ('talked', ?1, ?2, ?3, '{}')",
                        params![id, seq, rev],
                    )
                    .unwrap();
            }
        }
        let threads: HashMap<String, (u64, u64)> = store
            .load_threads()
            .unwrap()
            .into_iter()
            .map(|stored| (stored.thread.id, (stored.next_seq, stored.thread.rev)))
            .collect();
        assert_eq!(threads["talked"], (3, 9));
        assert_eq!(threads["quiet"], (0, 0));
    }

    #[test]
    fn the_threads_agents_started_before_keep_who_started_them_and_the_users_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(23).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            let thread = |id: &str, parent: Option<&str>| {
                connection
                    .execute(
                        "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at,
                                              updated_at, agent_account, parent_thread)
                         VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'claude', ?2)",
                        params![id, parent],
                    )
                    .unwrap();
            };
            thread("agent", None);
            thread("child", Some("agent"));
            thread("grandchild", Some("child"));
            thread("made", None);
            thread("users", None);
            let call = |name: &str, status: &str, output: &str| {
                serde_json::json!({"id": name, "seq": 0, "rev": 0, "created_at": 0.0, "type": "tool",
                    "call": {"id": name, "name": name, "input": "{}", "output": output, "status": status}})
                .to_string()
            };
            let made = call("mcp__motile__create_thread", "succeeded", r#"{"id":"made","title":"Made"}"#);
            // A call that failed, or another tool that answered with a thread's id, made nothing.
            let failed = call("mcp__motile__create_thread", "failed", r#"{"id":"users"}"#);
            let read = call("mcp__motile__agent_status", "succeeded", r#"{"id":"users"}"#);
            for (id, payload) in [("1", made), ("2", failed), ("3", read)] {
                connection
                    .execute(
                        "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES ('agent', ?1, ?1, 0, ?2)",
                        params![id, payload],
                    )
                    .unwrap();
            }
        }
        let store = Store::open(&path).unwrap();
        let mut started: Vec<(String, Option<String>)> =
            store.load_threads().unwrap().into_iter().map(|stored| (stored.thread.id, stored.started_by)).collect();
        started.sort();
        let by = |id: &str| Some(id.to_string());
        assert_eq!(
            started,
            [
                ("agent".into(), None),
                ("child".into(), by("agent")),
                ("grandchild".into(), by("child")),
                ("made".into(), by("agent")),
                ("users".into(), None),
            ]
        );
    }

    #[test]
    fn a_thread_an_agent_of_another_server_started_becomes_a_root_thread() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(39).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            let thread = |id: &str, parent: Option<&str>, server: Option<&str>| {
                connection
                    .execute(
                        "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at,
                                              updated_at, agent_account, parent_thread, parent_server, started_by,
                                              started_on)
                         VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'claude', ?2, ?3, ?2, ?3)",
                        params![id, parent, server],
                    )
                    .unwrap();
            };
            thread("remote", Some("lead"), Some("studio"));
            thread("local", Some("remote"), None);
        }
        let store = Store::open(&path).unwrap();
        let mut threads: Vec<_> = store
            .load_threads()
            .unwrap()
            .into_iter()
            .map(|stored| {
                let parent = stored.thread.parent.map(|parent| parent.thread_id);
                (stored.thread.id, parent, stored.started_by, stored.started_on)
            })
            .collect();
        threads.sort();
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            threads,
            [
                ("local".into(), some("remote"), some("remote"), None),
                ("remote".into(), None, some("lead"), some("studio")),
            ]
        );
    }

    #[test]
    fn the_proxys_accounts_become_the_gateways_with_their_threads_sessions_and_folders() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(20).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            let accounts = r#"[{"id":"claude","agent":"claude","name":"Default","folder":""},
                {"id":"proxy-claude","agent":"claude","name":"Proxy","folder":"/data/proxy/proxy-claude","proxy":true},
                {"id":"proxy-claude:org-1","agent":"claude","name":"Proxy","folder":"/data/proxy/proxy-claude","proxy":true}]"#;
            connection.execute("INSERT INTO settings (name, value) VALUES ('agent_accounts', ?1)", [accounts]).unwrap();
            connection.execute_batch(
                "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at, agent_account)
                 VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, 'proxy-claude:org-1');
                 INSERT INTO thread_sessions (thread_id, agent, sessions_folder, account)
                 VALUES ('t', 'claude', '/data/proxy/proxy-claude', 'proxy-claude');",
            ).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let accounts: Vec<serde_json::Value> = serde_json::from_str(&store.setting("agent_accounts").unwrap()).unwrap();
        let moved: Vec<(&str, &str, &str, bool)> = accounts
            .iter()
            .map(|account| {
                let field = |name: &str| account[name].as_str().unwrap_or_default();
                (field("id"), field("name"), field("folder"), account["gateway"].as_bool().unwrap_or_default())
            })
            .collect();
        assert_eq!(
            moved,
            [
                ("claude", "Default", "", false),
                ("gateway-claude", "Gateway", "/data/gateway/gateway-claude", true),
                ("gateway-claude:org-1", "Gateway", "/data/gateway/gateway-claude", true),
            ]
        );
        assert_eq!(store.load_threads().unwrap()[0].thread.agent_account, "gateway-claude:org-1");
        let (sessions_folder, account): (String, String) = store
            .connection()
            .query_row("SELECT sessions_folder, account FROM thread_sessions", [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!((sessions_folder.as_str(), account.as_str()), ("/data/gateway/gateway-claude", "gateway-claude"));
    }

    #[test]
    fn a_queued_update_replaces_the_one_before_and_is_forgotten_only_as_delivered() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        store.queue_update("laptop", "0.1.10").unwrap();
        store.queue_update("laptop", "0.1.12").unwrap();
        store.queue_update("desktop", "0.1.12").unwrap();
        let kept =
            |store: &Store| store.queued_updates().unwrap().into_iter().map(|update| (update.server, update.version));
        assert_eq!(kept(&store).collect::<Vec<_>>().len(), 2);
        assert!(kept(&store).any(|kept| kept == ("laptop".into(), "0.1.12".into())));

        assert!(!store.forget_queued_update("laptop", Some("0.1.10")).unwrap(), "a newer one was asked for since");
        assert!(store.forget_queued_update("laptop", Some("0.1.12")).unwrap());
        assert!(store.forget_queued_update("desktop", None).unwrap());
        assert_eq!(kept(&store).count(), 0);
    }

    fn showing(id: &str, size: u64, poster: Option<&str>) -> Item {
        let media = serde_json::json!({
            "id": id, "src": id, "video": poster.is_some(), "size": size, "width": null, "height": null,
            "poster": poster,
        });
        let item = serde_json::json!({
            "id": id, "seq": 0, "rev": 0, "created_at": 0.0, "media": [media], "type": "assistant", "text": "",
        });
        serde_json::from_value(item).unwrap()
    }

    #[test]
    fn programs_are_read_from_replies_and_what_was_sent_to_the_user() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        put_thread(&store.connection(), "t", None);
        let save = |id: &str, seq: u64, kind: serde_json::Value, more: serde_json::Value| {
            let mut item = serde_json::json!({ "id": id, "seq": seq, "rev": seq + 1, "created_at": 0.0 });
            for fields in [kind, more] {
                item.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            }
            store.save_item("t", &serde_json::from_value(item).unwrap()).unwrap();
        };
        let program = "Here:\n\n```openui-lang\nroot = Card([Title(\"Hi\")])\n```";
        let call = |name: &str, status: &str| {
            let input = serde_json::json!({ "message": program }).to_string();
            serde_json::json!({
                "type": "tool",
                "call": {"id": "c", "name": name, "input": input, "output": null, "status": status},
            })
        };
        let changed = serde_json::json!({ "ui": {"1": {"$name": "Ada"}} });
        let childs = serde_json::json!({ "ui": {"1": {"$name": "Ada"}}, "parent": "agent" });
        save("before", 0, call(SEND_TO_USER_TOOL, "succeeded"), changed.clone());
        let told = serde_json::json!([{"item_id": "before", "block": 1, "state": {"$name": "Ada"}}]);
        let message = serde_json::json!({"type": "user", "text": "Hi", "attachments": [], "programs": told});
        save("told", 1, message, serde_json::json!({}));
        save("reply", 2, serde_json::json!({"type": "assistant", "text": program}), changed.clone());
        save("sent", 3, call(SEND_TO_USER_TOOL, "succeeded"), changed.clone());
        save("unchanged", 4, call(SEND_TO_USER_TOOL, "succeeded"), serde_json::json!({}));
        save("failed", 5, call(SEND_TO_USER_TOOL, "failed"), changed.clone());
        save("childs", 6, call(SEND_TO_USER_TOOL, "succeeded"), childs);
        save("another", 7, call("Write", "succeeded"), serde_json::json!({}));
        save("plan", 8, call(PLAN_TOOL, "succeeded"), changed.clone());
        let spaced = serde_json::json!({"type": "assistant", "text": "~~~ openui-lang\nroot = Card([])\n~~~"});
        save("spaced", 9, spaced, serde_json::json!({}));

        let ids = |items: Vec<Item>| items.into_iter().map(|item| item.id).collect::<Vec<_>>();
        assert_eq!(ids(store.program_states("t").unwrap()), ["before", "told", "reply", "sent", "failed", "plan"]);
        let read = ids(store.program_items("t").unwrap());
        assert_eq!(read, ["before", "told", "reply", "sent", "unchanged", "failed", "plan", "spaced"]);
    }

    fn due_in_order(store: &Store) -> Vec<String> {
        let mut seen = Vec::new();
        while let Some(due) = store.next_due_media(|due| !seen.contains(&due.id)).unwrap() {
            seen.push(due.id);
        }
        seen
    }

    fn put_thread(connection: &Connection, id: &str, moved_from: Option<&str>) {
        let insert = "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at,
                                           updated_at, moved_from)
                      VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0, ?2)";
        connection.execute(insert, [Some(id), moved_from]).unwrap();
    }

    #[test]
    fn a_moved_threads_files_are_due_latest_first_with_the_large_ones_after_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        put_thread(&store.connection(), "t", None);
        let items = [
            showing("first.png", 10, None),
            showing("film.mp4", 9_000_000, Some("poster.jpg")),
            showing("last.png", 10, None),
        ];
        store.await_media("t", "studio", &items).unwrap();
        assert_eq!(due_in_order(&store), ["last.png", "poster.jpg", "first.png", "film.mp4"]);

        store.forget_due_media("last.png", Some("another")).unwrap();
        assert!(store.media_due("last.png").unwrap().is_some());
        store.forget_due_media("last.png", None).unwrap();
        assert_eq!(due_in_order(&store), ["poster.jpg", "first.png", "film.mp4"]);
        store.delete_thread("t").unwrap();
        assert_eq!(due_in_order(&store), [""; 0]);
    }

    #[test]
    fn the_files_of_threads_that_moved_here_before_are_due_once_the_server_updates() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(55).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            put_thread(&connection, "moved", Some(r#"{"server": "studio", "thread_id": "before"}"#));
            put_thread(&connection, "own", None);
            let film = showing("film.mp4", 9_000_000, Some("poster.jpg"));
            for (thread, item) in [("moved", film), ("own", showing("own.png", 10, None))] {
                let insert = "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES (?1, ?2, 0, 0, ?3)";
                connection.execute(insert, [thread, &item.id, &serde_json::to_string(&item).unwrap()]).unwrap();
            }
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(due_in_order(&store), ["poster.jpg", "film.mp4"]);
        let film = DueMedia { id: "film.mp4".to_string(), server: "studio".to_string(), large: true };
        assert_eq!(store.media_due("film.mp4").unwrap(), Some(film));
        assert_eq!(store.media_of("moved").unwrap().len(), 2, "deleting another thread leaves them");
    }

    #[test]
    fn a_moved_threads_files_are_kept_once_it_is_deleted_until_the_other_server_has_them() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.sqlite")).unwrap();
        store.owe_media("workshop", &[showing("shot.png", 10, None)]).unwrap();
        assert!(store.owes_media("workshop", "shot.png").unwrap() && !store.owes_media("attic", "shot.png").unwrap());
        assert!(store.shows_media("shot.png").unwrap() && store.shown_media().unwrap().contains("shot.png"));
        store.forget_old_moved_media().unwrap();
        assert!(store.shows_media("shot.png").unwrap(), "it has only just moved");
        store.forget_owed_media("workshop", "shot.png").unwrap();
        assert!(!store.shows_media("shot.png").unwrap() && !store.shown_media().unwrap().contains("shot.png"));
    }
}
