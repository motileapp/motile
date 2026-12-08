//! A thread's terminal in a client: what the client is told of it as `terminal` events. The server
//! runs the terminal; the client keeps its lines and applies each change to them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use motile_protocol::terminal::{ScreenChange, TerminalInput, TerminalUpdate};
use serde::Serialize;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminalStatus {
    Connecting,
    Showing,
    /// The shell ended, or the terminal was closed.
    Ended,
    /// It can't be shown now, and `message` says why.
    Failed,
}

/// How a terminal a view shows stands, and what changed of its screen.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TerminalView {
    pub terminal_id: String,
    pub status: TerminalStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What changed since the last; the first after `connecting` has all of the screen and the
    /// history, and the client starts again from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<ScreenChange>,
}

impl TerminalView {
    pub fn status(terminal_id: &str, status: TerminalStatus, message: Option<String>) -> Self {
        Self { terminal_id: terminal_id.to_string(), status, message, change: None }
    }

    /// What the client is told of an update from the server.
    pub fn of(terminal_id: &str, update: TerminalUpdate) -> Option<Self> {
        match update {
            TerminalUpdate::Screen(change) => {
                Some(Self { change: Some(change), ..Self::status(terminal_id, TerminalStatus::Showing, None) })
            }
            TerminalUpdate::Exited { .. } => Some(Self::status(terminal_id, TerminalStatus::Ended, None)),
            TerminalUpdate::Error { message } => Some(Self::status(terminal_id, TerminalStatus::Ended, Some(message))),
            TerminalUpdate::Taken { .. } | TerminalUpdate::Other => None,
        }
    }
}

/// A terminal a view shows: where it is, its size, and where its input goes.
pub struct Watched {
    pub server_id: String,
    pub thread_id: String,
    pub size: (u16, u16),
    pub inputs: mpsc::UnboundedSender<TerminalInput>,
    pub task: AbortHandle,
    /// The server said it ended, so it isn't asked for again when the server comes back.
    pub over: Arc<AtomicBool>,
}

impl Watched {
    /// It stopped with the connection, and is shown again once the server is back.
    pub fn resumes(&self, server_id: &str) -> bool {
        self.server_id == server_id && self.task.is_finished() && !self.over.load(Ordering::Relaxed)
    }
}
