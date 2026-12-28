//! What the account's servers say to each other on `LINK_ALPN`. A server accepts a connection only
//! from another server of its account, and each stream carries one `LinkRequest` and its `LinkReply`,
//! allowed only along a link the account has: a `Tool` or a `Move` from a server that links to this
//! one, a `Notice` or a `Media` from a server this one links to.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wire::{Access, Actor, Agent, AgentNotice, BotFace, Item, Thread};

pub const LINK_ALPN: &[u8] = b"motile-link/1";

/// The approval a thread waits with while its agent asks the user to link this server to another:
/// its input is a `LinkAsk`, and it is allowed with `answers[DIRECTION]` one of `BOTH_WAYS`, `ONE_WAY`.
pub const LINK_ASK_TOOL: &str = "motile_link_server";
/// The approval a thread waits with while its agent asks the user to move it to another server: its
/// input is a `MoveAsk`.
pub const MOVE_ASK_TOOL: &str = "motile_move_thread";
pub const DIRECTION: &str = "direction";
pub const BOTH_WAYS: &str = "both";
pub const ONE_WAY: &str = "one_way";

/// What a `LINK_ASK_TOOL` approval asks.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct LinkAsk {
    /// This server's key.
    pub from: String,
    /// The server the agent would command.
    pub to: String,
    /// Why, in the agent's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What a `MOVE_ASK_TOOL` approval asks.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MoveAsk {
    /// The server the thread would go on on.
    pub to: String,
    /// This server links to it already; otherwise allowing the move links it both ways first.
    pub linked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The agent a request comes from, on the server that sent it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct RemoteCaller {
    pub thread_id: String,
    pub title: String,
    pub agent: Agent,
    pub account: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// "" for the model's default; `None` from a server from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The caller's own access: nothing it does on the other server goes beyond it.
    pub access: Access,
    /// Its project's repository, as `Project.origin` names it: the project there with the same
    /// one is where its agents and threads work unless it names another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// It is a bot's routine, run while the user may be away: it only drives the threads it started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routine: bool,
    /// The bot whose chat it is, which asks as itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<CallerBot>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct CallerBot {
    pub id: String,
    pub name: String,
    pub face: BotFace,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LinkRequest {
    /// One of the `motile` tools with its arguments, run as `caller` would run it on its own server.
    Tool {
        caller: RemoteCaller,
        tool: String,
        arguments: Value,
    },
    /// What happened in a thread that an agent of the server that hears it started on the sender.
    Notice {
        parent_thread_id: String,
        notice: AgentNotice,
        /// What the parent's agent is told, as it would be of an agent of its own server.
        #[serde(default)]
        text: String,
        /// The same each time the notice is sent again, so that it is heard once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        /// The id of the turn whose end it tells of, which the parent's journal keeps once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<String>,
        /// When that turn ended.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<f64>,
    },
    /// A thread moves to the server that hears it; `work_bytes` bytes of its work follow on the
    /// stream, as `MovedThread` describes.
    Move {
        moved: Box<MovedThread>,
    },
    /// Asks for a file of a thread that moved from the server that hears it to the sender. It
    /// follows the answer on the stream, and the sender then says `true` once it has it.
    Media {
        id: String,
        /// Someone waits for it: it goes ahead of the ones nobody asked for yet.
        #[serde(default)]
        urgent: bool,
    },
    /// Asks for the thread the sender's `thread_id` became here, when the answer to its `Move` was
    /// lost on the way.
    Moved {
        thread_id: String,
    },
    Ping,
    /// Updates the server that hears it to `version`, as a client asked while it was off.
    Update {
        version: String,
    },
    /// The server that sends it has just started: what is kept for it is due now.
    Back,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LinkReply {
    Tool {
        result: Value,
    },
    Ok,
    /// The moved thread's id where it goes on.
    Moved {
        thread_id: String,
    },
    /// The file asked for, `size` bytes that follow on the stream.
    Media {
        size: u64,
    },
    Error {
        message: String,
    },
    /// It couldn't be done now, but can be later: the sender keeps it and sends it again. A server
    /// from before it reads it as one it couldn't reach, and does the same.
    Retry {
        message: String,
    },
}

/// A thread on its way to another server.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MovedThread {
    pub thread: Thread,
    /// Its transcript, oldest first.
    pub items: Vec<Item>,
    /// Its project's repository, as `origin` names it; none for a folder with no remote.
    pub origin: Option<String>,
    pub project_name: String,
    /// The branch it works on, and the commit it is at.
    pub branch: Option<String>,
    pub head: Option<String>,
    /// The size of the tar that follows: `commits.bundle`, `changes.patch` and `files/`.
    pub work_bytes: u64,
    /// It has no project: `files/` is its whole folder, and it goes on in a folder of its own.
    #[serde(default)]
    pub no_project: bool,
    /// How many of the last messages the agent hasn't answered.
    #[serde(default)]
    pub unanswered: usize,
    pub by: Actor,
}
