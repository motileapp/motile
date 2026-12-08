//! A thread's terminal in a client: what the client is told of it as `terminal` events. The server
//! runs the terminal; the client keeps its lines and applies each change to them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// What a view typed into a terminal, numbered on the view's own stream and kept until the server
/// says it took it, so that what is sent again on a new connection is taken once.
pub struct Typed {
    /// The view's stream, which outlives the connections it is sent on.
    pub stream: String,
    last: u64,
    untaken: VecDeque<(u64, TerminalInput)>,
    /// The size it last asked for, which a terminal opened again takes.
    pub size: Option<(u16, u16)>,
}

impl Default for Typed {
    fn default() -> Self {
        Self { stream: uuid::Uuid::new_v4().to_string(), last: 0, untaken: VecDeque::new(), size: None }
    }
}

impl Typed {
    /// Numbers `input`, the next of the stream, and keeps it until it is taken.
    pub fn number(&mut self, input: TerminalInput) -> TerminalInput {
        self.last += 1;
        self.untaken.push_back((self.last, input.clone()));
        TerminalInput::Numbered { seq: self.last, input: Box::new(input) }
    }

    /// The server took everything up to `seq`.
    pub fn taken(&mut self, seq: u64) {
        while self.untaken.front().is_some_and(|(kept, _)| *kept <= seq) {
            self.untaken.pop_front();
        }
    }

    /// The server took everything up to `seq` of the stream as of the connection that opened. A
    /// server that knows less of it than was taken before is another than the one that took it, as
    /// after a restart without a handover: what waits went to a shell that is gone, and isn't sent.
    pub fn resumed(&mut self, seq: u64) {
        if self.untaken.front().is_some_and(|(kept, _)| *kept > seq + 1) {
            self.untaken.clear();
            return;
        }
        self.taken(seq);
    }

    /// What the server hasn't said it took, numbered as it was first sent, to send again.
    pub fn untaken(&self) -> Vec<TerminalInput> {
        let numbered =
            |(seq, input): &(u64, TerminalInput)| TerminalInput::Numbered { seq: *seq, input: Box::new(input.clone()) };
        self.untaken.iter().map(numbered).collect()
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
    pub typed: Arc<Mutex<Typed>>,
}

impl Watched {
    /// It stopped with the connection, and is shown again once the server is back.
    pub fn resumes(&self, server_id: &str) -> bool {
        self.server_id == server_id && self.task.is_finished() && !self.over.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> TerminalInput {
        TerminalInput::Text { text: text.to_string() }
    }

    #[test]
    fn input_is_sent_again_until_the_server_took_it() {
        let mut typed = Typed::default();

        let first = typed.number(text("l"));
        typed.number(text("s"));
        typed.number(text("\r"));
        typed.taken(1);

        assert_eq!(first, TerminalInput::Numbered { seq: 1, input: Box::new(text("l")) });
        assert_eq!(
            typed.untaken(),
            vec![
                TerminalInput::Numbered { seq: 2, input: Box::new(text("s")) },
                TerminalInput::Numbered { seq: 3, input: Box::new(text("\r")) },
            ]
        );
        typed.taken(3);
        assert!(typed.untaken().is_empty());
        assert_eq!(typed.number(text("x")), TerminalInput::Numbered { seq: 4, input: Box::new(text("x")) });
    }

    #[test]
    fn input_isnt_sent_again_to_a_server_that_doesnt_know_the_stream() {
        let mut typed = Typed::default();
        typed.number(text("y"));
        typed.number(text("\r"));
        typed.taken(1);
        let mut handed_over = Typed { untaken: typed.untaken.clone(), ..Typed::default() };

        typed.resumed(0);
        handed_over.resumed(1);

        assert!(typed.untaken().is_empty());
        assert_eq!(handed_over.untaken(), vec![TerminalInput::Numbered { seq: 2, input: Box::new(text("\r")) }]);
    }
}
