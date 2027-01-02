//! A thread's transcript as the rows a client draws: one per user message, stretch of prose, code
//! block, tool call and so on. The clients keep a list of these and apply the splices sent to them.
//!
//! The work of a turn takes little room: tool calls that follow one another are one row that
//! opens into them, and once a turn has ended, everything before its last message folds behind
//! a single row.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use motile_protocol::attachment_marks;
pub use motile_protocol::labels::short_model_name;
use motile_protocol::labels::{self, bot_event};
use motile_protocol::link::{BOTH_WAYS, LINK_ASK_TOOL, LinkAsk, MOVE_ASK_TOOL, MoveAsk, ONE_WAY};
use motile_protocol::models;
use motile_protocol::quotes;
use motile_protocol::thread_links;
use motile_protocol::wire::{
    Activity, Actor, Agent, Approval, Ask, Change, ChangedFile, HandoffEnd, Item, ItemKind, Media, ModelInfo, Moving,
    PLAN_TOOL, QUESTION_TOOL, Queued, RunOutcome, ServerReason, SideChatMention, SkillMention, Thread, ThreadAt,
    ToolCall, ToolStatus, TurnChanges,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bot_mentions::KnownBot;
use crate::model_mentions::{self, KnownModel};
use crate::server_mentions::{self, KnownServer};

use super::agents::{self, AgentState, AgentView, ThreadState, workflow_name};
use super::computer_use;
use super::highlight::{self, COMMAND, Incremental, Spans};
use super::markdown::{self, Block, ParaKind, Prose, Source};
use super::openui::UiRow;
use super::tool_parts::{self, PartKind, ToolPart};
use crate::bots::groups::MemberView;
use crate::bots::pages;
use crate::highlights::{Mark, Message, Shown};

/// A turn that changed more files than this shows them with their folders closed.
const OPEN_UP_TO_FILES: usize = 12;

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Row {
    /// Stable while the row's content grows, so the client can update it in place.
    pub id: String,
    pub item: String,
    /// The row belongs to the group above it, which is open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub nested: bool,
    #[serde(flatten)]
    pub kind: RowKind,
    /// What is right above it in the reply, for a prose row and a work row: the space above
    /// the row depends on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
    /// In a chat, the part of a reply's bubble the row is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble: Option<Bubble>,
    /// In a chat it is right under the time or a line across the chat, whose own room stands in
    /// for the gap above it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub under_line: bool,
    /// In a chat it is the work of the open fold under an answer, and starts where the fold's
    /// words do.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub in_fold: bool,
    /// In a chat it ends its turn's work and keeps the speaker's gap under its words itself, so
    /// that the row under it keeps none of its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gap_below: bool,
    /// In a chat it is a line across, which stands further apart from the rows around it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
    /// In a chat it is an agent's row right under a bubble, which keeps no room under it, so the
    /// row keeps a run's gap above it, or a fold right under its answer's bubble, which stands
    /// closer to it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub under_bubble: bool,
    /// In a group chat it is on the line of this member's name: the member's row, or its turn's
    /// fold, which stands beside the name. What the fold shows has it too, and starts where the
    /// name does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_name: Option<String>,
}

impl Row {
    /// Whether the row shows the picture of the image or the video `media`, as itself or as a
    /// message's tile.
    pub fn shows_picture(&self, media: &str) -> bool {
        match &self.kind {
            RowKind::Media { media: shown, .. } => shown == media,
            RowKind::User { attachments, .. } => {
                attachments.iter().any(|file| !file.file && file.media.as_deref() == Some(media))
            }
            _ => false,
        }
    }
}

/// A file attached to a message. An image or a video is shown: the client asks the core for the
/// file `media` names, and for a video's `poster` until it plays. Any other `file` that `media`
/// names is offered to download.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Attached {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub size: u64,
}

fn is_zero(size: &u64) -> bool {
    *size == 0
}

/// What stands beside a message that the user didn't write: the icon of the agent that sent it.
#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MessageAvatar {
    None,
    Claude,
    Codex,
    Antigravity,
    #[serde(rename = "opencode")]
    OpenCode,
}

impl MessageAvatar {
    pub fn of(by: &Actor) -> Self {
        match by {
            Actor::Agent { agent: Agent::Claude, .. } => Self::Claude,
            Actor::Agent { agent: Agent::Codex, .. } => Self::Codex,
            Actor::Agent { agent: Agent::Antigravity, .. } => Self::Antigravity,
            Actor::Agent { agent: Agent::OpenCode, .. } => Self::OpenCode,
            Actor::Server { .. } | Actor::User { .. } | Actor::Bot { .. } | Actor::Unknown => Self::None,
        }
    }

    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

/// What the working line of a chat's running turn says: "Working for 12s · Running report.py".
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct Live {
    /// "Working", or all it says while the turn waits for the user.
    pub words: String,
    /// What the words' time counts from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<f64>,
    /// It waits for the user, so nothing on it moves.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// The call it is at, "Running report.py", unless the open line lists it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub now: String,
}

impl Live {
    fn of(activity: &Activity) -> Self {
        if let Some(approval) = activity.approvals.first() {
            let words = match approval.ask() {
                Ask::Approval => "Waiting for your approval",
                Ask::Question => "Waiting for your answer",
                Ask::Plan => "Waiting for you to review the plan",
            };
            return Self { words: words.to_string(), waits: true, ..Self::default() };
        }
        let (words, since) = match (activity.compacting, activity.thinking) {
            (true, _) => ("Compacting", activity.compacting_since),
            (false, true) => ("Thinking", activity.started_at),
            (false, false) => ("Working", activity.started_at),
        };
        Self { words: words.to_string(), since, ..Self::default() }
    }

    /// Names the call the turn is at, if what it did last is one.
    fn at_call(&self, last: Option<&Row>) -> Self {
        let now = match last.map(|row| &row.kind) {
            Some(RowKind::Tool { tool }) if self.words == "Working" => format!("{} {}", tool.verb, tool.target),
            _ => String::new(),
        };
        Self { now: now.trim_end().to_string(), ..self.clone() }
    }
}

/// The bot that asked a message with ask_bot or highlighted one, as its avatar shows it.
pub fn acting_bot(by: &Actor) -> Option<ChipMember> {
    let Actor::Bot { bot_id, name, face: Some(face) } = by else { return None };
    Some(ChipMember {
        bot_id: bot_id.clone(),
        name: name.clone(),
        drawing: Box::new(crate::bots::drawing(face.shape)),
        color: face.color.token().to_string(),
        written: None,
    })
}

/// What the card an avatar opens says of who sent the message.
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct MessageSender {
    /// The thread whose agent sent it, and the account and model the agent ran on then. The model is
    /// empty for the agent's default.
    pub thread_id: String,
    pub account: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort it ran at: "" for the model's default, `None` where it wasn't recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What it did: "Started this thread", or empty for an agent's later message.
    pub note: String,
    /// The server the sending thread is on, when it is another one: its id, which the thread is
    /// opened on, and its name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
}

impl MessageSender {
    pub fn of(by: &Actor, first: bool) -> Self {
        let Actor::Agent { thread_id, account, model, effort, server, .. } = by else { return Self::default() };
        Self {
            thread_id: thread_id.clone(),
            account: account.clone(),
            model: model.clone(),
            effort: effort.clone(),
            note: if first { "Started this thread".to_string() } else { String::new() },
            server_id: server.clone().unwrap_or_default(),
            server: String::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.note.is_empty() && self.thread_id.is_empty()
    }
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowKind {
    User {
        text: String,
        links: Vec<markdown::Link>,
        /// The skills the message starts and the threads it links to, each drawn as a chip in place
        /// of its `$name` or its link.
        skills: Vec<SkillChip>,
        attachments: Vec<Attached>,
        at: f64,
        /// The message is long enough to be shown cut, with a button that shows the rest.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        collapsible: bool,
        #[serde(skip_serializing_if = "MessageAvatar::is_none")]
        avatar: MessageAvatar,
        #[serde(skip_serializing_if = "MessageSender::is_empty")]
        sender: MessageSender,
        /// The bot that asked it with ask_bot, whose face is its avatar and opens its card.
        #[serde(skip_serializing_if = "Option::is_none")]
        sender_bot: Option<ChipMember>,
        /// In a chat the reply under it starts with work, as an agent it started, which keeps no
        /// room above it: the message keeps a speaker's gap under it instead.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        work_below: bool,
        /// In a chat it is right under another message of the same sender's, and keeps a run's gap
        /// above it, as a reply's bubble does.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        after_own: bool,
        /// The words of it that are highlighted.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        highlights: Vec<Mark>,
    },
    Prose {
        #[serde(flatten)]
        prose: Prose,
    },
    Code {
        language: String,
        code: String,
        /// `None` until the code has been highlighted; the client asks for it when the row is seen.
        spans: Option<Spans>,
    },
    Tool {
        #[serde(flatten)]
        tool: Tool,
    },
    Thinking {
        #[serde(flatten)]
        prose: Prose,
    },
    /// A program the reply shows, which the core runs. Its tree comes with the row and changes
    /// through `ui_patch` events.
    Ui {
        #[serde(flatten)]
        ui: UiRow,
    },
    /// An image or a video the reply shows. The client asks the core for the file `media` names.
    Media {
        media: String,
        video: bool,
        /// In pixels, for an image: the row has its size before the file is there.
        width: Option<u32>,
        height: Option<u32>,
        size: u64,
        /// What the agent said it shows.
        alt: String,
        /// The file's name where the agent made it.
        name: String,
        /// The image that stands for a video until it plays.
        #[serde(skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
    },
    /// Any other file the reply sends, which the client offers to download. The client asks the
    /// core for the file `media` names.
    File {
        media: String,
        size: u64,
        /// What the agent said it is.
        alt: String,
        name: String,
    },
    /// Tool calls that followed one another, as one row.
    Group {
        /// What they did, "Read 3 files and ran 2 commands", or while the turn runs, what the
        /// latest one is doing.
        title: String,
        /// What the latest one acts on, while the turn runs.
        target: String,
        icon: &'static str,
        running: bool,
        failed: bool,
        open: bool,
        /// When the latest one that still runs started.
        #[serde(skip_serializing_if = "Option::is_none")]
        started_at: Option<f64>,
    },
    /// Stands for everything a finished turn did before its last message, or in a chat what its
    /// running turn has done so far.
    Fold {
        duration_ms: Option<u64>,
        stopped: bool,
        open: bool,
        /// When the turn started.
        at: f64,
        /// The turn still runs: the row is the chat's working line.
        #[serde(skip_serializing_if = "Option::is_none")]
        live: Option<Live>,
    },
    /// The line under what an open fold, server's note or quiet routine shows, over what follows.
    FoldEnd,
    Error {
        message: String,
        /// The account whose sign-in stopped working, which the row offers to sign in again.
        #[serde(skip_serializing_if = "Option::is_none")]
        sign_in: Option<String>,
    },
    /// What a finished turn changed in the thread's folder. The row's item is the one that ends
    /// the turn, which names the turn when its diff is asked for.
    Changes {
        files: usize,
        added: u32,
        removed: u32,
        /// When the turn ended.
        at: f64,
        /// The files under their folders, each folder before what is in it.
        entries: Vec<ChangeEntry>,
    },
    TurnEnd {
        duration_ms: Option<u64>,
        cost_usd: Option<f64>,
        is_error: bool,
        stopped: bool,
        /// The turn's fold says how long it took, so this row doesn't.
        folded: bool,
        /// When the turn ended.
        at: f64,
    },
    /// The thread went on with another agent or account from the next turn.
    Handoff { from: HandoffLabel, to: HandoffLabel },
    /// The thread was forked from another one here, or a fork of it was merged back: "Forked from Fix
    /// the login", "Merged back from Fix the login fork · Goes with your next message". It opens the
    /// other thread, by its `url`.
    Fork { label: String, url: String, merged: bool },
    /// A line across the transcript that says what happened: "Context compacted · 21k → 2.9k
    /// tokens", "Memory saved · New session", or a bot's routine made, "Created routine · Check the deploys".
    Compaction { label: String },
    /// A bot's routine ran from here. A quiet run, one that found nothing new, folds what the bot
    /// did under the row, which opens it.
    Routine {
        name: String,
        /// When it started.
        at: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        outcome: Option<RunOutcome>,
        /// "1m 40s", "No change", "Failed" or "Skipped"; empty while it runs.
        detail: String,
        folds: bool,
        open: bool,
    },
    /// A page a bot saved: its title, its description or when it was updated, and Open, which
    /// opens the page by its `slug`. `bot_id` is the member of a group chat that saved it, whose
    /// page it is; in a bot's own chat it is the chat's bot.
    Page {
        slug: String,
        title: String,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        bot_id: Option<String>,
    },
    /// A chat's messages go on from here after a while or on another day: "Today 9:41",
    /// "Yesterday 18:02", "Monday 9:41", "Nov 7, 9:41".
    Time {
        at: f64,
        /// "Today 9:41", on the device's clock as `SetClock` says.
        label: String,
    },
    /// A member of a group chat answers from here: its face and name above what it says.
    Member {
        bot_id: String,
        name: String,
        drawing: crate::bots::FaceDrawing,
        /// The colour token its face is drawn in, as `bot-blue`.
        color: &'static str,
        /// It works now and nothing of its turn shows yet: the line says so beside its name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        working: bool,
        /// It had nothing to add: the line, all that shows of its turn, says so beside its name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
    },
    /// A message the server sent the agent by itself, as a line across the transcript that opens
    /// onto what the agent read: "Server restarted". `opens_screen` when it is of the server's screen.
    ServerNote { label: String, icon: &'static str, tone: NoteTone, opens_screen: bool, open: bool },
    /// The button at the top of an open note of the server's screen, which shows the screen.
    ShowScreen,
    /// An agent the thread's agent started, or what it was told of one, which opens from the row.
    Agent {
        #[serde(flatten)]
        agent: AgentRow,
    },
    /// Agents started one after the other, as one row that opens into a card of them.
    Agents {
        /// "3 agents".
        title: String,
        /// "2 working", "1 done": how many are in each state, each drawn in its state's colour.
        summary: Vec<StateCount>,
        /// The first few, whose avatars stand side by side.
        avatars: Vec<Avatar>,
        /// How many more there are.
        more: usize,
        /// When the first started, while some work.
        #[serde(skip_serializing_if = "Option::is_none")]
        started_at: Option<f64>,
        /// From the first one's start to the last one's end, once all have ended.
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        open: bool,
    },
    /// The thread went on on another server, at its end, or came from one, above what it did
    /// since. The row opens it there.
    Moved {
        #[serde(flatten)]
        moved: Moved,
    },
    /// Turns the client doesn't have yet between those above and below it, which `load_gap` fetches
    /// while the row shows. The row's item is the first below it, and its id changes as it shrinks.
    Gap,
    /// A message that waits to be given to the agent. The row's item is the message.
    Queued {
        text: String,
        skills: Vec<SkillChip>,
        attachments: Vec<Attached>,
        /// How it waits: queued or held, or until the turn ends as it switches the model.
        status: &'static str,
        /// The model it switches the thread to, shown above it.
        #[serde(skip_serializing_if = "Option::is_none")]
        switches_to: Option<HandoffLabel>,
        /// What the button that gives it to the agent now says. None while the turn has to end
        /// first, which another model can't join.
        #[serde(skip_serializing_if = "Option::is_none")]
        sends: Option<&'static str>,
        /// In a chat it is right under another message of the user's, and keeps a run's gap above it.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        after_own: bool,
    },
}

/// An agent as its row shows it: its avatar, its title and word, what it does or said, and what
/// it runs on.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct AgentRow {
    pub title: String,
    /// The part it was started for: "Explore", "reviewer".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub state: AgentState,
    /// "Working", "Needs approval", "Finished".
    pub label: String,
    /// The label is shown beside the title, as what the user is to look at.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flagged: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Whose logo it shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    /// The model's short name and the account, when they are known: "Opus 5.5 · work".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub runs_on: String,
    /// It runs through the account's gateway, which the gateway's symbol after the model says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gateway: bool,
    /// It is pinned to the gateway's account it names, which a pin after the gateway's symbol says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub started_at: f64,
    /// How long it worked, once it has ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// When the thread's agent was told, for what it was told.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// The thread it works in, which the row opens. Without one, the row opens what it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// It has a thread or something it did to open. A call that failed before an agent started has
    /// neither.
    pub opens: bool,
    /// The other server `thread` is on, by id, and its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Where it is in the card of an open group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardPlace>,
    /// The bot it heard from, whose face it shows in place of the agent's logo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<ChipMember>,
}

impl AgentRow {
    fn new(view: AgentView, at: Option<f64>) -> Self {
        let runs_on = [view.model.clone(), view.account.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        Self {
            title: view.title,
            role: view.kind,
            state: view.state,
            label: view.label,
            flagged: view.state.flagged() || at.is_some(),
            detail: view.detail,
            agent: view.agent,
            runs_on,
            gateway: view.gateway,
            pinned: view.pinned,
            started_at: view.started_at,
            duration_ms: view.duration_ms,
            at,
            opens: view.thread_id.is_some(),
            thread: view.thread_id,
            server_id: view.server_id,
            server: view.server,
            card: None,
            bot: view.bot,
        }
    }

    /// When it ended, as far as that is known.
    fn ended_at(&self) -> Option<f64> {
        self.duration_ms.map(|duration| self.started_at + duration as f64 / 1000.0)
    }
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum CardPlace {
    First,
    Middle,
    Last,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct StateCount {
    pub text: String,
    pub state: AgentState,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub struct Avatar {
    pub agent: Option<Agent>,
    pub state: AgentState,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct HandoffLabel {
    pub agent: Agent,
    /// The model's short name, "Opus 5.5", or else its id, or else the agent's name.
    pub label: String,
    /// The account's name, when its agent has more than one.
    pub account: Option<String>,
    /// The account runs through the gateway, which its symbol after the label says.
    pub gateway: bool,
    /// The account is pinned to one of the gateway's, which a pin after the gateway's symbol says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

/// Where a moved thread went on, or came from, which opens it there.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Moved {
    /// "Moved to workshop", "Moved from studio".
    pub label: String,
    /// It went on on the other server; else it came from there.
    pub to: bool,
    pub server_id: String,
    pub server: String,
    pub thread_id: String,
}

impl Moved {
    pub fn new(to: bool, at: &ThreadAt, server: String) -> Self {
        Self {
            label: format!("Moved {} {server}", if to { "to" } else { "from" }),
            to,
            server_id: at.server.clone(),
            server,
            thread_id: at.thread_id.clone(),
        }
    }

    /// Where the thread went on, or else where it came from.
    pub fn of(thread: &Thread, server_name: impl Fn(&str) -> String) -> Option<Self> {
        match (&thread.moved_to, &thread.moved_from) {
            (Some(at), _) => Some(Self::new(true, at, server_name(&at.server))),
            (None, Some(at)) => Some(Self::new(false, at, server_name(&at.server))),
            (None, None) => None,
        }
    }
}

/// Where a thread goes that its agent moves to another server and isn't there yet.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MovingTo {
    /// "Moving to workshop once this turn ends", "Moving to workshop".
    pub label: String,
    /// It is on its way, and takes no messages. Else it waits for the turn to end.
    pub under_way: bool,
    pub server_id: String,
    pub server: String,
}

impl MovingTo {
    pub fn of(thread: &Thread, server_name: impl Fn(&str) -> String) -> Option<Self> {
        let Moving { to, under_way } = thread.moving.clone()?;
        let server = server_name(&to);
        let label = match under_way {
            true => format!("Moving to {server}"),
            false => format!("Moving to {server} once this turn ends"),
        };
        Some(Self { label, under_way, server_id: to, server })
    }
}

/// The servers a transcript names, and where its thread went on or came from.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Places {
    /// The thread's own server, by id.
    pub server_id: String,
    /// The account's servers' names, by id.
    pub names: HashMap<String, String>,
    pub moved_to: Option<Moved>,
    /// Where it came from, and when: its rows from then on follow the row that says so.
    pub moved_from: Option<(Moved, f64)>,
    /// The models the servers run, which name the chips of the models the messages name.
    pub models: Vec<KnownModel>,
    /// The account's servers, which name the chips of the servers the messages name.
    pub servers: Vec<KnownServer>,
    /// The account's bots, which name the chips of the bots the messages name.
    pub bots: Vec<KnownBot>,
}

impl Places {
    pub fn of(server_id: &str, thread: Option<&Thread>, names: HashMap<String, String>) -> Self {
        let name = |at: &ThreadAt| names.get(&at.server).cloned().unwrap_or_else(|| OTHER_SERVER.to_string());
        let moved_to = thread.and_then(|thread| thread.moved_to.as_ref());
        let moved_from = thread.and_then(|thread| Some((thread.moved_from.as_ref()?, thread.created_at)));
        Self {
            server_id: server_id.to_string(),
            moved_to: moved_to.map(|at| Moved::new(true, at, name(at))),
            moved_from: moved_from.map(|(at, since)| (Moved::new(false, at, name(at)), since)),
            names,
            models: Vec::new(),
            servers: Vec::new(),
            bots: Vec::new(),
        }
    }

    pub fn name(&self, server_id: &str) -> String {
        self.names.get(server_id).cloned().unwrap_or_else(|| OTHER_SERVER.to_string())
    }
}

/// What a server the client doesn't know is called.
pub const OTHER_SERVER: &str = "another server";

/// What allowing a link's or a move's ask does, for the card that answers it.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskCard {
    /// The agent asks the user to let its server command another.
    Link {
        from: String,
        from_name: String,
        to: String,
        to_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The ways to link them, both ways first, each answered with its `direction`.
        choices: Vec<LinkChoice>,
    },
    /// The agent asks the user to move its thread to another server.
    Move {
        from: String,
        from_name: String,
        to: String,
        to_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The servers aren't linked yet; allowing links them both ways first, as this says.
        #[serde(skip_serializing_if = "Option::is_none")]
        links_first: Option<String>,
    },
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct LinkChoice {
    /// What `AnswerLink` takes: `"both"` or `"one_way"`.
    pub direction: &'static str,
    /// "studio ⇄ workshop".
    pub label: String,
    /// "Each controls the other".
    pub detail: String,
}

impl AskCard {
    fn of(approval: &Approval, input: &Value, places: &Places) -> Option<Self> {
        let reason = input["reason"].as_str().map(str::trim).filter(|reason| !reason.is_empty()).map(str::to_string);
        match approval.tool_name.as_str() {
            LINK_ASK_TOOL => {
                let ask: LinkAsk = serde_json::from_value(input.clone()).ok()?;
                let (from_name, to_name) = (places.name(&ask.from), places.name(&ask.to));
                let choices = vec![
                    LinkChoice {
                        direction: BOTH_WAYS,
                        label: "Both Ways".to_string(),
                        detail: "Each controls the other".to_string(),
                    },
                    LinkChoice {
                        direction: ONE_WAY,
                        label: "One Way".to_string(),
                        detail: format!("Only {from_name} controls {to_name}"),
                    },
                ];
                Some(Self::Link { from: ask.from, from_name, to: ask.to, to_name, reason, choices })
            }
            MOVE_ASK_TOOL => {
                let ask: MoveAsk = serde_json::from_value(input.clone()).ok()?;
                let (from_name, to_name) = (places.name(&places.server_id), places.name(&ask.to));
                let links_first =
                    (!ask.linked).then(|| format!("{from_name} and {to_name} will be connected both ways first."));
                let from = places.server_id.clone();
                Some(Self::Move { from, from_name, to: ask.to, to_name, reason, links_first })
            }
            _ => None,
        }
    }

    /// The card's title, and what its buttons say.
    fn words(&self) -> (String, &'static str, &'static str) {
        match self {
            Self::Link { from_name, to_name, .. } => (format!("Link {from_name} to {to_name}"), "Link", "Refuse"),
            Self::Move { to_name, .. } => (format!("Move to {to_name}"), "Move", "Keep Here"),
        }
    }

    fn reason(&self) -> Option<&str> {
        match self {
            Self::Link { reason, .. } | Self::Move { reason, .. } => reason.as_deref(),
        }
    }
}

/// The name servers give their Gateway account, which a handoff written before `HandoffEnd.gateway`
/// kept as its account's.
const GATEWAY_ACCOUNT: &str = "Gateway";

impl HandoffLabel {
    pub fn new(end: &HandoffEnd) -> Self {
        let before_gateway_mark = !end.gateway && end.account.as_deref() == Some(GATEWAY_ACCOUNT);
        let account = end.account.clone().filter(|_| !before_gateway_mark);
        Self {
            agent: end.agent,
            label: labels::handoff(end),
            account,
            gateway: end.gateway || before_gateway_mark,
            pinned: end.pinned,
        }
    }
}

/// The names, by model id, of the `listed` models that have a shorter one, and of the `running`
/// ones that aren't listed.
pub fn short_model_names<'a>(
    listed: impl Iterator<Item = &'a ModelInfo>,
    running: impl Iterator<Item = &'a String>,
) -> HashMap<String, String> {
    let listed: Vec<_> = listed.collect();
    let mut names: HashMap<String, String> =
        listed.iter().filter_map(|model| Some((model.id.clone(), short_model_name(&model.name)?))).collect();
    let running: HashSet<&String> = running.collect();
    for id in running.into_iter().filter(|id| !listed.iter().any(|model| models::is_named(model, id))) {
        let name = models::name(id);
        names.insert(id.clone(), short_model_name(&name).unwrap_or(name));
    }
    names
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum After {
    Prose,
    Table,
    Code,
    Media,
    /// A tool call, thinking, an agent it started, or the row that stands for several of them.
    Work,
}

impl After {
    fn row(kind: &RowKind) -> Option<Self> {
        match kind {
            RowKind::Prose { prose, .. } => Some(match prose.paras.last().map(|para| &para.kind) {
                Some(ParaKind::Cell { .. }) => Self::Table,
                Some(ParaKind::Pre { .. }) => Self::Code,
                _ => Self::Prose,
            }),
            RowKind::Code { .. } => Some(Self::Code),
            RowKind::Media { .. } | RowKind::File { .. } | RowKind::Ui { .. } => Some(Self::Media),
            RowKind::Tool { .. }
            | RowKind::Thinking { .. }
            | RowKind::Group { .. }
            | RowKind::Fold { .. }
            | RowKind::FoldEnd
            | RowKind::Agent { .. }
            | RowKind::Agents { .. } => Some(Self::Work),
            _ => None,
        }
    }
}

/// A file a turn changed, or a folder with such files in it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ChangeEntry {
    /// What opens and closes a folder, through `Transcript::toggle`.
    pub id: String,
    /// A folder with nothing else in it is named together with the one inside it: `src/render`.
    pub name: String,
    pub path: String,
    pub depth: usize,
    pub folder: bool,
    pub open: bool,
    /// How a file changed.
    pub change: Option<Change>,
    /// The lines added and removed in the file, or in all the files of the folder.
    pub added: u32,
    pub removed: u32,
}

/// A tool call, worded for a person.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Tool {
    pub name: String,
    pub icon: &'static str,
    /// What it does or did: "Ran", "Reading".
    pub verb: String,
    /// What it acts on: the command, the file, the search.
    pub target: String,
    pub status: ToolStatus,
    /// What it was given and what came back, shown when the row is opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ToolPart>,
    /// When it started, while it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<f64>,
    /// The questions it asked the user, each with its answer. Its verb is then the questions and
    /// its target the answers, or "Skipped".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<Answered>,
    /// The images its result showed the agent, shown when the row is opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ToolImage>,
    /// The parts are only their start: the client has `load_tool_call` fetch the rest
    /// when the row opens.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// An image a tool call showed its agent, drawn as a reply's image is. The client asks the core
/// for the file `media` names.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ToolImage {
    pub media: String,
    pub name: String,
    /// In pixels: the row has its size before the file is there.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: u64,
}

impl ToolImage {
    fn new(media: &Media) -> Self {
        Self {
            media: media.id.clone(),
            name: file_name(&media.src).to_string(),
            width: shown_size(media).map(|size| size.0),
            height: shown_size(media).map(|size| size.1),
            size: media.size,
        }
    }
}

/// How large an SVG is drawn at least, on its longer side: it is sharp at any size, and an icon
/// drawn at its own 24 points is too small to make out.
const SVG_SMALLEST_SIDE: u32 = 64;

/// The image's size in pixels as it is shown: an SVG's enlarged to `SVG_SMALLEST_SIDE`.
fn shown_size(media: &Media) -> Option<(u32, u32)> {
    let (width, height) = (media.width?, media.height?);
    let longer = width.max(height);
    if !media.id.to_ascii_lowercase().ends_with(".svg") || longer == 0 || longer >= SVG_SMALLEST_SIDE {
        return Some((width, height));
    }
    let scale = |side: u32| ((side * SVG_SMALLEST_SIDE) as f64 / longer as f64).round().max(1.0) as u32;
    Some((scale(width), scale(height)))
}

/// A question the agent asked the user, with their answer: `None` until they give one, or when
/// they skipped it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Answered {
    pub question: String,
    pub answer: Option<String>,
}

/// A tool call the turn waits with until the user has answered it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Waiting {
    pub id: String,
    pub ask: Ask,
    pub icon: &'static str,
    /// What is asked for: the tool, or what to do with a plan.
    pub title: String,
    /// What the tool acts on: the whole command, the file.
    pub target: String,
    /// The target's highlighting, when it is a command.
    pub spans: Spans,
    /// What the buttons that allow and refuse it say.
    pub allow: &'static str,
    pub refuse: &'static str,
    /// The questions the agent asks with it; allowing it takes an answer to each.
    pub questions: Vec<Question>,
    /// Set for an ask to link servers or to move the thread, which `AnswerLink` and `AnswerMove`
    /// answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<AskCard>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Question {
    /// A word or two that says what it is about.
    pub header: String,
    pub text: String,
    pub options: Vec<Choice>,
    /// More than one option can be chosen.
    pub multiple: bool,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Choice {
    pub label: String,
    pub detail: String,
    /// The agent suggests it, which it says with "(Recommended)" after its label.
    pub recommended: bool,
}

impl Choice {
    fn new(label: &str, detail: &str) -> Self {
        let trimmed = label.trim_end();
        let stripped = trimmed.len() >= RECOMMENDED.len()
            && trimmed.is_char_boundary(trimmed.len() - RECOMMENDED.len())
            && trimmed[trimmed.len() - RECOMMENDED.len()..].eq_ignore_ascii_case(RECOMMENDED);
        let label = if stripped { trimmed[..trimmed.len() - RECOMMENDED.len()].trim_end() } else { label };
        Self { label: label.to_string(), detail: detail.to_string(), recommended: stripped }
    }
}

const RECOMMENDED: &str = "(recommended)";

/// How many items apart two upserted together are shown in splices of their own.
const APART: usize = 20;

pub struct Splice {
    pub start: usize,
    pub remove: usize,
    pub rows: Vec<Row>,
}

#[derive(Default)]
pub struct Transcript {
    cwd: String,
    items: Vec<Item>,
    /// The rows of each item on its own, in step with `items`.
    rendered: Vec<Vec<Row>>,
    /// The rows as they are shown: tool calls grouped and finished turns folded.
    rows: Vec<Row>,
    /// The groups and folds that are open, by row id.
    opened: HashSet<String>,
    /// Highlighters for the code blocks of items that are still streaming, by row id, and for
    /// code inside prose, by row id and paragraph.
    streaming: HashMap<String, Incremental>,
    /// The messages that wait for the agent; their rows come after everything else.
    queued: Vec<Queued>,
    /// Nothing more is coming, as in the transcript of an agent that has ended.
    settled: bool,
    /// The rows that say what each turn changed are left out, though the turns still have them.
    changes_hidden: bool,
    /// What the working line says while the thread's turn runs. None while its server is out of reach.
    live: Option<Live>,
    /// The fold that stood for a chat's running turn when its rows were last worked out.
    live_fold: Option<String>,
    /// Its server is out of reach, so what still runs shows no clock: no one knows how long it has.
    frozen: bool,
    /// The agents the thread's agent started, as they are now.
    agents: Started,
    places: Places,
    /// Each patch's program, by its row: the program it was merged over, the patch, and the two
    /// merged.
    merged: HashMap<String, (String, String, String)>,
    /// The ranges of `seq` between the loaded items that the client doesn't have.
    gaps: Vec<Range<u64>>,
    /// Items were placed that the rows don't show yet.
    unshown: bool,
    /// The row last brought into sight, which a fold the rest of its turn makes as it loads
    /// doesn't hide, until the user opens or closes something.
    in_sight: Option<String>,
    /// In a chat, when a message sent from then on gets the time above it; see `time_after`.
    time_after: Option<f64>,
}

/// The agents a thread's agent started, as they are now, and whether it is a chat.
#[derive(Default)]
struct Started {
    /// By the thread each works in.
    views: HashMap<String, AgentView>,
    /// How those threads are doing, by their ids.
    threads: HashMap<String, ThreadState>,
    /// A bot's chat, with no members, or a group chat's, with its members.
    chat: Option<Vec<MemberView>>,
    /// In a group chat, the member whose turn runs now, by its bot's id.
    speaking: Option<String>,
}

impl Started {
    fn members(&self) -> &[MemberView] {
        self.chat.as_deref().unwrap_or_default()
    }
}

/// Code that came without highlighting: a code row, or the code paragraph `para` of a prose row.
pub struct Uncoloured {
    pub row_id: String,
    pub para: Option<usize>,
    pub language: String,
    pub code: String,
}

impl Transcript {
    pub fn new(cwd: &str) -> Self {
        Self { cwd: cwd.to_string(), ..Self::default() }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// In a chat, when a message sent from then on gets the time above it, as the rows will have it
    /// once its server has it: an hour after the last message or at the start of the next day,
    /// whichever comes first, and 0 before the chat's first message. `None` outside a chat. The
    /// client puts the time above the message it shows on its way, so that nothing moves when the
    /// message arrives.
    pub fn time_after(&self) -> Option<f64> {
        self.time_after
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().rfind(|item| item.id == id)
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Opens the fold a row is hidden in, so that the row shows, and keeps it showing.
    pub fn show_row(&mut self, row_id: &str) -> Option<Splice> {
        self.in_sight = Some(row_id.to_string());
        let fold = self.fold_hiding(self.rows.iter(), row_id)?;
        self.opened.insert(fold);
        self.show()
    }

    /// The closed fold of its part of a turn that the row is hidden in among `rows`.
    fn fold_hiding<'r>(&self, rows: impl Iterator<Item = &'r Row>, row_id: &str) -> Option<String> {
        let item = &self.rendered.iter().flatten().find(|row| row.id == row_id)?.item;
        let at = self.items.iter().position(|loaded| &loaded.id == item)?;
        let fold = format!("{}/fold", self.items.get(work_start(&self.items, &self.gaps, at))?.id);
        let mut hiding = None;
        for row in rows {
            if row.id == row_id {
                return None;
            }
            if row.id == fold && matches!(row.kind, RowKind::Fold { open: false, .. }) {
                hiding = Some(fold.clone());
            }
        }
        hiding
    }

    /// A running turn's fold goes by the work it has done since the last message to it, so it
    /// takes another name with each message, under which it stays open.
    fn carry_live_fold(&mut self) {
        let chat = self.agents.chat.is_some();
        let fold = live_turn(&self.items, &self.gaps, self.settled)
            .filter(|_| chat && self.live.is_some())
            .map(|turn| live_fold_id(&self.items, turn.part));
        if let Some(fold) = &fold
            && let Some(before) = self.live_fold.as_ref().filter(|before| *before != fold)
            && self.opened.remove(before)
        {
            self.opened.insert(fold.clone());
        }
        self.live_fold = fold;
    }

    /// Opens the fold that what was placed made around the row last brought into sight, for as
    /// long as that row is loaded.
    fn keep_in_sight(&mut self) {
        let Some(row_id) = self.in_sight.clone() else { return };
        if !self.rendered.iter().flatten().any(|row| row.id == row_id) {
            self.in_sight = None;
            return;
        }
        let fold = {
            let chat = self.agents.chat.is_some();
            let shown =
                present(&self.items, &self.rendered, &self.opened, &self.gaps, self.settled, chat, self.live.as_ref());
            self.fold_hiding(shown.iter().map(|row| row.as_ref()), &row_id)
        };
        if let Some(fold) = fold {
            self.opened.insert(fold);
        }
    }

    /// An empty transcript for something else that happened in the same folder.
    pub fn beside(&self) -> Self {
        let places = Places { moved_to: None, moved_from: None, ..self.places.clone() };
        Self { changes_hidden: self.changes_hidden, places, ..Self::new(&self.cwd) }
    }

    /// Lets go of every item.
    pub fn clear(&mut self) {
        *self = Self { places: self.places.clone(), ..self.beside() };
    }

    pub fn places(&self) -> &Places {
        &self.places
    }

    /// Takes the servers the rows name, and where the thread went on or came from.
    pub fn set_places(&mut self, places: Places) -> Option<Splice> {
        if places == self.places {
            return None;
        }
        self.places = places;
        self.show()
    }

    /// Takes the thread's folder once it is known, as a thread opened before its server listed it
    /// had none, and draws its paths again.
    pub fn set_cwd(&mut self, cwd: &str) -> Option<Splice> {
        if cwd.is_empty() || cwd == self.cwd {
            return None;
        }
        self.cwd = cwd.to_string();
        self.rendered = self.items.iter().map(|item| render(item, &self.cwd, &self.agents, None)).collect();
        self.show()
    }

    pub fn changes_hidden(&self) -> bool {
        self.changes_hidden
    }

    pub fn hide_changes(&mut self, hidden: bool) -> Option<Splice> {
        self.changes_hidden = hidden;
        self.show()
    }

    pub fn freeze(&mut self, frozen: bool) -> Option<Splice> {
        if self.frozen == frozen {
            return None;
        }
        self.frozen = frozen;
        self.show()
    }

    pub fn waiting(&self, approval: &Approval) -> Waiting {
        let call = ToolCall {
            id: approval.id.clone(),
            name: approval.tool_name.clone(),
            input: approval.input.clone(),
            output: None,
            status: ToolStatus::Running,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        let mut tool = describe(&call, &self.cwd, 0.0);
        let ask = approval.ask();
        let input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
        let card = AskCard::of(approval, &input, &self.places);
        let (title, target, spans, allow, refuse) = match (ask, &card) {
            (_, Some(card)) => {
                let (title, allow, refuse) = card.words();
                (title, card.reason().unwrap_or_default().to_string(), Spans::default(), allow, refuse)
            }
            (ask, None) => match ask {
                Ask::Plan => {
                    ("The plan is ready".to_string(), String::new(), Spans::default(), "Implement", "Keep planning")
                }
                Ask::Question => ("Question".to_string(), String::new(), Spans::default(), "Answer", "Skip"),
                Ask::Approval if runs_a_command(&tool) => {
                    let command = tool.parts.swap_remove(0);
                    let spans = highlight::highlight(&command.language, &command.text);
                    (tool.name, command.text, spans, "Allow", "Refuse")
                }
                _ => {
                    let all = match approval.tool_name.as_str() {
                        "Edit" => changed_files(&input, &self.cwd),
                        "Permissions" => permissions(&input),
                        _ => None,
                    };
                    let target = all.unwrap_or(tool.target);
                    (tool.name, target, Spans::default(), "Allow", "Refuse")
                }
            },
        };
        Waiting {
            id: approval.id.clone(),
            ask,
            icon: tool.icon,
            title,
            target,
            spans,
            allow,
            refuse,
            questions: questions(&input),
            card,
        }
    }

    /// Fills an empty transcript with stored items, in order.
    pub fn load(&mut self, items: Vec<Item>) {
        self.rendered = items.iter().map(|item| render(item, &self.cwd, &self.agents, None)).collect();
        self.items = items;
        self.show();
    }

    /// Where the first loaded item stands in the thread.
    pub fn first_seq(&self) -> Option<u64> {
        self.items.first().map(|item| item.seq)
    }

    /// Lets go of the turns before the one that has the first of the last `keep_rows` rows.
    pub fn trim(&mut self, keep_rows: usize) -> Option<Splice> {
        let kept = &self.rows.get(self.rows.len().checked_sub(keep_rows)?)?.item;
        let index = self.items.iter().position(|item| &item.id == kept)?;
        let is_turn_end = |item: &Item| matches!(item.kind, ItemKind::TurnEnd { .. });
        let cut = (1..=index).rev().find(|&index| is_turn_end(&self.items[index - 1]))?;
        self.items.drain(..cut);
        self.rendered.drain(..cut);
        self.show()
    }

    /// Where the last loaded item stands in the thread.
    pub fn last_seq(&self) -> Option<u64> {
        self.items.last().map(|item| item.seq)
    }

    pub fn gaps(&self) -> &[Range<u64>] {
        &self.gaps
    }

    /// Takes the ranges between the loaded items that the client doesn't have, each shown as a row.
    /// Shows the gaps, and the items placed since the rows were last shown.
    pub fn set_gaps(&mut self, gaps: Vec<Range<u64>>) -> Option<Splice> {
        if gaps == self.gaps && !self.unshown {
            return None;
        }
        self.gaps = gaps;
        self.show()
    }

    /// Puts the items among the loaded ones by their place in the thread, in place of those with
    /// the same ids.
    pub fn insert(&mut self, items: Vec<Item>) -> Option<Splice> {
        self.place(items);
        self.show()
    }

    /// Places the items as `insert` does, without showing them yet: the gaps they leave are set
    /// first, so that the rows are made once, around the gaps they have.
    pub fn place(&mut self, items: Vec<Item>) {
        self.unshown = true;
        let loaded: HashMap<String, usize> =
            self.items.iter().enumerate().map(|(index, item)| (item.id.clone(), index)).collect();
        let mut added: Vec<(Item, Vec<Row>)> = Vec::new();
        for item in items {
            let rows = render(&item, &self.cwd, &self.agents, None);
            match loaded.get(&item.id) {
                Some(&index) => {
                    self.items[index] = item;
                    self.rendered[index] = rows;
                }
                None => added.push((item, rows)),
            }
        }
        if !added.is_empty() {
            let items = std::mem::take(&mut self.items).into_iter().zip(std::mem::take(&mut self.rendered));
            let mut merged: Vec<(Item, Vec<Row>)> = items.chain(added).collect();
            merged.sort_by_key(|(item, _)| item.seq);
            (self.items, self.rendered) = merged.into_iter().unzip();
        }
    }

    /// A fold opened on a turn whose start wasn't loaded stays open once more of the turn comes
    /// in front of it, and so names the turn's work from its new first item.
    fn carry_folds(&mut self) {
        let moved: Vec<(String, String)> = self
            .opened
            .iter()
            .filter_map(|id| {
                let item_id = id.strip_suffix("/fold")?;
                let at = self.items.iter().position(|item| item.id == item_id)?;
                let start = work_start(&self.items, &self.gaps, at);
                (start != at).then(|| (id.clone(), format!("{}/fold", self.items[start].id)))
            })
            .collect();
        for (from, to) in moved {
            self.opened.remove(&from);
            self.opened.insert(to);
        }
    }

    /// Lets go of the items before the one at `seq`.
    pub fn drop_before(&mut self, seq: u64) -> Option<Splice> {
        let cut = self.items.partition_point(|item| item.seq < seq);
        if cut == 0 {
            return None;
        }
        self.items.drain(..cut);
        self.rendered.drain(..cut);
        self.show()
    }

    /// Puts earlier items in front of the ones already loaded.
    pub fn prepend(&mut self, items: Vec<Item>) -> Option<Splice> {
        let rendered: Vec<Vec<Row>> = items.iter().map(|item| render(item, &self.cwd, &self.agents, None)).collect();
        self.rendered.splice(0..0, rendered);
        self.items.splice(0..0, items);
        self.unshown = true;
        self.show()
    }

    /// Adds the item or replaces the one with its id. `live` items are highlighted as they grow.
    /// A queued message that joins the transcript leaves the queue in the same splice.
    pub fn upsert(&mut self, item: Item, live: bool) -> Option<Splice> {
        self.put(item, live);
        self.show()
    }

    /// Upserts the items, and works out the rows to show once for those that lie close together,
    /// so that the rows between items far apart aren't sent again.
    pub fn upsert_all(&mut self, items: Vec<Item>, live: bool) -> Vec<Splice> {
        if items.is_empty() {
            return Vec::new();
        }
        let mut splices = Vec::new();
        let mut last: Option<usize> = None;
        for item in items {
            let at = self.place_of(&item);
            let index = at.unwrap_or_else(|index| index);
            if last.is_some_and(|last| last.abs_diff(index) > APART) {
                splices.extend(self.show());
            }
            self.put_at(at, item, live);
            last = Some(index);
        }
        splices.extend(self.show());
        splices
    }

    fn put(&mut self, item: Item, live: bool) {
        let at = self.place_of(&item);
        self.put_at(at, item, live);
    }

    /// The index of the item with the same id, or else where the item goes.
    fn place_of(&self, item: &Item) -> Result<usize, usize> {
        let same = self.items.iter().rposition(|existing| existing.id == item.id);
        same.ok_or_else(|| self.items.partition_point(|existing| existing.seq <= item.seq))
    }

    fn put_at(&mut self, at: Result<usize, usize>, item: Item, live: bool) {
        self.queued.retain(|queued| queued.id != item.id);
        // A turn that ends folds its work, which may hide the row in sight.
        self.unshown |= matches!(item.kind, ItemKind::TurnEnd { .. });
        let index = match at {
            Ok(index) => {
                self.items[index] = item;
                index
            }
            Err(index) => {
                self.items.insert(index, item);
                self.rendered.insert(index, Vec::new());
                index
            }
        };
        self.render_at(index, live);
    }

    /// Appends streamed text to an assistant item. The rows are rendered by `refresh`.
    pub fn append_text(&mut self, id: &str, text: &str, rev: u64) -> bool {
        let Some(item) = self.items.iter_mut().rfind(|item| item.id == id) else { return false };
        let ItemKind::Assistant { text: current } = &mut item.kind else { return false };
        current.push_str(text);
        item.rev = rev;
        true
    }

    /// Renders the item again after its text grew.
    pub fn refresh(&mut self, id: &str) -> Option<Splice> {
        let index = self.items.iter().rposition(|item| item.id == id)?;
        self.rerender(index, true)
    }

    /// Says whether more is coming. The last tool calls of a transcript that has ended are
    /// summed up like the ones before them.
    pub fn set_settled(&mut self, settled: bool) -> Option<Splice> {
        self.settled = settled;
        self.show()
    }

    #[cfg(test)]
    fn set_queued(&mut self, queued: Vec<Queued>) -> Option<Splice> {
        self.queued = queued;
        self.show()
    }

    /// Takes what the agent does now: the messages that wait for it, and its running turn, which
    /// a chat's fold stands for.
    pub fn set_activity(&mut self, activity: &Activity, out_of_reach: bool) -> Option<Splice> {
        self.queued = activity.queued.clone();
        self.live = (activity.running && !out_of_reach).then(|| Live::of(activity));
        self.show()
    }

    /// Takes the agents the thread's tool calls started and the states of the threads they work
    /// in, as they are now. The notice of one that has worked since shows it as it is now.
    pub fn set_agents(&mut self, started: &[Item], threads: &HashMap<String, ThreadState>) -> Option<Splice> {
        let views = started.iter().filter_map(|item| agents::view(item, threads));
        self.agents = Started {
            views: views.filter_map(|view| Some((view.thread_id.clone()?, view))).collect(),
            threads: threads.clone(),
            chat: self.agents.chat.take(),
            speaking: self.agents.speaking.take(),
        };
        for (item, rendered) in self.items.iter().zip(&mut self.rendered) {
            if matches!(item.kind, ItemKind::Notice { .. }) || starts_agent(item) {
                *rendered = render(item, &self.cwd, &self.agents, None);
            }
        }
        self.show()
    }

    /// Writes its times again, as the clock they are written on changed.
    pub fn retime(&mut self) -> Option<Splice> {
        self.show()
    }

    /// Makes the transcript a chat's, whose replies are bubbles: a bot's with no `members`, a group
    /// chat's with its members, whose @mentions are chips. None is a thread's.
    pub fn set_chat(&mut self, chat: Option<Vec<MemberView>>) -> Option<Splice> {
        if chat == self.agents.chat {
            return None;
        }
        self.agents.chat = chat;
        for (item, rendered) in self.items.iter().zip(&mut self.rendered) {
            if matches!(item.kind, ItemKind::User { .. } | ItemKind::Assistant { .. }) {
                *rendered = render(item, &self.cwd, &self.agents, None);
            }
        }
        self.show()
    }

    /// Takes the member of the group chat whose turn runs now, whose line stays while nothing of
    /// its turn shows yet.
    pub fn set_speaking(&mut self, speaking: Option<String>) -> Option<Splice> {
        if speaking == self.agents.speaking {
            return None;
        }
        self.agents.speaking = speaking;
        self.show()
    }

    /// Opens or closes a group, a fold, or a folder of changed files.
    pub fn toggle(&mut self, row_id: &str) -> Option<Splice> {
        self.in_sight = None;
        if !self.opened.remove(row_id) {
            self.opened.insert(row_id.to_string());
        }
        self.show()
    }

    fn rerender(&mut self, index: usize, live: bool) -> Option<Splice> {
        self.render_at(index, live);
        self.show()
    }

    fn render_at(&mut self, index: usize, live: bool) {
        let streaming = live.then_some(&mut self.streaming);
        self.rendered[index] = render(&self.items[index], &self.cwd, &self.agents, streaming);
    }

    /// Works out the rows to show and returns how they differ from the ones shown before.
    fn show(&mut self) -> Option<Splice> {
        if std::mem::take(&mut self.unshown) {
            self.carry_folds();
            self.keep_in_sight();
        }
        self.carry_live_fold();
        self.link_programs();
        let chat = self.agents.chat.is_some();
        let mut shown =
            present(&self.items, &self.rendered, &self.opened, &self.gaps, self.settled, chat, self.live.as_ref());
        if self.changes_hidden {
            shown.retain(|row| !matches!(row.kind, RowKind::Changes { .. }));
        }
        put_gaps(&mut shown, &self.items, &self.gaps);
        put_moved_from(&mut shown, &self.items, self.places.moved_from.as_ref());
        shown.extend(queued_rows(&self.queued).into_iter().map(Cow::Owned));
        if let Some(moved) = &self.places.moved_to {
            let item = self.items.last().map(|item| item.id.clone()).unwrap_or_default();
            let kind = RowKind::Moved { moved: moved.clone() };
            shown.push(Cow::Owned(Row {
                id: "moved/to".to_string(),
                item,
                nested: false,
                kind,
                after: None,
                bubble: None,
                under_line: false,
                in_fold: false,
                gap_below: false,
                apart: false,
                under_bubble: false,
                at_name: None,
            }));
        }
        name_servers(&mut shown, &self.places);
        name_mentions(&mut shown, &self.places);
        let speaking = self.agents.speaking.as_deref();
        self.time_after = self.agents.chat.as_ref().map(|members| as_chat(&mut shown, &self.items, members, speaking));
        if self.frozen {
            shown.iter_mut().for_each(stop_clock);
        }
        let same_start = self.rows.iter().zip(&shown).take_while(|(before, after)| *before == after.as_ref()).count();
        if same_start == self.rows.len() && same_start == shown.len() {
            return None;
        }
        let rest = (self.rows.len() - same_start).min(shown.len() - same_start);
        let old_end = self.rows.iter().rev().take(rest);
        let same_end = old_end.zip(shown.iter().rev()).take_while(|(before, after)| *before == after.as_ref()).count();

        let changed = shown[same_start..shown.len() - same_end].iter().map(|row| row.as_ref().clone());
        let splice =
            Splice { start: same_start, remove: self.rows.len() - same_start - same_end, rows: changed.collect() };
        self.rows.splice(same_start..same_start + splice.remove, splice.rows.iter().cloned());
        Some(splice)
    }

    /// Merges each patch over the latest program before it, which it shows in its place. Past a
    /// gap, the latest program may be in the gap, so none is known.
    fn link_programs(&mut self) {
        let mut latest: Option<(String, String)> = None;
        let mut last_seq = None;
        for (item, rows) in self.items.iter().zip(self.rendered.iter_mut()) {
            let after_gap = |last: u64| self.gaps.iter().any(|gap| gap.start < item.seq && gap.end > last + 1);
            if last_seq.is_some_and(after_gap) {
                latest = None;
            }
            last_seq = Some(item.seq);
            for row in rows.iter_mut() {
                let RowKind::Ui { ui } = &mut row.kind else { continue };
                match latest.as_ref().filter(|_| ui.patch) {
                    Some((base, program)) => {
                        let merged = match self.merged.get(&row.id) {
                            Some((before, fence, merged)) if before == program && *fence == ui.fence => merged.clone(),
                            _ => {
                                let merged = motile_openui::merge(program, &ui.fence);
                                self.merged.insert(row.id.clone(), (program.clone(), ui.fence.clone(), merged.clone()));
                                merged
                            }
                        };
                        ui.source = merged;
                        ui.base = Some(base.clone());
                    }
                    None => {
                        ui.source.clone_from(&ui.fence);
                        ui.base = None;
                    }
                }
                latest = Some((row.id.clone(), ui.source.clone()));
            }
        }
    }

    /// Stops keeping highlighters for a finished turn's code blocks. A program whose fence never
    /// closed is complete now.
    pub fn end_streaming(&mut self) -> Option<Splice> {
        self.streaming.clear();
        let growing = |rows: &Vec<Row>| rows.iter().any(|row| matches!(&row.kind, RowKind::Ui { ui } if !ui.complete));
        let indices: Vec<usize> = (0..self.rendered.len()).filter(|&index| growing(&self.rendered[index])).collect();
        for index in indices {
            self.rendered[index] = render(&self.items[index], &self.cwd, &self.agents, None);
        }
        self.show()
    }

    /// The code among `row_ids` that has no highlighting yet.
    pub fn unhighlighted(&self, row_ids: &[String]) -> Vec<Uncoloured> {
        let mut found = Vec::new();
        for row in self.rows.iter().filter(|row| row_ids.contains(&row.id)) {
            match &row.kind {
                RowKind::Code { language, code, spans: None } => found.push(Uncoloured {
                    row_id: row.id.clone(),
                    para: None,
                    language: language.clone(),
                    code: code.clone(),
                }),
                RowKind::Prose { prose } | RowKind::Thinking { prose } => {
                    for (index, para) in prose.paras.iter().enumerate() {
                        let ParaKind::Pre { language, code, spans: None, .. } = &para.kind else { continue };
                        found.push(Uncoloured {
                            row_id: row.id.clone(),
                            para: Some(index),
                            language: language.clone(),
                            code: code.clone(),
                        });
                    }
                }
                RowKind::Tool { tool } => {
                    for (index, part) in tool.parts.iter().enumerate().filter(|(_, part)| part.is_uncoloured()) {
                        found.push(Uncoloured {
                            row_id: row.id.clone(),
                            para: Some(index),
                            language: part.language.clone(),
                            code: part.text.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        found
    }

    /// Stores highlighting that was computed elsewhere. `false` if the code changed meanwhile.
    pub fn set_spans(&mut self, row_id: &str, code: &str, spans: Spans) -> bool {
        let rendered = self.rendered.iter_mut().flatten();
        let mut stored = false;
        for row in rendered.chain(&mut self.rows).filter(|row| row.id == row_id) {
            let RowKind::Code { code: current, spans: slot, .. } = &mut row.kind else { continue };
            if current != code {
                continue;
            }
            *slot = Some(spans.clone());
            stored = true;
        }
        stored
    }

    /// Stores the highlighting of code inside prose or of a tool call's part, and returns the row to
    /// show again.
    pub fn set_para_spans(&mut self, row_id: &str, para: usize, code: &str, spans: Spans) -> Option<Splice> {
        let row = self.rendered.iter_mut().flatten().find(|row| row.id == row_id)?;
        let (current, slot) = match &mut row.kind {
            RowKind::Prose { prose } | RowKind::Thinking { prose } => match &mut prose.paras.get_mut(para)?.kind {
                ParaKind::Pre { code, spans, .. } => (code, spans),
                _ => return None,
            },
            RowKind::Tool { tool } => {
                let part = tool.parts.get_mut(para)?;
                (&mut part.text, &mut part.spans)
            }
            _ => return None,
        };
        if current != code {
            return None;
        }
        *slot = Some(spans);
        self.show()
    }
}

fn attached(paths: &[String], media: &[Media]) -> Vec<Attached> {
    let file = |path: &String| {
        let shown = media.iter().find(|media| &media.src == path);
        Attached {
            name: file_name(path).to_string(),
            media: shown.map(|media| media.id.clone()),
            video: shown.is_some_and(|media| media.video),
            poster: shown.and_then(|media| media.poster.clone()),
            file: shown.is_some_and(|media| media.file),
            size: shown.map_or(0, |media| media.size),
        }
    };
    paths.iter().map(file).collect()
}

/// How a message waits that another model answers.
pub const SWITCHES_AFTER: &str = "Switches when this turn ends";

/// How a message waits that steers the turn as soon as the agent can take it.
pub const STEERS_SOON: &str = "Sends once the agent is ready";

/// How a message waits, and what the button that gives it to the agent now says.
pub fn waits(held: bool, switches: bool, steers: bool) -> (&'static str, Option<&'static str>) {
    match (held, switches) {
        (true, false) => ("Held", Some("Steer")),
        (true, true) => ("Held", Some("Send")),
        (false, true) => (SWITCHES_AFTER, None),
        (false, false) if steers => (STEERS_SOON, None),
        (false, false) => ("Queued", Some("Steer")),
    }
}

/// The queued messages as rows, each saying how it waits.
fn queued_rows(queued: &[Queued]) -> Vec<Row> {
    // What the agent is told of the agents it started shows once it is told.
    let queued = queued.iter().filter(|message| message.notice.is_none());
    let row = |message: &Queued| Row {
        id: format!("queued/{}", message.id),
        item: message.id.clone(),
        nested: false,
        kind: {
            let text = with_side_chats(&message.text, &message.side_chats);
            let skills = message_chips(&text, &message.skills, &message.attachments);
            let (status, sends) = waits(message.held, message.switches_to.is_some(), message.steers);
            RowKind::Queued {
                text,
                skills,
                attachments: attached(&message.attachments, &message.media),
                status,
                switches_to: message.switches_to.as_ref().map(HandoffLabel::new),
                sends,
                after_own: false,
            }
        },
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    };
    queued.map(row).collect()
}

/// The rows to show for the items: each turn's, one turn after the other.
pub fn gap_row_id(gap: &Range<u64>) -> String {
    format!("gap/{}-{}", gap.start, gap.end)
}

/// Puts a row for each gap before the first row below it, when there are rows above it.
/// Puts the row that says where the thread came from above the first row made since it came.
fn put_moved_from(rows: &mut Vec<Cow<'_, Row>>, items: &[Item], moved: Option<&(Moved, f64)>) {
    let Some((moved, at)) = moved else { return };
    let made: HashMap<&str, f64> = items.iter().map(|item| (item.id.as_str(), item.created_at)).collect();
    let index = rows.iter().position(|row| made.get(row.item.as_str()).is_some_and(|made| made >= at));
    let index = index.unwrap_or(rows.len());
    let item = rows.get(index).map(|row| row.item.clone()).unwrap_or_default();
    let kind = RowKind::Moved { moved: moved.clone() };
    rows.insert(
        index,
        Cow::Owned(Row {
            id: "moved/from".to_string(),
            item,
            nested: false,
            kind,
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        }),
    );
}

/// Names the other servers the rows' agents are on.
fn name_servers(rows: &mut [Cow<'_, Row>], places: &Places) {
    for row in rows {
        let named = match &row.kind {
            RowKind::User { sender, .. } => !sender.server_id.is_empty(),
            RowKind::Agent { agent } => agent.server_id.is_some(),
            _ => false,
        };
        if !named {
            continue;
        }
        match &mut row.to_mut().kind {
            RowKind::User { sender, .. } => sender.server = places.name(&sender.server_id),
            RowKind::Agent { agent } => agent.server = agent.server_id.as_deref().map(|id| places.name(id)),
            _ => {}
        }
    }
}

/// Names the models the messages name by the servers' names for them, and the servers and the bots
/// they name.
fn name_mentions(rows: &mut [Cow<'_, Row>], places: &Places) {
    for row in rows {
        let (RowKind::User { skills, .. } | RowKind::Queued { skills, .. }) = &row.kind else { continue };
        let bot = |chip: &SkillChip| chip.member.as_ref().is_some_and(|member| member.written.is_some());
        if !skills.iter().any(|chip| chip.model.is_some() || chip.server.is_some() || bot(chip)) {
            continue;
        }
        let mut named = skills.clone();
        let models = model_mentions::name(&mut named, &places.models);
        let servers = server_mentions::name(&mut named, &places.servers);
        if !(crate::bot_mentions::name(&mut named, &places.bots) || servers || models) {
            continue;
        }
        if let RowKind::User { skills, .. } | RowKind::Queued { skills, .. } = &mut row.to_mut().kind {
            *skills = named;
        }
    }
}

fn put_gaps(rows: &mut Vec<Cow<'_, Row>>, items: &[Item], gaps: &[Range<u64>]) {
    let seqs: HashMap<&str, u64> = items.iter().map(|item| (item.id.as_str(), item.seq)).collect();
    for gap in gaps.iter().rev() {
        let below = rows.iter().position(|row| seqs.get(row.item.as_str()).is_some_and(|seq| *seq >= gap.end));
        let Some(index) = below.filter(|index| *index > 0) else { continue };
        let item = rows[index].item.clone();
        let id = gap_row_id(gap);
        rows.insert(
            index,
            Cow::Owned(Row {
                id,
                item,
                nested: false,
                kind: RowKind::Gap,
                after: None,
                bubble: None,
                under_line: false,
                in_fold: false,
                gap_below: false,
                apart: false,
                under_bubble: false,
                at_name: None,
            }),
        );
    }
}

fn present<'a>(
    items: &'a [Item],
    rendered: &'a [Vec<Row>],
    opened: &HashSet<String>,
    gaps: &[Range<u64>],
    settled: bool,
    chat: bool,
    live: Option<&Live>,
) -> Vec<Cow<'a, Row>> {
    let mut shown = Vec::new();
    let mut start = 0;
    let is_turn_end = |item: &Item| matches!(item.kind, ItemKind::TurnEnd { .. });
    let is_between = stands_between_turns;
    while start < items.len() {
        if is_between(&items[start]) {
            shown.extend(rendered[start].iter().map(Cow::Borrowed));
            start += 1;
            continue;
        }
        // What is loaded on either side of a gap is never one part, as the rest of it isn't there.
        let apart = |index: usize| index > 0 && gap_between(gaps, &items[index - 1], &items[index]);
        let next_turn = (start + 1..items.len()).find(|&index| {
            starts_turn(&items[index]) || is_between(&items[index]) || is_turn_end(&items[index - 1]) || apart(index)
        });
        let end = next_turn.unwrap_or(items.len());
        let went_on = !items[start..end].iter().any(is_turn_end);
        let part = Part {
            took_message: start > 0
                && !is_turn_end(&items[start - 1])
                && !is_between(&items[start - 1])
                && !apart(start),
            last: end == items.len() && !settled,
            // The user said more while the agent worked, and the turn has ended since.
            ended_after: items[end..]
                .first()
                .filter(|next| went_on && !is_between(next) && !apart(end) && items[end..].iter().any(is_turn_end)),
            chat,
        };
        present_turn(&items[start..end], &rendered[start..end], part, opened, &mut shown);
        start = end;
    }
    if let Some((live, turn)) = live.filter(|_| chat).zip(live_turn(items, gaps, settled)) {
        present_live(items, rendered, live, turn, opened, &mut shown);
    }
    join(&mut shown);
    shown
}

/// A turn that hasn't ended: where it starts among the items, and its last part, from the last
/// message it took.
struct LiveTurn {
    start: usize,
    part: usize,
}

/// The turn the items end in the middle of.
fn live_turn(items: &[Item], gaps: &[Range<u64>], settled: bool) -> Option<LiveTurn> {
    let is_apart = |item: &Item| matches!(item.kind, ItemKind::TurnEnd { .. }) || stands_between_turns(item);
    if settled || items.last().is_none_or(is_apart) {
        return None;
    }
    let mut start = items.len() - 1;
    let mut part = None;
    loop {
        if starts_turn(&items[start]) {
            part = part.or(Some(start));
        }
        let takes_part = !matches!(items[start].kind, ItemKind::MemberTurn { .. } | ItemKind::RoutineRun { .. });
        if start == 0
            || !takes_part
            || is_apart(&items[start - 1])
            || gap_between(gaps, &items[start - 1], &items[start])
        {
            return Some(LiveTurn { start, part: part.unwrap_or(start) });
        }
        start -= 1;
    }
}

/// The id the fold of the running turn's last part will have once the turn ends. A part that did
/// nothing yet goes by its message's.
fn live_fold_id(items: &[Item], part: usize) -> String {
    let work = part + usize::from(starts_turn(&items[part]));
    format!("{}/fold", items.get(work).unwrap_or(&items[part]).id)
}

/// Ends the rows with the running turn's fold, once it did anything: a chat's working line, which
/// opens onto all the turn has done so far. What the bot says meanwhile stays above it.
fn present_live<'a>(
    items: &'a [Item],
    rendered: &'a [Vec<Row>],
    live: &Live,
    turn: LiveTurn,
    opened: &HashSet<String>,
    shown: &mut Vec<Cow<'a, Row>>,
) {
    let work: Vec<usize> = (turn.start..items.len()).filter(|&at| is_work(&items[at])).collect();
    let Some(&last) = work.last() else { return };
    let id = live_fold_id(items, turn.part);
    let open = opened.contains(&id);
    let at_call = live.at_call(rendered[last].last().filter(|_| !open && last + 1 == items.len()));
    let kind = RowKind::Fold {
        duration_ms: None,
        stopped: false,
        open,
        at: items[turn.start].created_at,
        live: Some(at_call),
    };
    shown.push(Cow::Owned(fold_row(id, &items[last].id, kind)));
    if open {
        shown.extend(work.iter().flat_map(|&at| &rendered[at]).map(Cow::Borrowed));
    }
}

fn fold_row(id: String, item: &str, kind: RowKind) -> Row {
    Row {
        id,
        item: item.to_string(),
        nested: false,
        kind,
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    }
}

/// Where the work of the part of a turn that has the item at `at` starts, as `present` splits
/// them, among the loaded items up to the gap before it.
fn work_start(items: &[Item], gaps: &[Range<u64>], at: usize) -> usize {
    let is_after = |item: &Item| matches!(item.kind, ItemKind::TurnEnd { .. }) || stands_between_turns(item);
    let mut start = at;
    while start > 0
        && !starts_turn(&items[start])
        && !is_after(&items[start - 1])
        && !gap_between(gaps, &items[start - 1], &items[start])
    {
        start -= 1;
    }
    start + usize::from(starts_turn(&items[start]))
}

fn gap_between(gaps: &[Range<u64>], before: &Item, after: &Item) -> bool {
    gaps.iter().any(|gap| gap.start > before.seq && gap.start < after.seq)
}

fn starts_turn(item: &Item) -> bool {
    matches!(
        item.kind,
        ItemKind::User { .. } | ItemKind::Notice { .. } | ItemKind::RoutineRun { .. } | ItemKind::MemberTurn { .. }
    )
}

/// Tells every prose row and work row what is right above it.
fn join(shown: &mut [Cow<Row>]) {
    let mut above = None;
    for row in shown {
        let after = std::mem::replace(&mut above, After::row(&row.kind));
        let spaced = matches!(
            row.kind,
            RowKind::Prose { .. }
                | RowKind::Tool { .. }
                | RowKind::Thinking { .. }
                | RowKind::Group { .. }
                | RowKind::Fold { .. }
                | RowKind::FoldEnd
        );
        if after.is_none() || !spaced || row.after == after {
            continue;
        }
        row.to_mut().after = after;
    }
}

/// Where a part of the transcript stands among the others. A turn the user spoke into is
/// several parts: one up to each message the agent took while it worked.
struct Part<'a> {
    /// It starts with a message the agent took while it worked.
    took_message: bool,
    /// Nothing comes after it, and more may.
    last: bool,
    /// The message the agent took after this part, once the turn that went on with it has ended.
    ended_after: Option<&'a Item>,
    /// A chat's turn folds what it did under its answer.
    chat: bool,
}

/// A turn is the user's message and what the agent did until it ended, or what an agent that
/// monitors did when it went back to work by itself.
fn present_turn<'a>(
    items: &'a [Item],
    rendered: &'a [Vec<Row>],
    part: Part,
    opened: &HashSet<String>,
    shown: &mut Vec<Cow<'a, Row>>,
) {
    let routine = rendered[0].first().filter(|row| matches!(row.kind, RowKind::Routine { .. }));
    if let Some(routine) = routine
        && present_routine(routine, &rendered[1..], opened, shown)
    {
        return;
    }
    // A member of a group chat that had nothing to add leaves only its line, which says so.
    if matches!(items[0].kind, ItemKind::MemberTurn { quiet: true, .. }) {
        return shown.extend(rendered[0].iter().map(Cow::Borrowed));
    }
    let work_start = usize::from(starts_turn(&items[0]));
    for rows in &rendered[..work_start] {
        present_message(rows, opened, shown);
    }

    let ended = items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::TurnEnd { summary } => Some((summary, item.created_at)),
        _ => None,
    });
    let failed = items.iter().any(|item| matches!(item.kind, ItemKind::Error { .. }));
    let answer = items.iter().rposition(|item| matches!(item.kind, ItemKind::Assistant { .. }));
    let since_start = |until: f64| Some(((until - items[0].created_at).max(0.0) * 1000.0) as u64);
    // Once the turn has ended well, what led up to its last message folds away. So does all of
    // what the agent did before the user said more.
    let fold = match (ended, answer, part.ended_after) {
        // A chat folds only what its bot really did, not a reply that took a moment.
        _ if part.chat && !items[work_start..].iter().any(is_work) => None,
        (Some((summary, at)), Some(answer), _) if !failed && answer > work_start => {
            let duration_ms = if part.took_message { since_start(at) } else { summary.duration_ms };
            Some((duration_ms, summary.stopped, answer))
        }
        (None, _, Some(next)) if !failed && items.len() > work_start => {
            Some((since_start(next.created_at), false, items.len()))
        }
        _ => None,
    };
    // A compaction isn't work, so outside a chat a fold needs more than that to hide.
    let fold = fold.filter(|&(.., from)| part.chat || !items[work_start..from].iter().all(is_compaction));
    let last_compaction = items.iter().rposition(is_compaction).filter(|_| !part.chat);

    // What the turn changed shows before the errors it ended on, so that they are the last thing in it.
    let changes_at = items.iter().rposition(|item| matches!(item.kind, ItemKind::TurnEnd { .. })).map(|end| {
        let errors = items[..end].iter().rev().take_while(|item| matches!(item.kind, ItemKind::Error { .. }));
        (end - errors.count(), end)
    });

    let mut index = work_start;
    let mut folded_at = None;
    // What the user answered and what the agent sent them stay in view, and so do the last
    // compaction and the agents it started, which the user goes on to. A chat's fold goes under its
    // answer, so these stay above it whether the fold is open or not.
    let keep_in_view = |shown: &mut Vec<Cow<'a, Row>>, shown_from: usize| {
        let kept = (work_start..shown_from).filter(|&at| stays_in_view(&items[at]) || last_compaction == Some(at));
        shown.extend(kept.flat_map(|at| &rendered[at]).map(Cow::Borrowed));
        let started: Vec<usize> = (work_start..shown_from).filter(|&at| starts_agent(&items[at])).collect();
        present_agents(&started, rendered, opened, shown);
    };
    if let Some((duration_ms, stopped, shown_from)) = fold {
        let id = format!("{}/fold", items[work_start].id);
        let open = opened.contains(&id);
        if part.chat {
            keep_in_view(shown, shown_from);
        }
        folded_at = Some((shown.len(), open, shown_from));
        let kind = RowKind::Fold { duration_ms, stopped, open, at: items[0].created_at, live: None };
        shown.push(Cow::Owned(fold_row(id, &items[work_start].id, kind)));
        if !open {
            if !part.chat {
                keep_in_view(shown, shown_from);
            }
            index = shown_from;
        }
    }
    // A chat's turn that failed or ended without an answer has nothing to fold its work under, so
    // the work goes after all it said, over the error it ended on.
    let work_at_end = ended.filter(|_| part.chat && fold.is_none() && items[work_start..].iter().any(is_work));
    let work_ends_at = work_at_end.and_then(|_| {
        let last = items.iter().rposition(is_work)?;
        let ends = |item: &Item| matches!(item.kind, ItemKind::Error { .. } | ItemKind::TurnEnd { .. });
        Some(last + 1 + items[last + 1..].iter().position(ends)?)
    });
    let kept_above_fold = |at: usize| {
        part.chat
            && folded_at.is_some_and(|(.., from)| at < from)
            && (stays_in_view(&items[at]) || starts_agent(&items[at]))
    };

    while index < items.len() {
        if !part.chat && index > work_start && folded_at.is_some_and(|(_, open, from)| open && index == from) {
            shown.push(Cow::Owned(fold_end(&items[work_start].id, &items[index - 1].id)));
        }
        if kept_above_fold(index) {
            index += 1;
            continue;
        }
        if starts_agent(&items[index]) {
            let end = (index..items.len()).find(|&next| !starts_agent(&items[next])).unwrap_or(items.len());
            present_agents(&(index..end).collect::<Vec<_>>(), rendered, opened, shown);
            index = end;
            continue;
        }
        if let Some((summary, at)) = work_at_end.filter(|_| work_ends_at == Some(index)) {
            let id = format!("{}/fold", items[work_start].id);
            let open = opened.contains(&id);
            let duration_ms = if part.took_message { since_start(at) } else { summary.duration_ms };
            let kind =
                RowKind::Fold { duration_ms, stopped: summary.stopped, open, at: items[0].created_at, live: None };
            shown.push(Cow::Owned(fold_row(id, &items[work_start].id, kind)));
            if open {
                let work = (work_start..index).filter(|&at| is_work(&items[at]));
                shown.extend(work.flat_map(|at| &rendered[at]).map(Cow::Borrowed));
            }
        }
        if !is_work(&items[index]) {
            if let Some((at, end)) = changes_at.filter(|_| !part.chat)
                && at == index
            {
                shown.extend(changes_row(&items[end], opened).map(Cow::Owned));
            }
            let answer_from = shown.len();
            shown.extend(rendered[index].iter().map(|row| match &row.kind {
                RowKind::TurnEnd { .. } if fold.is_some() || work_at_end.is_some() => Cow::Owned(folded(row)),
                _ => Cow::Borrowed(row),
            }));
            if let Some((at, open, _)) =
                folded_at.filter(|&(.., from)| part.chat && index == from && answer == Some(from))
            {
                let fold_rows = if open { answer_from - at } else { 1 };
                shown[at..].rotate_left(fold_rows);
            }
            index += 1;
            continue;
        }
        let run_end = (index..items.len()).find(|&next| !is_work(&items[next])).unwrap_or(items.len());
        let run = &rendered[index..run_end];
        let in_open_fold = folded_at.is_some_and(|(_, open, from)| open && index < from);
        index = run_end;
        // A chat shows what its bot did only in its turn's open fold.
        if part.chat && !in_open_fold {
            continue;
        }
        // A chat's fold is opened to see the calls, so it lists each of them.
        if run.len() < 2 || part.chat {
            shown.extend(run.iter().flatten().map(Cow::Borrowed));
            continue;
        }
        let Some(first) = run[0].first() else { continue };
        let id = format!("{}/group", first.item);
        let open = opened.contains(&id);
        // The calls a running turn is making now are named; the ones behind it are summed up.
        let live = ended.is_none() && part.last && run_end == items.len();
        shown.push(Cow::Owned(Row {
            id,
            item: first.item.clone(),
            nested: false,
            kind: group(run, live, open),
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        }));
        if open {
            shown.extend(run.iter().flatten().map(|row| Cow::Owned(Row { nested: true, ..row.clone() })));
        }
    }
}

/// The line under what is open of the items from `first` to `last`.
fn fold_end(first: &str, last: &str) -> Row {
    Row {
        id: format!("{first}/fold_end"),
        item: last.to_string(),
        nested: false,
        kind: RowKind::FoldEnd,
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    }
}

/// Shows the routine's row. A quiet run shows the rest of its rows only while the row is open, and
/// says so: the turn has been presented.
fn present_routine<'a>(
    routine: &'a Row,
    rest: &'a [Vec<Row>],
    opened: &HashSet<String>,
    shown: &mut Vec<Cow<'a, Row>>,
) -> bool {
    let RowKind::Routine { folds: true, .. } = routine.kind else { return false };
    let open = opened.contains(&routine.id);
    let mut row = routine.clone();
    if let RowKind::Routine { open: shows, .. } = &mut row.kind {
        *shows = open;
    }
    shown.push(Cow::Owned(row));
    if !open {
        return true;
    }
    shown.extend(rest.iter().flatten().map(Cow::Borrowed));
    // A chat leaves out the turn's end, so the line stands under the last of what the bot did.
    let last = rest.iter().flatten().rfind(|row| !matches!(row.kind, RowKind::TurnEnd { .. })).unwrap_or(routine);
    shown.push(Cow::Owned(Row { after: After::row(&last.kind), ..fold_end(&routine.item, &last.item) }));
    true
}

/// The row that says what the turn changed, for the item that ends a turn which changed something.
fn changes_row(item: &Item, opened: &HashSet<String>) -> Option<Row> {
    let ItemKind::TurnEnd { summary } = &item.kind else { return None };
    let TurnChanges { files, .. } = summary.changes.as_ref().filter(|changes| !changes.files.is_empty())?;
    let id = format!("{}/changes", item.id);
    let mut entries = Vec::new();
    let tree = Tree { row_id: &id, opened, open: files.len() <= OPEN_UP_TO_FILES };
    tree.list(&files.iter().collect::<Vec<_>>(), "", 0, &mut entries);
    let kind = RowKind::Changes {
        files: files.len(),
        added: files.iter().map(|file| file.added).sum(),
        removed: files.iter().map(|file| file.removed).sum(),
        at: item.created_at,
        entries,
    };
    Some(Row {
        id,
        item: item.id.clone(),
        nested: false,
        kind,
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    })
}

/// How the changed files of a turn are listed under their folders.
struct Tree<'a> {
    row_id: &'a str,
    /// The folders that were opened or closed by hand.
    opened: &'a HashSet<String>,
    /// Whether a folder is open until then.
    open: bool,
}

impl Tree<'_> {
    /// Lists `files`, which are all inside `folder`: its folders first, then its files, each by name.
    fn list(&self, files: &[&ChangedFile], folder: &str, depth: usize, entries: &mut Vec<ChangeEntry>) {
        let inside = |file: &ChangedFile| file.path[folder.len()..].split_once('/').map(|(name, _)| name.to_string());
        let mut folders: Vec<String> = files.iter().filter_map(|file| inside(file)).collect();
        folders.sort_by_key(|name| name.to_lowercase());
        folders.dedup();
        for name in folders {
            let within: Vec<&ChangedFile> =
                files.iter().copied().filter(|file| inside(file).as_deref() == Some(name.as_str())).collect();
            let path = shared_folder(&within);
            let id = format!("{}/{path}", self.row_id);
            let open = self.open != self.opened.contains(&id);
            entries.push(ChangeEntry {
                id,
                name: path[folder.len()..].to_string(),
                path: path.clone(),
                depth,
                folder: true,
                open,
                change: None,
                added: within.iter().map(|file| file.added).sum(),
                removed: within.iter().map(|file| file.removed).sum(),
            });
            if open {
                self.list(&within, &format!("{path}/"), depth + 1, entries);
            }
        }
        let mut direct: Vec<&ChangedFile> = files.iter().copied().filter(|file| inside(file).is_none()).collect();
        direct.sort_by_key(|file| file.path.to_lowercase());
        for file in direct {
            entries.push(ChangeEntry {
                id: format!("{}/{}", self.row_id, file.path),
                name: file.path[folder.len()..].to_string(),
                path: file.path.clone(),
                depth,
                folder: false,
                open: false,
                change: Some(file.change),
                added: file.added,
                removed: file.removed,
            });
        }
    }
}

/// The deepest folder all the files are in.
fn shared_folder(files: &[&ChangedFile]) -> String {
    let folder_of = |file: &ChangedFile| file.path.rsplit_once('/').map_or("", |(folder, _)| folder).to_string();
    let mut shared = files.first().map(|file| folder_of(file)).unwrap_or_default();
    for file in files {
        while !file.path.starts_with(&format!("{shared}/")) {
            shared = shared.rsplit_once('/').map_or("", |(above, _)| above).to_string();
        }
    }
    shared
}

fn asks_user(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if call.name == QUESTION_TOOL)
}

fn sends_to_user(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if call.sent_to_user().is_some())
}

fn shows_page(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if pages::saved(call).is_some())
}

fn is_bot_event(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if bot_event(call).is_some())
}

fn stays_in_view(item: &Item) -> bool {
    asks_user(item) || sends_to_user(item) || shows_page(item) || is_bot_event(item)
}

fn is_compaction(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Compaction { .. })
}

fn starts_agent(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if agents::starts_agent(call))
}

/// Agents started one after the other: a row for one, and for more a row of them all, which
/// opens into a card of their rows.
fn present_agents<'a>(
    indices: &[usize],
    rendered: &'a [Vec<Row>],
    opened: &HashSet<String>,
    shown: &mut Vec<Cow<'a, Row>>,
) {
    let rows: Vec<&'a Row> = indices.iter().flat_map(|&index| &rendered[index]).collect();
    if rows.len() < 2 {
        shown.extend(rows.into_iter().map(Cow::Borrowed));
        return;
    }
    let agents: Vec<&AgentRow> = rows
        .iter()
        .filter_map(|row| match &row.kind {
            RowKind::Agent { agent } => Some(agent),
            _ => None,
        })
        .collect();
    let id = format!("{}/agents", rows[0].item);
    let open = opened.contains(&id);
    let kind = agents_row(&agents, open);
    shown.push(Cow::Owned(Row {
        id,
        item: rows[0].item.clone(),
        nested: false,
        kind,
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    }));
    if !open {
        return;
    }
    let last = rows.len() - 1;
    for (place, row) in rows.into_iter().enumerate() {
        let mut row = Row { nested: true, ..row.clone() };
        if let RowKind::Agent { agent } = &mut row.kind {
            agent.card = Some(match place {
                0 => CardPlace::First,
                _ if place == last => CardPlace::Last,
                _ => CardPlace::Middle,
            });
        }
        shown.push(Cow::Owned(row));
    }
}

fn agents_row(agents: &[&AgentRow], open: bool) -> RowKind {
    use AgentState::{Done, Failed, Limited, Stopped, Waiting, Working};
    let count = |state: AgentState| agents.iter().filter(|agent| agent.state == state).count();
    let words = [
        (Waiting, "waiting"),
        (Working, "working"),
        (Limited, "limited"),
        (Done, "done"),
        (Failed, "failed"),
        (Stopped, "stopped"),
    ];
    let summary = words
        .iter()
        .filter(|(state, _)| count(*state) > 0)
        .map(|(state, word)| StateCount { text: format!("{} {word}", count(*state)), state: *state })
        .collect();
    let working = count(Working) + count(Waiting) + count(Limited) > 0;
    let first = agents.iter().map(|agent| agent.started_at).fold(f64::INFINITY, f64::min);
    let ended = agents.iter().map(|agent| agent.ended_at()).collect::<Option<Vec<f64>>>();
    let last = ended.map(|ends| ends.into_iter().fold(first, f64::max));
    let shown = agents::avatars_shown(agents.len());
    RowKind::Agents {
        title: format!("{} agents", agents.len()),
        summary,
        avatars: agents.iter().take(shown).map(|agent| Avatar { agent: agent.agent, state: agent.state }).collect(),
        more: agents.len() - shown,
        started_at: working.then_some(first),
        duration_ms: last.filter(|_| !working).map(|last| ((last - first).max(0.0) * 1000.0) as u64),
        open,
    }
}

fn is_work(item: &Item) -> bool {
    match &item.kind {
        ItemKind::Tool { call } => {
            ![PLAN_TOOL, QUESTION_TOOL].contains(&call.name.as_str())
                && !agents::starts_agent(call)
                && call.sent_to_user().is_none()
                && pages::saved(call).is_none()
                && bot_event(call).is_none()
        }
        ItemKind::Thinking { .. } => true,
        _ => false,
    }
}

fn questions(input: &Value) -> Vec<Question> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let asked = input["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
    asked
        .iter()
        .map(|question| {
            let options = question["options"].as_array().map(Vec::as_slice).unwrap_or_default();
            let options = options
                .iter()
                .map(|option| Choice::new(&text(&option["label"]), &text(&option["description"])))
                .collect();
            Question {
                header: text(&question["header"]),
                text: text(&question["question"]),
                options,
                multiple: question["multiSelect"].as_bool().unwrap_or(false),
            }
        })
        .collect()
}

fn folded(row: &Row) -> Row {
    let mut row = row.clone();
    if let RowKind::TurnEnd { folded, .. } = &mut row.kind {
        *folded = true;
    }
    row
}

/// Leaves out when what still runs started, which its clock counts from, and stills its group.
fn stop_clock(row: &mut Cow<Row>) {
    let ticks = match &row.kind {
        RowKind::Group { started_at, .. } | RowKind::Agents { started_at, .. } => started_at.is_some(),
        RowKind::Tool { tool } => tool.started_at.is_some(),
        _ => false,
    };
    if !ticks {
        return;
    }
    match &mut row.to_mut().kind {
        RowKind::Group { started_at, running, .. } => (*started_at, *running) = (None, false),
        RowKind::Agents { started_at, .. } => *started_at = None,
        RowKind::Tool { tool } => tool.started_at = None,
        _ => {}
    }
}

fn group(run: &[Vec<Row>], live: bool, open: bool) -> RowKind {
    let tools: Vec<&Tool> = run
        .iter()
        .flatten()
        .filter_map(|row| match &row.kind {
            RowKind::Tool { tool } => Some(tool),
            _ => None,
        })
        .collect();
    let started_at = tools.iter().rev().find_map(|tool| tool.started_at);
    let failed = tools.iter().any(|tool| tool.status == ToolStatus::Failed);
    let one_icon = tools.first().map(|tool| tool.icon).filter(|icon| tools.iter().all(|tool| tool.icon == *icon));
    let (title, target, icon) = match (live, run.last().and_then(|rows| rows.first()).map(|row| &row.kind)) {
        (true, Some(RowKind::Tool { tool })) => (tool.verb.clone(), tool.target.clone(), tool.icon),
        _ => (summary(&tools), String::new(), one_icon.unwrap_or("tool")),
    };
    RowKind::Group { title, target, icon, running: started_at.is_some(), failed, open, started_at }
}

/// What the calls did, by kind and in the order the kinds first appear: "Read 3 files, ran 2
/// commands and changed 1 file".
fn summary(tools: &[&Tool]) -> String {
    let mut kinds: Vec<&str> = Vec::new();
    for tool in tools {
        if !kinds.contains(&counted_kind(tool.icon)) {
            kinds.push(counted_kind(tool.icon));
        }
    }
    let parts: Vec<String> = kinds
        .iter()
        .map(|&kind| {
            let of_kind = tools.iter().filter(|tool| counted_kind(tool.icon) == kind);
            let count = match kind {
                // A file edited three times is one file changed.
                "edit" => of_kind.map(|tool| tool.target.as_str()).collect::<HashSet<_>>().len(),
                _ => of_kind.count(),
            };
            counted(kind, count)
        })
        .collect();
    let Some((last, others)) = parts.split_last() else { return "Thought".to_string() };
    if others.is_empty() {
        return last.clone();
    }
    let lower = |part: &String| {
        let mut letters = part.chars();
        letters.next().map(|first| first.to_lowercase().chain(letters).collect::<String>()).unwrap_or_default()
    };
    let rest: Vec<String> = others.iter().skip(1).map(lower).collect();
    let listed = std::iter::once(others[0].clone()).chain(rest).collect::<Vec<_>>().join(", ");
    format!("{listed} and {}", lower(last))
}

/// The kind a call is counted as: its icon's, or for an icon with no words of its own, a tool's,
/// so that two such calls are "2 tools" and not "1 tool and 1 tool".
fn counted_kind(icon: &str) -> &str {
    match icon {
        "terminal" | "file" | "edit" | "search" | "web" | "agent" | "question" | "watch" | "todo" => icon,
        _ => "tool",
    }
}

fn counted(kind: &str, count: usize) -> String {
    let of = |one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
    match kind {
        "terminal" => format!("Ran {}", of("command", "commands")),
        "file" => format!("Read {}", of("file", "files")),
        "edit" => format!("Changed {}", of("file", "files")),
        "search" => format!("Searched {}", of("time", "times")),
        "web" => format!("Used the web {}", of("time", "times")),
        "agent" => format!("Ran {}", of("agent", "agents")),
        "question" => format!("Asked {}", of("question", "questions")),
        "watch" => format!("Started {}", of("watch", "watches")),
        "todo" => "Updated the plan".to_string(),
        _ => format!("Used {}", of("tool", "tools")),
    }
}

fn render(item: &Item, cwd: &str, started: &Started, streaming: Option<&mut HashMap<String, Incremental>>) -> Vec<Row> {
    let row = |index: usize, kind: RowKind| Row {
        id: format!("{}/{index}", item.id),
        item: item.id.clone(),
        nested: false,
        kind,
        after: None,
        bubble: None,
        under_line: false,
        in_fold: false,
        gap_below: false,
        apart: false,
        under_bubble: false,
        at_name: None,
    };
    if let ItemKind::Tool { call } = &item.kind
        && let Some(message) = call.sent_to_user()
    {
        let mut rows = render_markdown(item, &message, streaming);
        mark_highlights(&mut rows, item);
        return rows;
    }
    if let ItemKind::Tool { call } = &item.kind
        && let Some(page) = pages::saved(call)
    {
        let text = pages::card_text(&page, motile_protocol::now(), &chrono::Local, super::clock::hour12());
        let bot_id = match &item.actor {
            Actor::Bot { bot_id, .. } => Some(bot_id.clone()),
            _ => None,
        };
        return vec![row(0, RowKind::Page { slug: page.slug, title: page.title, text, bot_id })];
    }
    if let ItemKind::Tool { call } = &item.kind
        && let Some(label) = bot_event(call)
    {
        return vec![row(0, RowKind::Compaction { label })];
    }
    match &item.kind {
        ItemKind::User { text, by: Actor::Server { reason }, .. } => {
            let (label, icon, tone) = server_note(text, *reason);
            let note = RowKind::ServerNote { label, icon, tone, opens_screen: icon == "dialog", open: false };
            let quoted: String = text.lines().map(|line| format!("> {line}\n")).collect();
            let quoted = format!("The server told the agent:\n\n{quoted}");
            let read = render_markdown(item, &quoted, None).into_iter().enumerate().map(|(index, read)| Row {
                id: format!("{}/read/{index}", item.id),
                nested: true,
                ..read
            });
            std::iter::once(row(0, note)).chain(read).collect()
        }
        ItemKind::User { text, attachments, skills, by, side_chats, .. } => {
            let text = with_side_chats(text, side_chats);
            let links = markdown::links_in(&text);
            let skills = with_mentions(message_chips(&text, skills, attachments), &text, started.members());
            let attachments = attached(attachments, &item.media);
            let collapsible = collapses(&text, &skills);
            let at = item.created_at;
            let avatar = MessageAvatar::of(by);
            let sender = MessageSender::of(by, item.seq == 0);
            let sender_bot = acting_bot(by);
            let kind = RowKind::User {
                text,
                links,
                skills,
                attachments,
                at,
                collapsible,
                avatar,
                sender,
                sender_bot,
                work_below: false,
                after_own: false,
                highlights: Vec::new(),
            };
            let mut rows = vec![row(0, kind)];
            mark_highlights(&mut rows, item);
            rows
        }
        ItemKind::Assistant { text } => {
            let mut rows = render_markdown(item, text, streaming);
            for row in rows.iter_mut().filter(|_| !started.members().is_empty()) {
                if let RowKind::Prose { prose } = &mut row.kind {
                    markdown::mark_mentions(prose, started.members());
                }
            }
            mark_highlights(&mut rows, item);
            rows
        }
        ItemKind::Thinking { text } => {
            let mut prose = markdown::parse_whole(text, &item.files);
            colour_paras(&item.id, &mut prose, &mut None);
            vec![row(0, RowKind::Thinking { prose })]
        }
        // A plan is read like a reply, not opened like a tool call.
        ItemKind::Tool { call } if call.name == PLAN_TOOL => {
            let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
            let mut rows = render_markdown(item, input["plan"].as_str().unwrap_or_default(), streaming);
            mark_highlights(&mut rows, item);
            rows
        }
        ItemKind::Tool { call } => match agents::starting(item, call, &started.threads) {
            Some(view) => {
                let mut agent = AgentRow::new(view, None);
                agent.opens |= call.agent.is_some();
                vec![row(0, RowKind::Agent { agent })]
            }
            None => {
                let images =
                    item.media.iter().filter(|media| !media.video && !media.file).map(ToolImage::new).collect();
                let tool = Tool { images, ..describe(call, cwd, item.created_at) };
                vec![row(0, RowKind::Tool { tool })]
            }
        },
        ItemKind::Error { message, sign_in } => {
            vec![row(0, RowKind::Error { message: message.clone(), sign_in: sign_in.clone() })]
        }
        ItemKind::TurnEnd { summary } => vec![row(
            0,
            RowKind::TurnEnd {
                duration_ms: summary.duration_ms,
                cost_usd: summary.cost_usd,
                is_error: summary.is_error,
                stopped: summary.stopped,
                folded: false,
                at: item.created_at,
            },
        )],
        ItemKind::Handoff { from, to, .. } => {
            vec![row(0, RowKind::Handoff { from: HandoffLabel::new(from), to: HandoffLabel::new(to) })]
        }
        ItemKind::Forked { thread_id, title, server } => {
            let url = thread_links::url(server.as_deref(), thread_id);
            vec![row(0, RowKind::Fork { label: labels::forked(title), url, merged: false })]
        }
        ItemKind::MergedBack { thread_id, title, server, told, .. } => {
            let url = thread_links::url(server.as_deref(), thread_id);
            vec![row(0, RowKind::Fork { label: labels::merged_back(title, *told), url, merged: true })]
        }
        ItemKind::Compaction { before, after } => {
            vec![row(0, RowKind::Compaction { label: labels::compaction(*before, *after) })]
        }
        ItemKind::MemorySaved => vec![row(0, RowKind::Compaction { label: labels::MEMORY_SAVED.to_string() })],
        ItemKind::RoutineRun { name, outcome, ended_at, .. } => {
            let took = ended_at.map_or(0.0, |ended_at| ended_at - item.created_at);
            let detail = outcome.map(|outcome| crate::bots::routines::outcome_text(outcome, took)).unwrap_or_default();
            let folds = *outcome == Some(RunOutcome::NothingNew);
            let kind = RowKind::Routine {
                name: name.clone(),
                at: item.created_at,
                outcome: *outcome,
                detail,
                folds,
                open: false,
            };
            vec![row(0, kind)]
        }
        ItemKind::MemberTurn { bot_id, name, face, quiet } => vec![row(
            0,
            RowKind::Member {
                bot_id: bot_id.clone(),
                name: name.clone(),
                drawing: crate::bots::drawing(face.shape),
                color: face.color.token(),
                working: false,
                quiet: *quiet,
            },
        )],
        ItemKind::Notice { notice, .. } => {
            let now = started.views.get(&notice.thread_id).filter(|now| agents::worked_since(now, item.created_at));
            let agent = match now {
                Some(now) => AgentRow::new(now.clone(), None),
                None => AgentRow::new(agents::noticed(item, notice), Some(item.created_at)),
            };
            vec![row(0, RowKind::Agent { agent })]
        }
        ItemKind::Unknown => Vec::new(),
    }
}

/// How a line of the server's stands out: work it set going again, what may have held the agent up
/// (a restart, a dialog), or news.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoteTone {
    Success,
    Warning,
    Muted,
}

/// What a line says of the server's message, and its icon.
fn server_note(text: &str, reason: ServerReason) -> (String, &'static str, NoteTone) {
    let reason = labels::noted(text, reason);
    let (icon, tone) = match reason {
        ServerReason::Restart => ("restart", NoteTone::Warning),
        ServerReason::Limit | ServerReason::SwitchedAccounts => ("limit", NoteTone::Success),
        ServerReason::PullRequest => ("pull_request", NoteTone::Muted),
        ServerReason::Dialog => ("dialog", NoteTone::Warning),
        ServerReason::Moved => ("continue", NoteTone::Success),
        ServerReason::Unknown => ("server", NoteTone::Muted),
    };
    (labels::server_note(reason).to_string(), icon, tone)
}

/// A message's rows: a line of the server's shows what the agent read only while it is open.
fn present_message<'a>(rows: &'a [Row], opened: &HashSet<String>, shown: &mut Vec<Cow<'a, Row>>) {
    let Some(Row { kind: RowKind::ServerNote { .. }, .. }) = rows.first() else {
        return shown.extend(rows.iter().map(Cow::Borrowed));
    };
    let open = opened.contains(&rows[0].id);
    let mut note = rows[0].clone();
    let mut opens_screen = false;
    if let RowKind::ServerNote { open: shows, opens_screen: screen, .. } = &mut note.kind {
        *shows = open;
        opens_screen = *screen;
    }
    shown.push(Cow::Owned(note));
    if open && opens_screen {
        let id = format!("{}/screen", rows[0].item);
        shown.push(Cow::Owned(Row {
            id,
            item: rows[0].item.clone(),
            nested: true,
            kind: RowKind::ShowScreen,
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        }));
    }
    if !open {
        return;
    }
    shown.extend(rows[1..].iter().map(Cow::Borrowed));
    shown.push(Cow::Owned(fold_end(&rows[0].item, &rows[0].item)));
}

/// Whether the item says what happened to the thread between two turns, and is part of neither.
fn stands_between_turns(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Handoff { .. } | ItemKind::Forked { .. } | ItemKind::MergedBack { .. })
}

/// An item's own rows, as the transcript renders them when nothing streams.
pub fn rendered(item: &Item, cwd: &str) -> Vec<Row> {
    render(item, cwd, &Started::default(), None)
}

/// The rows of an item that finding in a thread searches, the changes a turn made among them with
/// its folders as they first show, unless they are hidden.
pub fn searched_rows(item: &Item, cwd: &str, changes_hidden: bool) -> Vec<Row> {
    let changes = changes_row(item, &HashSet::new()).filter(|_| !changes_hidden);
    let mut rows: Vec<Row> = changes.into_iter().collect();
    rows.extend(rendered(item, cwd));
    rows
}

/// The text a row reads as, where it is read: what finding in a thread searches. A row of several
/// labels has them one per line: a handoff's model and account on each side, a turn's changes the
/// names of the files and folders it shows.
pub fn searched_text(row: &Row) -> Option<Cow<'_, str>> {
    match &row.kind {
        RowKind::User { text, .. } | RowKind::Code { code: text, .. } | RowKind::Error { message: text, .. } => {
            Some(Cow::Borrowed(text))
        }
        RowKind::Prose { prose } => Some(Cow::Borrowed(&prose.text)),
        RowKind::Compaction { label } | RowKind::ServerNote { label, .. } | RowKind::Fork { label, .. } => {
            Some(Cow::Borrowed(label))
        }
        RowKind::Handoff { from, to } => {
            let account = |end: &HandoffLabel| end.account.clone().unwrap_or_default();
            Some(Cow::Owned([from.label.clone(), account(from), to.label.clone(), account(to)].join("\n")))
        }
        RowKind::Changes { entries, .. } => {
            Some(Cow::Owned(entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>().join("\n")))
        }
        _ => None,
    }
}

/// A chip in a message, where it is in UTF-16 units: a skill it starts by its `$name`, the side
/// chat command it starts with, a thread it links to, a reply it quotes or answers, or a file of the
/// thread's folder a reply points at.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct SkillChip {
    pub start: u32,
    pub len: u32,
    pub name: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub command: bool,
    /// The thread a thread's chip links to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ChipThread>,
    /// The file a file's chip opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<ChipFile>,
    /// The reply a quote's or an answer's chip brings into sight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<ChipQuote>,
    /// The member of the group chat an @mention's chip names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<ChipMember>,
    /// The model a model's chip names, whose card it opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ChipModel>,
    /// The server a server's chip names, whose card it opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ChipServer>,
    /// The attached file an attachment's chip points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<ChipAttachment>,
}

/// The attached file a message's mark points at, by its place among the message's files, and the
/// mark as the text writes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipAttachment {
    pub index: usize,
    pub kind: attachment_marks::Kind,
    pub written: String,
}

/// The member of a group chat an @mention names: its face and name.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipMember {
    pub bot_id: String,
    pub name: String,
    pub drawing: Box<crate::bots::FaceDrawing>,
    /// The colour token its face is drawn in, as `bot-blue`.
    pub color: String,
    /// The link that names a bot outside a group chat, as the text writes it; a member is `@` and
    /// its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
}

/// The @mentions of `text` that name a member of `members`, the longest name that fits, as chips
/// over the `@` and the name.
pub fn mention_chips(text: &str, members: &[MemberView]) -> Vec<SkillChip> {
    let lower = text.to_lowercase();
    // Lowering changes the length of a few letters; then no place in it is one in the text.
    if lower.len() != text.len() {
        return Vec::new();
    }
    let ends_word = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let mut chips = Vec::new();
    for (at, _) in lower.match_indices('@') {
        let starts_word = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let rest = &lower[at + 1..];
        let named = members
            .iter()
            .filter(|member| {
                let name = member.name.to_lowercase();
                !name.is_empty() && rest.starts_with(&name) && ends_word(&rest[name.len()..])
            })
            .max_by_key(|member| member.name.len());
        let Some(member) = named.filter(|_| starts_word) else { continue };
        let range = at..at + 1 + member.name.len();
        chips.push(SkillChip {
            start: markdown::utf16_len(&text[..range.start]),
            len: markdown::utf16_len(&text[range]),
            name: member.bot_id.clone(),
            label: member.name.clone(),
            command: false,
            thread: None,
            file: None,
            quote: None,
            member: Some(ChipMember {
                bot_id: member.bot_id.clone(),
                name: member.name.clone(),
                drawing: Box::new(member.drawing.clone()),
                color: member.color.to_string(),
                written: None,
            }),
            model: None,
            server: None,
            attachment: None,
        });
    }
    chips
}

/// The chips with the @mentions of `members` in `text` among them, but those inside another chip.
pub fn with_mentions(mut chips: Vec<SkillChip>, text: &str, members: &[MemberView]) -> Vec<SkillChip> {
    let inside = |at: u32| chips.iter().any(|chip| (chip.start..chip.start + chip.len).contains(&at));
    let mentions: Vec<SkillChip> =
        mention_chips(text, members).into_iter().filter(|chip| !inside(chip.start)).collect();
    if mentions.is_empty() {
        return chips;
    }
    chips.extend(mentions);
    chips.sort_by_key(|chip| chip.start);
    chips
}

/// The server a chip names: its id, the icon it shows, and the mention as the text writes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipServer {
    pub id: String,
    pub icon: String,
    pub written: String,
    /// Whether it names a server group, whose id `id` is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
}

/// The model a chip names: its agent and its id, the address that opens its card, and the mention
/// as the text writes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipModel {
    pub agent: Agent,
    pub id: String,
    pub url: String,
    pub written: String,
}

/// The reply a chip quotes or answers, and the link as the text writes it, which `reveal_quote`
/// takes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipQuote {
    pub kind: quotes::Kind,
    pub server_id: String,
    pub thread_id: String,
    pub item_id: String,
    pub written: String,
}

/// The thread a chip links to: the address that opens it, and the link as the text writes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipThread {
    pub url: String,
    pub written: String,
}

/// The file a chip opens: its path in the thread's folder, the lines it points at, and the path
/// as the reply writes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ChipFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub written: String,
}

/// The chips of a message: the skills it starts by their `$name`s, the threads it links to, the
/// replies it quotes or answers, and the models, the servers and the bots it names, by what the
/// text writes until `name_mentions`.
pub fn skill_chips(text: &str, skills: &[SkillMention]) -> Vec<SkillChip> {
    let threads = thread_links::links(text);
    let pointers = quotes::pointers(text);
    let in_link = |at: usize| {
        threads.iter().any(|link| link.range.contains(&at))
            || pointers.iter().any(|pointer| pointer.range.contains(&at))
    };
    let mentioned = motile_protocol::skills::mentions(text).into_iter().filter(|(range, _)| !in_link(range.start));
    let known = mentioned.filter_map(|(range, name)| Some((range, skills.iter().find(|skill| skill.name == name)?)));
    let skills = known.map(|(range, skill)| SkillChip {
        start: markdown::utf16_len(&text[..range.start]),
        len: markdown::utf16_len(&text[range]),
        name: skill.name.clone(),
        label: skill.label.clone(),
        command: false,
        thread: None,
        file: None,
        quote: None,
        member: None,
        model: None,
        server: None,
        attachment: None,
    });
    let threads =
        threads.iter().filter(|link| !pointers.iter().any(|pointer| pointer.range.contains(&link.range.start)));
    let threads = threads.map(|link| SkillChip {
        start: markdown::utf16_len(&text[..link.range.start]),
        len: markdown::utf16_len(&text[link.range.clone()]),
        name: link.thread_id.to_string(),
        label: quotes::chip_label(&thread_links::label(link.title)),
        command: false,
        thread: Some(ChipThread {
            url: thread_links::url(link.server, link.thread_id),
            written: text[link.range.clone()].to_string(),
        }),
        file: None,
        quote: None,
        member: None,
        model: None,
        server: None,
        attachment: None,
    });
    let quoted = pointers.iter().map(|pointer| SkillChip {
        start: markdown::utf16_len(&text[..pointer.range.start]),
        len: markdown::utf16_len(&text[pointer.range.clone()]),
        name: pointer.item_id.clone(),
        label: pointer.label(),
        command: false,
        thread: None,
        file: None,
        quote: Some(ChipQuote {
            kind: pointer.kind,
            server_id: pointer.server.clone(),
            thread_id: pointer.thread_id.clone(),
            item_id: pointer.item_id.clone(),
            written: text[pointer.range.clone()].to_string(),
        }),
        member: None,
        model: None,
        server: None,
        attachment: None,
    });
    let mentions = motile_protocol::model_mentions::mentions(text);
    let models = mentions.iter().filter(|mention| !in_link(mention.range.start));
    let models = models.map(|mention| crate::model_mentions::chip(text, mention));
    let servers = motile_protocol::server_mentions::mentions(text);
    let servers = servers.iter().map(|mention| crate::server_mentions::chip(text, mention));
    let bots = motile_protocol::bot_mentions::mentions(text);
    let bots = bots.iter().map(|mention| crate::bot_mentions::chip(text, mention));
    let mut chips: Vec<SkillChip> =
        skills.chain(threads).chain(quoted).chain(models).chain(servers).chain(bots).collect();
    chips.sort_by_key(|chip| chip.start);
    chips
}

/// The chips of a message with `files` attached: `skill_chips`, and its marks of the files.
pub fn message_chips<Name: AsRef<str>>(text: &str, skills: &[SkillMention], files: &[Name]) -> Vec<SkillChip> {
    with_attachment_chips(skill_chips(text, skills), text, files)
}

/// `chips` of `text` with those of its marks of the `files` attached to it.
pub fn with_attachment_chips<Name: AsRef<str>>(
    mut chips: Vec<SkillChip>,
    text: &str,
    files: &[Name],
) -> Vec<SkillChip> {
    let marks = attachment_marks::marks(text, files);
    if marks.is_empty() {
        return chips;
    }
    chips.extend(marks.into_iter().map(|mark| SkillChip {
        start: markdown::utf16_len(&text[..mark.range.start]),
        len: markdown::utf16_len(&text[mark.range.clone()]),
        name: file_name(files[mark.file].as_ref()).to_string(),
        label: crate::attachment_marks::chip_name(files[mark.file].as_ref()),
        command: false,
        thread: None,
        file: None,
        quote: None,
        member: None,
        model: None,
        server: None,
        attachment: Some(ChipAttachment {
            index: mark.file,
            kind: attachment_marks::Kind::of(files[mark.file].as_ref()),
            written: text[mark.range].to_string(),
        }),
    }));
    chips.sort_by_key(|chip| chip.start);
    chips
}

/// The part of a chat's message bubble a row is. Every row of one message (its text, code,
/// programs, pictures and files) is a part of one bubble: the first draws its top, the last its
/// bottom. In a group chat the member's name tops the first bubble of a run of the same member's
/// and its face sits beside the last.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Bubble {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<ChipMember>,
    /// The top of the first bubble of a run, which the member's name tops.
    pub first: bool,
    /// The bottom of the last bubble of a run, which the member's face sits beside.
    pub last: bool,
    /// Right under work of its own turn, as an agent it started, it keeps a run's gap above it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_work: bool,
    /// The bubble goes on from the row above: the row draws no top and keeps no gap above it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins_above: bool,
    /// The bubble goes on in the row below: the row draws no bottom.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins_below: bool,
    /// The bubble holds more than one row's text: it is as wide as a bubble may be, rather than
    /// as wide as its text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wide: bool,
    /// When the message was sent, which the last part of its bubble shows at its bottom end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

/// Whether a row of a message is a part of its bubble: its text, code, programs, pictures and files.
fn in_bubble(kind: &RowKind) -> bool {
    matches!(
        kind,
        RowKind::Prose { .. }
            | RowKind::Code { .. }
            | RowKind::Ui { .. }
            | RowKind::Media { .. }
            | RowKind::File { .. }
    )
}

/// A row across a chat that ends a run of one speaker's bubbles: the time, or a line.
fn across(kind: &RowKind) -> bool {
    matches!(
        kind,
        RowKind::Time { .. } | RowKind::Compaction { .. } | RowKind::ServerNote { .. } | RowKind::Routine { .. }
    )
}

/// Makes the rows a chat's: each message a bubble, in runs of the same speaker that another
/// speaker's bubble, a message of the user's, the time or a line ends, with no line under each
/// turn, and the time above a message after a pause or on another day. A member's line stays only
/// where its turn has no bubble, and shows something else or still runs.
/// Returns when a message sent from then on gets the time above it.
fn as_chat(shown: &mut Vec<Cow<'_, Row>>, items: &[Item], members: &[MemberView], speaking: Option<&str>) -> f64 {
    let by_id: HashMap<&str, &Item> = items.iter().map(|item| (item.id.as_str(), item)).collect();
    let in_folds = in_open_folds(shown);
    shown.retain(|row| !matches!(row.kind, RowKind::TurnEnd { is_error: false, .. }));
    let speaker = |row: &Row| -> Option<Option<String>> {
        let item = by_id.get(row.item.as_str())?;
        let message = match &item.kind {
            // What the bot said on its way to its answer is part of its work, shown as a thread
            // shows it under the open fold, not as a message of the chat.
            ItemKind::Assistant { .. } => !in_folds.contains_key(&row.id),
            ItemKind::Tool { call } => call.sent_to_user().is_some(),
            _ => false,
        };
        (!row.nested && in_bubble(&row.kind) && message).then(|| match &item.actor {
            Actor::Bot { bot_id, .. } => Some(bot_id.clone()),
            _ => None,
        })
    };
    let speakers: Vec<Option<Option<String>>> = shown.iter().map(|row| speaker(row)).collect();
    let messages_before: Vec<usize> = shown
        .iter()
        .scan(0, |count, row| {
            *count += usize::from(matches!(row.kind, RowKind::User { .. } | RowKind::Queued { .. }));
            Some(*count)
        })
        .collect();
    let turns = member_turns(items);
    let turn_of = |row: &Row| turns.get(row.item.as_str()).copied();
    // The work a reply starts with, or a bubble comes after, is the same speaker's.
    let work: Vec<bool> = shown
        .iter()
        .zip(&speakers)
        .map(|(row, speaker)| {
            speaker.is_none() && (After::row(&row.kind).is_some() || matches!(row.kind, RowKind::Page { .. }))
        })
        .collect();
    let items_of: Vec<String> = shown.iter().map(|row| row.item.clone()).collect();
    let joins = |index: usize| {
        index > 0
            && speakers[index].is_some()
            && speakers[index - 1].is_some()
            && items_of[index - 1] == items_of[index]
    };
    // A fold, and what an open one shows, ends its turn: a message after it is the next turn's.
    let folded =
        |row: &Row| matches!(row.kind, RowKind::Fold { .. } | RowKind::FoldEnd) || in_folds.get(&row.id) == Some(&true);
    let mut start = 0;
    while start < shown.len() {
        if speakers[start].is_none() {
            start += 1;
            continue;
        }
        let end = (start + 1..shown.len()).find(|&index| !joins(index)).unwrap_or(shown.len());
        let wide = end - start > 1 || !matches!(shown[start].kind, RowKind::Prose { .. });
        let after_work = start > 0
            && work[start - 1]
            && !folded(&shown[start - 1])
            && messages_before[start - 1] == messages_before[start]
            && turn_of(&shown[start - 1]) == turn_of(&shown[start]);
        let member = speakers[start]
            .as_ref()
            .and_then(|bot_id| members.iter().find(|member| Some(&member.bot_id) == bot_id.as_ref()));
        let member = member.map(|member| ChipMember {
            bot_id: member.bot_id.clone(),
            name: member.name.clone(),
            drawing: Box::new(member.drawing.clone()),
            color: member.color.to_string(),
            written: None,
        });
        let at = by_id.get(shown[start].item.as_str()).map(|item| item.created_at);
        for (index, row) in shown[start..end].iter_mut().enumerate() {
            let ends = start + index + 1 == end;
            row.to_mut().bubble = Some(Bubble {
                member: member.clone(),
                first: false,
                last: false,
                after_work: after_work && index == 0,
                joins_above: index > 0,
                joins_below: !ends,
                wide,
                at: at.filter(|_| ends),
            });
        }
        start = end;
    }
    for index in 1..shown.len() {
        if work[index]
            && !matches!(shown[index].kind, RowKind::Fold { .. })
            && let RowKind::User { work_below, .. } = &mut shown[index - 1].to_mut().kind
        {
            *work_below = true;
        }
    }
    mark_own_runs(shown);
    let answered: HashSet<&str> = shown
        .iter()
        .filter(|row| row.bubble.is_some())
        .filter_map(|row| turns.get(row.item.as_str()).copied())
        .collect();
    let shows: HashSet<&str> = shown
        .iter()
        .filter(|row| !matches!(row.kind, RowKind::Member { .. } | RowKind::Moved { .. }))
        .filter_map(|row| turns.get(row.item.as_str()).copied())
        .collect();
    let running = running_turn(items, speaking);
    shown.retain(|row| {
        let item = row.item.as_str();
        let RowKind::Member { quiet, .. } = row.kind else { return true };
        quiet || (!answered.contains(item) && (shows.contains(item) || running == Some(item)))
    });
    for row in shown.iter_mut() {
        let RowKind::Member { working: false, quiet: false, .. } = row.kind else { continue };
        if !shows.contains(row.item.as_str()) {
            let RowKind::Member { working, .. } = &mut row.to_mut().kind else { continue };
            *working = true;
        }
    }
    supersede_pages(shown);
    for row in shown.iter_mut().filter(|row| row.bubble.is_none() && in_folds.get(&row.id) == Some(&true)) {
        row.to_mut().in_fold = true;
    }
    let time_after = put_times(shown, &by_id, &in_folds);
    mark_runs(shown);
    mark_at_names(shown);
    mark_gaps_below(shown);
    mark_under_lines(shown);
    mark_apart(shown);
    mark_under_bubbles(shown);
    time_after
}

/// Marks the agents' rows and the folds right under a bubble.
fn mark_under_bubbles(shown: &mut [Cow<'_, Row>]) {
    for index in 1..shown.len() {
        let row = &shown[index];
        let agent = matches!(row.kind, RowKind::Agent { .. } | RowKind::Agents { .. } | RowKind::Fold { .. });
        if !agent || row.nested || row.in_fold || shown[index - 1].bubble.is_none() {
            continue;
        }
        shown[index].to_mut().under_bubble = true;
    }
}

/// The `MemberTurn` item of the member whose turn runs now: the last one, if it is that member's.
fn running_turn<'a>(items: &'a [Item], speaking: Option<&str>) -> Option<&'a str> {
    let speaking = speaking?;
    let last = items.iter().rev().find(|item| matches!(item.kind, ItemKind::MemberTurn { .. }))?;
    let ItemKind::MemberTurn { bot_id, .. } = &last.kind else { return None };
    (bot_id == speaking).then_some(last.id.as_str())
}

/// The rows an open fold or a quiet routine's open line shows, each with whether a fold shows it:
/// those under it until its turn ends or another starts. In a chat the fold stands under its turn's
/// answer, so what it shows comes after the answer, and the turn's end after that.
fn in_open_folds(shown: &[Cow<'_, Row>]) -> HashMap<String, bool> {
    let mut inside = HashMap::new();
    let mut open = None;
    for row in shown {
        match row.kind {
            RowKind::Fold { open: opens, .. } => open = opens.then_some(true),
            RowKind::Routine { folds: true, open: opens, .. } => open = opens.then_some(false),
            RowKind::TurnEnd { .. }
            | RowKind::User { .. }
            | RowKind::Queued { .. }
            | RowKind::Member { .. }
            | RowKind::Routine { .. }
            | RowKind::Handoff { .. }
            | RowKind::Fork { .. }
            | RowKind::Moved { .. } => open = None,
            _ => {
                if let Some(fold) = open {
                    inside.insert(row.id.clone(), fold);
                }
            }
        }
    }
    inside
}

/// Marks each message of the user's, queued ones too, or of another sender's, that is right under
/// one of the same sender's.
fn mark_own_runs(shown: &mut [Cow<'_, Row>]) {
    let sender = |row: &Row| match &row.kind {
        RowKind::User { avatar, sender, sender_bot, .. } => {
            Some((*avatar, sender.thread_id.clone(), sender_bot.as_ref().map(|bot| bot.bot_id.clone())))
        }
        RowKind::Queued { .. } => Some((MessageAvatar::None, String::new(), None)),
        _ => None,
    };
    for index in 1..shown.len() {
        let Some(above) = sender(&shown[index - 1]) else { continue };
        if sender(&shown[index]) != Some(above) {
            continue;
        }
        if let RowKind::User { after_own, .. } | RowKind::Queued { after_own, .. } = &mut shown[index].to_mut().kind {
            *after_own = true;
        }
    }
}

/// Marks the first and the last bubble of each run of one speaker's, which another speaker's
/// bubble, a message of the user's, the time or a line ends.
fn mark_runs(shown: &mut [Cow<'_, Row>]) {
    let speaker =
        |row: &Row| row.bubble.as_ref().map(|bubble| bubble.member.as_ref().map(|member| member.bot_id.clone()));
    let mut run: Option<(Option<String>, usize)> = None;
    let mut ends = Vec::new();
    for (index, row) in shown.iter_mut().enumerate() {
        let breaks = matches!(row.kind, RowKind::User { .. } | RowKind::Queued { .. } | RowKind::Fold { .. })
            || across(&row.kind);
        let Some(who) = speaker(row) else {
            if breaks && let Some((_, last)) = run.take() {
                ends.push(last);
            }
            continue;
        };
        match &mut run {
            Some((current, last)) if *current == who => *last = index,
            _ => {
                if let Some((_, last)) = run.replace((who, index)) {
                    ends.push(last);
                }
                if let Some(bubble) = &mut row.to_mut().bubble {
                    bubble.first = true;
                }
            }
        }
    }
    ends.extend(run.map(|(_, last)| last));
    for index in ends {
        if let Some(bubble) = &mut shown[index].to_mut().bubble {
            bubble.last = true;
        }
    }
}

/// Puts the fold right under a member's name beside it, as the working line was before the turn
/// did anything.
fn mark_at_names(shown: &mut [Cow<'_, Row>]) {
    for index in 1..shown.len() {
        let RowKind::Member { name, .. } = &shown[index - 1].kind else { continue };
        if !matches!(shown[index].kind, RowKind::Fold { .. }) {
            continue;
        }
        let name = name.clone();
        let work = shown[index + 1..].iter().take_while(|row| row.in_fold).count();
        for row in &mut shown[index - 1..=index + work] {
            row.to_mut().at_name = Some(name.clone());
        }
    }
}

/// A closed fold, or the last call an open one shows, keeps the gap under its words, unless the
/// time or a line comes next, which keeps its own room. One beside a name doesn't: the member's
/// face reaches under it.
fn mark_gaps_below(shown: &mut [Cow<'_, Row>]) {
    for index in 0..shown.len() {
        let ends_work = match shown[index].kind {
            RowKind::Fold { open, .. } => !open && shown[index].at_name.is_none(),
            RowKind::Tool { .. } | RowKind::Group { .. } | RowKind::Thinking { .. } | RowKind::Prose { .. } => {
                shown[index].in_fold && shown.get(index + 1).is_none_or(|next| !next.in_fold)
            }
            _ => false,
        };
        if ends_work && shown.get(index + 1).is_none_or(|next| !across(&next.kind)) {
            shown[index].to_mut().gap_below = true;
        }
    }
}

/// A row right under the time, a line, as a bot's "Updated description", or the work that keeps
/// the gap under it keeps no gap of its own above it, so that what is above stands as far from it
/// as it means to. A waiting message gives its room to the working line while one stands above it.
fn mark_under_lines(shown: &mut [Cow<'_, Row>]) {
    for index in 1..shown.len() {
        let above = &shown[index - 1];
        if !across(&above.kind) && !above.gap_below {
            continue;
        }
        shown[index].to_mut().under_line = true;
    }
}

/// Marks the lines across a chat, which stand further apart.
fn mark_apart(shown: &mut [Cow<'_, Row>]) {
    for row in shown.iter_mut() {
        let line = matches!(
            row.kind,
            RowKind::Compaction { .. } | RowKind::ServerNote { .. } | RowKind::Routine { .. } | RowKind::Moved { .. }
        );
        if line {
            row.to_mut().apart = true;
        }
    }
}

/// A page's card shows only where it was last saved; before that it is a line that says so.
fn supersede_pages(shown: &mut [Cow<'_, Row>]) {
    let mut latest = HashSet::new();
    for row in shown.iter_mut().rev() {
        let RowKind::Page { slug, title, .. } = &row.kind else { continue };
        if latest.insert(slug.clone()) {
            continue;
        }
        let label = format!("Updated page · {title}");
        row.to_mut().kind = RowKind::Compaction { label };
    }
}

/// The member's turn each item is of, by the id of the `MemberTurn` item that starts it.
fn member_turns(items: &[Item]) -> HashMap<&str, &str> {
    let mut turn = None;
    let mut turns = HashMap::new();
    for item in items {
        match item.kind {
            ItemKind::MemberTurn { .. } => turn = Some(item.id.as_str()),
            ItemKind::User { .. } => turn = None,
            _ => {}
        }
        if let Some(turn) = turn {
            turns.insert(item.id.as_str(), turn);
        }
    }
    turns
}

/// The time above a chat's first message, and above one that comes an hour or more after the one
/// before it or on another day. Returns when a message sent from then on gets one too.
fn put_times(shown: &mut Vec<Cow<'_, Row>>, by_id: &HashMap<&str, &Item>, in_folds: &HashMap<String, bool>) -> f64 {
    const PAUSE: f64 = 60.0 * 60.0;
    let day = |at: f64| {
        chrono::DateTime::from_timestamp(at as i64, 0).map(|time| time.with_timezone(&chrono::Local).date_naive())
    };
    let next_day = |at: f64| {
        let midnight = day(at)?.succ_opt()?.and_hms_opt(0, 0, 0)?;
        midnight.and_local_timezone(chrono::Local).earliest().map(|time| time.timestamp() as f64)
    };
    let mut before: Option<f64> = None;
    let mut index = 0;
    while index < shown.len() {
        let row = &shown[index];
        let starts = !row.nested
            && !in_folds.contains_key(&row.id)
            && match &row.kind {
                _ if row.bubble.is_some() => row.bubble.as_ref().is_some_and(|bubble| !bubble.joins_above),
                kind => matches!(
                    kind,
                    RowKind::User { .. }
                        | RowKind::Routine { .. }
                        | RowKind::Page { .. }
                        | RowKind::Compaction { .. }
                        | RowKind::Member { .. }
                ),
            };
        let Some(at) = by_id.get(row.item.as_str()).map(|item| item.created_at).filter(|_| starts) else {
            index += 1;
            continue;
        };
        let apart = before.is_none_or(|before| at - before >= PAUSE || day(at) != day(before));
        before = Some(at);
        if apart {
            let id = format!("{}/time", row.item);
            let label = super::clock::chat_time(at, motile_protocol::now(), &chrono::Local);
            let kind = RowKind::Time { at, label };
            let time = Row {
                id,
                item: row.item.clone(),
                nested: false,
                kind,
                after: None,
                bubble: None,
                under_line: false,
                in_fold: false,
                gap_below: false,
                apart: false,
                under_bubble: false,
                at_name: None,
            };
            shown.insert(index, Cow::Owned(time));
            index += 1;
        }
        index += 1;
    }
    before.map_or(0.0, |before| next_day(before).map_or(before + PAUSE, |next| next.min(before + PAUSE)))
}

/// A message's text with the side chats it pointed at before side chats were links, linked after it.
fn with_side_chats(text: &str, side_chats: &[SideChatMention]) -> String {
    let links: Vec<String> =
        side_chats.iter().map(|side_chat| thread_links::link(None, &side_chat.thread_id, &side_chat.title)).collect();
    match (text.is_empty(), links.is_empty()) {
        (_, true) => text.to_string(),
        (true, false) => links.join(" "),
        (false, false) => format!("{text}\n{}", links.join(" ")),
    }
}

const COLLAPSED_LENGTH: u32 = 600;
const COLLAPSED_LINES: usize = 8;

/// Whether a message is long enough to be shown cut: its text as it reads, each skill by its label.
pub fn collapses(text: &str, skills: &[SkillChip]) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let length = skills
        .iter()
        .fold(markdown::utf16_len(text), |length, chip| length + markdown::utf16_len(&chip.label) - chip.len);
    length > COLLAPSED_LENGTH || text.trim_end().lines().count() > COLLAPSED_LINES
}

fn render_markdown(item: &Item, text: &str, mut streaming: Option<&mut HashMap<String, Incremental>>) -> Vec<Row> {
    let shown: Vec<&str> = item.media.iter().map(|media| media.src.as_str()).collect();
    let blocks = markdown::parse_in(text, &shown, &item.files);
    let mut rows = Vec::with_capacity(blocks.len());
    for (index, block) in blocks.into_iter().enumerate() {
        let id = format!("{}/{index}", item.id);
        let kind = match block {
            Block::Prose(mut prose) => {
                colour_paras(&id, &mut prose, &mut streaming);
                RowKind::Prose { prose }
            }
            Block::Code { language, code } => {
                let spans = colour(&id, &language, &code, &mut streaming);
                RowKind::Code { language, code, spans }
            }
            Block::Ui { code, closed } => RowKind::Ui { ui: UiRow::new(code, closed || streaming.is_none()) },
            Block::Image { src, alt } => {
                let Some(media) = item.media.iter().find(|media| media.src == src) else { continue };
                let name = file_name(&src).to_string();
                if media.file {
                    RowKind::File { media: media.id.clone(), size: media.size, alt, name }
                } else {
                    RowKind::Media {
                        media: media.id.clone(),
                        video: media.video,
                        width: shown_size(media).map(|size| size.0),
                        height: shown_size(media).map(|size| size.1),
                        size: media.size,
                        alt,
                        name,
                        poster: media.poster.clone(),
                    }
                }
            }
        };
        rows.push(Row {
            id,
            item: item.id.clone(),
            nested: false,
            kind,
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        });
    }
    rows
}

/// The item's message as its rows show it, for what is highlighted in it.
pub fn message<'a>(item: &Item, rows: &'a [Row]) -> Message<'a> {
    let written = item.message().unwrap_or_default().into_owned();
    if let ItemKind::User { .. } = &item.kind {
        let whole =
            Source { start: 0, len: markdown::utf16_len(&written), from: 0, to: written.len() as u32, exact: true };
        let shown = rows.iter().map(|row| match &row.kind {
            RowKind::User { text, .. } => Shown { text, code: false, sources: vec![whole.clone()] },
            _ => Shown { text: "", code: false, sources: Vec::new() },
        });
        return Message { rows: shown.collect(), written };
    }
    let files: Vec<&str> = item.media.iter().map(|media| media.src.as_str()).collect();
    let mut blocks = markdown::sources_in(&written, &files, &item.files);
    let shown = rows.iter().map(|row| {
        let block = row.id.rsplit('/').next().and_then(|index| index.parse::<usize>().ok());
        let sources = block.and_then(|block| blocks.get_mut(block)).map(std::mem::take).unwrap_or_default();
        match &row.kind {
            RowKind::Prose { prose } => Shown { text: &prose.text, code: false, sources },
            RowKind::Code { code, .. } => Shown { text: code, code: true, sources },
            _ => Shown { text: "", code: false, sources: Vec::new() },
        }
    });
    Message { rows: shown.collect(), written }
}

fn mark_highlights(rows: &mut [Row], item: &Item) {
    if item.highlights.is_empty() {
        return;
    }
    let marks = crate::highlights::marks(&message(item, rows), &item.highlights);
    for (row, marks) in rows.iter_mut().zip(marks) {
        if let RowKind::Prose { prose: Prose { highlights, .. } } | RowKind::User { highlights, .. } = &mut row.kind {
            *highlights = marks;
        }
    }
}

fn colour_paras(id: &str, prose: &mut Prose, streaming: &mut Option<&mut HashMap<String, Incremental>>) {
    for (index, para) in prose.paras.iter_mut().enumerate() {
        let ParaKind::Pre { language, code, spans, .. } = &mut para.kind else { continue };
        *spans = colour(&format!("{id}/{index}"), language, code, streaming);
    }
}

/// Highlights streaming code as it grows; other code only if it has been highlighted before.
fn colour(
    key: &str,
    language: &str,
    code: &str,
    streaming: &mut Option<&mut HashMap<String, Incremental>>,
) -> Option<Spans> {
    match streaming {
        Some(streaming) => {
            let highlighter = streaming.entry(key.to_string()).or_insert_with(|| Incremental::new(language));
            Some(highlighter.advance(code))
        }
        None => highlight::cached(language, code),
    }
}

pub fn file_name(path: &str) -> &str {
    motile_protocol::paths::file_name(path)
}

/// Every file an edit of several changes, a line each, as allowing it allows them all.
fn changed_files(input: &Value, cwd: &str) -> Option<String> {
    let changes = input["changes"].as_array().filter(|changes| changes.len() > 1)?;
    let mut paths: Vec<String> = Vec::new();
    for path in changes.iter().filter_map(|change| change["path"].as_str()).map(|path| short_path(path, cwd)) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Some(paths.join("\n"))
}

/// What an agent asks to be allowed, and why when it says.
fn permissions(input: &Value) -> Option<String> {
    let asked = match &input["permissions"] {
        Value::Null => String::new(),
        Value::Array(asked) => asked.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        asked => serde_json::to_string_pretty(asked).unwrap_or_default(),
    };
    let lines = [input["description"].as_str().unwrap_or_default(), &asked];
    Some(lines.into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")).filter(|all| !all.is_empty())
}

/// The path as the user thinks of it: relative to the thread's folder when inside it.
fn short_path(path: &str, cwd: &str) -> String {
    if motile_protocol::paths::is_windows(cwd) {
        let relative = motile_protocol::paths::relative(path, cwd).filter(|relative| !relative.is_empty());
        return relative.unwrap_or_else(|| path.to_string());
    }
    match path.strip_prefix(cwd).and_then(|rest| rest.strip_prefix('/')) {
        Some(relative) if !cwd.is_empty() => relative.to_string(),
        _ => path.to_string(),
    }
}

pub(crate) fn language_of(path: &str) -> String {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((_, extension)) => extension.to_lowercase(),
        None => name.to_lowercase(),
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.len() == text.trim().len() { line.to_string() } else { format!("{line} …") }
}

fn diff(old: &str, new: &str) -> String {
    let removed = old.lines().map(|line| format!("-{line}"));
    let added = new.lines().map(|line| format!("+{line}"));
    removed.chain(added).collect::<Vec<_>>().join("\n")
}

fn runs_a_command(tool: &Tool) -> bool {
    tool.parts.first().is_some_and(|part| part.kind == PartKind::Command)
}

/// `at` is when the call started. A call that started an agent runs for as long as that agent.
fn describe(call: &ToolCall, cwd: &str, at: f64) -> Tool {
    let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
    let text = |key: &str| input[key].as_str().unwrap_or_default().to_string();
    let status = call.agent.as_ref().map_or(call.status, |agent| agent.status);
    let running = status == ToolStatus::Running;
    let workflow = call.agent.as_ref().and_then(|agent| agent.workflow.as_ref());
    let verb = |doing: &str, did: &str| if running { doing.to_string() } else { did.to_string() };
    let path = short_path(&text("file_path"), cwd);
    let asked = if call.name == QUESTION_TOOL { answered(&input, call.output.as_deref()) } else { Vec::new() };

    let given = |input: Option<ToolPart>| -> Vec<ToolPart> {
        input.into_iter().chain(tool_parts::result(call, &text("file_path"))).collect()
    };

    let (icon, verb, target, parts) = match call.name.as_str() {
        "Bash" => {
            let command = text("command");
            ("terminal", verb("Running", "Ran"), first_line(&command), tool_parts::command(call, COMMAND, &command))
        }
        "PowerShell" => {
            let command = text("command");
            (
                "terminal",
                verb("Running", "Ran"),
                first_line(&command),
                tool_parts::command(call, "powershell", &command),
            )
        }
        "Read" => ("file", verb("Reading", "Read"), path, given(None)),
        "Write" => {
            let content = ToolPart::code(&language_of(&text("file_path")), &text("content"));
            ("edit", verb("Writing", "Wrote"), path, given(content))
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => {
            let changes = match (input["edits"].as_array(), input["changes"].as_array()) {
                (Some(edits), _) => edits
                    .iter()
                    .map(|edit| {
                        diff(
                            edit["old_string"].as_str().unwrap_or_default(),
                            edit["new_string"].as_str().unwrap_or_default(),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                // Codex says what it changed as diffs, one for each file.
                (None, Some(changes)) => {
                    changes.iter().filter_map(|change| change["diff"].as_str()).collect::<Vec<_>>().join("\n")
                }
                (None, None) => diff(&text("old_string"), &text("new_string")),
            };
            ("edit", verb("Editing", "Edited"), path, given(ToolPart::diff(&changes)))
        }
        "Grep" | "Glob" => ("search", verb("Searching for", "Searched for"), text("pattern"), given(None)),
        "WebSearch" => ("web", verb("Searching the web for", "Searched the web for"), text("query"), given(None)),
        "WebFetch" => ("web", verb("Fetching", "Fetched"), text("url"), given(ToolPart::text(&text("prompt")))),
        "Task" | "Agent" => (
            "agent",
            verb("Running an agent:", "Ran an agent:"),
            text("description"),
            given(ToolPart::text(&text("prompt"))),
        ),
        "mcp__motile__list_accounts" => ("tool", verb("Listing", "Listed"), "the accounts".to_string(), given(None)),
        "mcp__motile__use_limit_reset" => ("tool", verb("Using", "Used"), "a limit reset".to_string(), given(None)),
        "mcp__motile__use_screen" => {
            let verb = verb("Connecting to the screen", "Connected to the screen");
            ("screen", verb, String::new(), given(None))
        }
        "mcp__motile__agent_status" => {
            let waits = input["wait"].as_bool().unwrap_or(false);
            let (doing, did) = if waits { ("Waiting for", "Waited for") } else { ("Checking on", "Checked on") };
            let count = input["ids"].as_array().map_or(0, Vec::len);
            let target = if count == 1 { "an agent".to_string() } else { format!("{count} agents") };
            ("tool", verb(doing, did), target, given(None))
        }
        "mcp__motile__ask_bot" => {
            let output: Value =
                call.output.as_deref().and_then(|output| serde_json::from_str(output).ok()).unwrap_or_default();
            let bot = output["bot"]["name"].as_str().map_or_else(|| text("bot"), str::to_string);
            ("agent", verb("Asking", "Asked"), bot, given(ToolPart::text(&text("question"))))
        }
        "mcp__motile__message_agent" => {
            ("tool", verb("Messaging", "Messaged"), "an agent".to_string(), given(ToolPart::text(&text("text"))))
        }
        "mcp__motile__answer_agent" => {
            let answers = ToolPart::arguments(&input["answers"]);
            ("question", verb("Answering", "Answered"), "an agent".to_string(), given(answers))
        }
        "mcp__motile__stop_agent" => ("tool", verb("Stopping", "Stopped"), "an agent".to_string(), given(None)),
        "Workflow" => {
            let name = workflow.map_or_else(|| text("name"), |workflow| workflow_name(call, workflow));
            let arguments = ToolPart::arguments(&input["args"]);
            ("agent", verb("Running a workflow:", "Ran a workflow:"), name, given(arguments))
        }
        PLAN_TOOL => ("todo", verb("Proposing", "Proposed"), "a plan".to_string(), given(None)),
        QUESTION_TOOL => {
            let questions = asked.iter().map(|asked| asked.question.as_str()).collect::<Vec<_>>().join(" · ");
            let answers: Vec<&str> = asked.iter().filter_map(|asked| asked.answer.as_deref()).collect();
            let answer = match (answers.is_empty(), status) {
                (false, _) => answers.join(" · "),
                (true, ToolStatus::Failed) => "Skipped".to_string(),
                (true, _) => String::new(),
            };
            ("question", questions, answer, Vec::new())
        }
        "Monitor" => {
            let watched = Some(text("description")).filter(|description| !description.is_empty());
            let target = watched.unwrap_or_else(|| first_line(&text("command")));
            (
                "watch",
                verb("Starting to watch", "Started watching"),
                target,
                given(ToolPart::command(COMMAND, &text("command"))),
            )
        }
        "TodoWrite" => {
            let todos = input["todos"].as_array().map(Vec::as_slice).unwrap_or_default();
            let lines: Vec<String> = todos
                .iter()
                .map(|todo| {
                    let mark = match todo["status"].as_str() {
                        Some("completed") => "☑",
                        Some("in_progress") => "◐",
                        _ => "☐",
                    };
                    format!("{mark} {}", todo["content"].as_str().unwrap_or_default())
                })
                .collect();
            ("todo", verb("Updating", "Updated"), "the plan".to_string(), given(ToolPart::text(&lines.join("\n"))))
        }
        name if name.starts_with(computer_use::TOOL_PREFIX) => {
            let described = computer_use::describe(&name[computer_use::TOOL_PREFIX.len()..], &input);
            ("screen", verb(&described.doing, &described.did), described.target, given(ToolPart::arguments(&input)))
        }
        name => {
            let (verb_text, target) = match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
                Some((server, tool)) => (verb("Using", "Used"), format!("{server}: {tool}")),
                None => (verb("Using", "Used"), name.to_string()),
            };
            ("tool", verb_text, target, given(ToolPart::arguments(&input)))
        }
    };

    Tool {
        name: call.name.clone(),
        icon,
        verb,
        target,
        status,
        parts,
        started_at: running.then_some(at),
        asked,
        images: Vec::new(),
        cut: call.cut,
    }
}

/// The questions a call asked, each with the answer its server kept, or for a call from before it
/// kept them, the one Claude Code's result names: `"<question>"="<answer>"`.
fn answered(input: &Value, output: Option<&str>) -> Vec<Answered> {
    let asked = input["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
    asked
        .iter()
        .filter_map(|question| question["question"].as_str())
        .map(|question| {
            let kept = input["answers"][question].as_str().map(str::to_string);
            let named = || {
                let after = output?.split_once(&format!("\"{question}\"=\""))?.1;
                let end = after.find("\", \"").or_else(|| after.rfind("\"."))?;
                Some(after[..end].to_string())
            };
            let answer = kept.or_else(named).filter(|answer| !answer.trim().is_empty());
            Answered { question: question.split_whitespace().collect::<Vec<_>>().join(" "), answer }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::{AgentNotice, CONTINUE_PROMPT, Highlight, NoticeEvent, SEND_TO_USER_TOOL};

    #[test]
    fn a_model_that_runs_is_named_though_its_server_doesnt_list_it() {
        let listed: ModelInfo = serde_json::from_value(serde_json::json!({
            "id": "claude-opus-5-6", "name": "Claude Opus 5.6", "agent": "claude", "efforts": [], "default_effort": null,
        }))
        .unwrap();
        let running = ["claude-opus-5-6", "claude-opus-5-5"].map(String::from);
        let names = short_model_names([&listed].into_iter(), running.iter());
        let expected = [("claude-opus-5-5", "Opus 5.5"), ("claude-opus-5-6", "Opus 5.6")];
        assert_eq!(names, HashMap::from(expected.map(|(id, name)| (id.to_string(), name.to_string()))));
    }

    #[test]
    fn a_models_short_name_leaves_its_maker_out() {
        let short = |name| short_model_name(name);
        assert_eq!(short("Claude Opus 5.5").as_deref(), Some("Opus 5.5"));
        assert_eq!(short("GPT-6.1-Sol").as_deref(), Some("6.1-Sol"));
        assert_eq!(short("Gemini 4 Neon").as_deref(), Some("4 Neon"));
        assert_eq!(short("Orchestrator (Carbon)").as_deref(), Some("Orchestrator: Carbon"));
        assert_eq!(short("Haiku"), None);
    }

    fn item(id: &str, seq: u64, kind: ItemKind) -> Item {
        Item {
            id: id.to_string(),
            seq,
            rev: seq + 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind,
        }
    }

    fn said(text: &str) -> ItemKind {
        ItemKind::User {
            text: text.into(),
            attachments: Vec::new(),
            skills: Vec::new(),
            context: None,
            programs: Vec::new(),
            by: Actor::Unknown,
            side_chats: Vec::new(),
        }
    }

    fn sent(id: &str, seq: u64, text: &str, by: Actor) -> Item {
        let mut message = item(id, seq, said(text));
        if let ItemKind::User { by: sender, .. } = &mut message.kind {
            *sender = by;
        }
        message
    }

    fn agent(agent: Agent) -> Actor {
        Actor::Agent {
            thread_id: "lead".into(),
            agent,
            account: "a".into(),
            model: "opus".into(),
            effort: Some("high".into()),
            server: None,
        }
    }

    fn summary() -> motile_protocol::wire::TurnSummary {
        motile_protocol::wire::TurnSummary::default()
    }

    fn assistant(id: &str, seq: u64, text: &str) -> Item {
        item(id, seq, ItemKind::Assistant { text: text.to_string() })
    }

    fn tool(name: &str, input: Value, status: ToolStatus) -> Tool {
        let call = ToolCall {
            id: "t".into(),
            name: name.into(),
            input: input.to_string(),
            output: None,
            status,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        describe(&call, "/srv/api", 0.0)
    }

    fn apply(rows: &mut Vec<Row>, splice: Splice) {
        rows.splice(splice.start..splice.start + splice.remove, splice.rows);
    }

    #[test]
    fn a_message_an_agent_sent_shows_its_avatar_and_the_users_own_none() {
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            sent("a", 0, "Look over greet.py", agent(Agent::Codex)),
            sent("b", 1, "Look over greet.py", agent(Agent::Claude)),
            sent("d", 3, "Look over greet.py", Actor::device("mac")),
            sent("e", 4, "Look over greet.py", Actor::Unknown),
        ]);

        let avatars: Vec<Value> =
            transcript.rows().iter().map(|row| serde_json::to_value(row).unwrap()["avatar"].clone()).collect();
        assert_eq!(avatars, [serde_json::json!("codex"), serde_json::json!("claude"), Value::Null, Value::Null]);
        let senders: Vec<Value> =
            transcript.rows().iter().map(|row| serde_json::to_value(row).unwrap()["sender"].clone()).collect();
        assert_eq!(
            senders,
            [
                serde_json::json!({"thread_id": "lead", "account": "a", "model": "opus", "effort": "high", "note": "Started this thread"}),
                serde_json::json!({"thread_id": "lead", "account": "a", "model": "opus", "effort": "high", "note": ""}),
                Value::Null,
                Value::Null,
            ]
        );
    }

    #[test]
    fn a_message_the_server_sent_is_a_line_that_opens_onto_what_the_agent_read() {
        let server = |reason| Actor::Server { reason };
        let dialog =
            "A password dialog opened on this server's screen, which says: “security wants to use your keychain.”";
        let moved = "This thread moved here from studio with your work. Go on with your task.";
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            sent("a", 0, CONTINUE_PROMPT, server(ServerReason::Restart)),
            item("t1", 1, ItemKind::TurnEnd { summary: summary() }),
            sent("b", 2, CONTINUE_PROMPT, server(ServerReason::Limit)),
            item("t2", 3, ItemKind::TurnEnd { summary: summary() }),
            sent("c", 4, dialog, server(ServerReason::Dialog)),
            item("t3", 5, ItemKind::TurnEnd { summary: summary() }),
            sent("d", 6, CONTINUE_PROMPT, server(ServerReason::Unknown)),
            item("t4", 7, ItemKind::TurnEnd { summary: summary() }),
            sent("e", 8, moved, server(ServerReason::Moved)),
            item("t5", 9, ItemKind::TurnEnd { summary: summary() }),
            sent("f", 10, CONTINUE_PROMPT, server(ServerReason::SwitchedAccounts)),
        ]);
        let notes = |transcript: &Transcript| -> Vec<(String, String, NoteTone, bool)> {
            let notes = transcript.rows().iter().filter_map(|row| match &row.kind {
                RowKind::ServerNote { label, icon, tone, open, .. } => {
                    Some((label.clone(), icon.to_string(), *tone, *open))
                }
                _ => None,
            });
            notes.collect()
        };
        let note = |label: &str, icon: &str, tone, open| (label.to_string(), icon.to_string(), tone, open);
        assert_eq!(
            notes(&transcript),
            [
                note("Server restarted", "restart", NoteTone::Warning, false),
                note("Usage limit reset", "limit", NoteTone::Success, false),
                note("A dialog popped up", "dialog", NoteTone::Warning, false),
                note("Told to continue", "continue", NoteTone::Success, false),
                note("Told to continue", "continue", NoteTone::Success, false),
                note("Switched accounts at the usage limit", "limit", NoteTone::Success, false),
            ]
        );
        assert!(!transcript.rows().iter().any(|row| matches!(row.kind, RowKind::User { .. } | RowKind::Prose { .. })));

        transcript.toggle("c/0");
        assert_eq!(notes(&transcript)[2], note("A dialog popped up", "dialog", NoteTone::Warning, true));
        let opens_screen = |id: &str| {
            transcript
                .rows()
                .iter()
                .any(|row| row.id == id && matches!(row.kind, RowKind::ServerNote { opens_screen: true, .. }))
        };
        assert!(opens_screen("c/0") && !opens_screen("a/0"));
        let under: Vec<&Row> = transcript.rows().iter().filter(|row| row.item == "c" && row.id != "c/0").collect();
        assert!(
            matches!(under[0].kind, RowKind::ShowScreen),
            "the open note starts with the button that shows the screen"
        );
        assert!(
            matches!(under.last().map(|row| &row.kind), Some(RowKind::FoldEnd)),
            "the open note ends with a line, as an open fold does"
        );
        let read: Vec<String> = transcript
            .rows()
            .iter()
            .filter(|row| row.item == "c" && row.id != "c/0")
            .filter_map(|row| match &row.kind {
                RowKind::Prose { prose } => Some(prose.text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(read.len(), 1);
        assert!(read[0].starts_with("The server told the agent:"));
        assert!(read[0].contains("A password dialog opened on this server's screen"));
    }

    #[test]
    fn a_message_shows_its_images_and_videos_and_offers_its_other_files() {
        use motile_protocol::wire::Media;
        let attachments = vec![
            "/up/1/shot.png".to_string(),
            "/up/2/notes.txt".to_string(),
            "/up/3/demo.mov".to_string(),
            "/up/4/old.txt".to_string(),
        ];
        let media = |id: &str, src: &str, video, poster: Option<&str>| Media {
            id: id.into(),
            src: src.into(),
            video,
            file: id.ends_with(".txt"),
            size: 10,
            width: None,
            height: None,
            poster: poster.map(str::to_string),
        };
        let mut message = item(
            "u",
            0,
            ItemKind::User {
                text: "Look".into(),
                attachments,
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            },
        );
        message.media = vec![
            media("abc.png", "/up/1/shot.png", false, None),
            media("bcd.txt", "/up/2/notes.txt", false, None),
            media("def.mov", "/up/3/demo.mov", true, Some("fed.jpg")),
        ];
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![message]);

        let row = serde_json::to_value(&transcript.rows()[0]).unwrap();
        assert_eq!(
            row["attachments"],
            serde_json::json!([
                { "name": "shot.png", "media": "abc.png", "size": 10 },
                { "name": "notes.txt", "media": "bcd.txt", "file": true, "size": 10 },
                { "name": "demo.mov", "media": "def.mov", "video": true, "poster": "fed.jpg", "size": 10 },
                { "name": "old.txt" },
            ])
        );
    }

    #[test]
    fn an_image_the_server_kept_is_a_row_with_its_size_and_any_other_is_its_text() {
        use motile_protocol::wire::Media;
        let mut reply = assistant("a", 0, "Done:\n\n![The page](/tmp/shots/page.png)\n\n![Gone](/tmp/gone.png)");
        let kept = Media {
            id: "abc.png".into(),
            src: "/tmp/shots/page.png".into(),
            video: false,
            file: false,
            size: 2048,
            width: Some(640),
            height: Some(400),
            poster: None,
        };
        reply.media = vec![kept];
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![reply]);

        let rows = transcript.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[1].kind,
            RowKind::Media {
                media: "abc.png".into(),
                video: false,
                width: Some(640),
                height: Some(400),
                size: 2048,
                alt: "The page".into(),
                name: "page.png".into(),
                poster: None,
            }
        );
        assert!(
            matches!(&rows[2].kind, RowKind::Prose { prose, .. } if prose.text == "Gone" && prose.links.is_empty())
        );
        assert_eq!(serde_json::to_value(&rows[1]).unwrap()["kind"], "media");
    }

    #[test]
    fn a_small_svg_is_shown_enlarged_and_a_small_picture_at_its_size() {
        use motile_protocol::wire::Media;
        let media = |id: &str, width, height| Media {
            id: id.into(),
            src: id.into(),
            video: false,
            file: false,
            size: 300,
            width: Some(width),
            height: Some(height),
            poster: None,
        };
        let mut reply = assistant("a", 0, "![](icon.svg)\n\n![](wide.svg)\n\n![](large.svg)\n\n![](tiny.png)");
        reply.media = vec![
            media("icon.svg", 24, 24),
            media("wide.svg", 32, 8),
            media("large.svg", 300, 100),
            media("tiny.png", 16, 16),
        ];
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![reply]);

        let sizes: Vec<_> = transcript
            .rows()
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::Media { width, height, .. } => Some((width.unwrap(), height.unwrap())),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [(64, 64), (64, 16), (300, 100), (16, 16)]);
    }

    #[test]
    fn the_images_a_tool_call_showed_its_agent_come_with_its_row() {
        use motile_protocol::wire::Media;
        let input = serde_json::json!({ "file_path": "/tmp/shot.png" }).to_string();
        let call = ToolCall {
            id: "t".into(),
            name: "Read".into(),
            input,
            output: None,
            status: ToolStatus::Succeeded,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        let mut read = item("t", 0, ItemKind::Tool { call });
        read.media = vec![Media {
            id: "abc.png".into(),
            src: "image-1.png".into(),
            video: false,
            file: false,
            size: 2048,
            width: Some(640),
            height: Some(400),
            poster: None,
        }];
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![read]);

        let rows = transcript.rows();
        let [Row { kind: RowKind::Tool { tool }, .. }] = rows else { panic!("{rows:?}") };
        let shown = ToolImage {
            media: "abc.png".into(),
            name: "image-1.png".into(),
            width: Some(640),
            height: Some(400),
            size: 2048,
        };
        assert_eq!(tool.images, vec![shown]);
    }

    #[test]
    fn a_web_address_in_a_user_message_is_a_link() {
        let message = item("u", 0, said("Open https://motile.app now"));
        let mut transcript = Transcript::new("");
        transcript.upsert(message, false);

        let RowKind::User { links, .. } = &transcript.rows()[0].kind else { panic!("expected a user row") };
        assert_eq!(links, &[markdown::Link { start: 5, len: 18, url: "https://motile.app".into() }]);
    }

    #[test]
    fn a_file_the_reply_sends_is_a_row_to_download_it_from() {
        use motile_protocol::wire::Media;
        let mut reply = assistant("a", 0, "Here it is: ![The report](/tmp/out/report.pdf)");
        reply.media = vec![Media {
            id: "abc.pdf".into(),
            src: "/tmp/out/report.pdf".into(),
            video: false,
            file: true,
            size: 4096,
            width: None,
            height: None,
            poster: None,
        }];
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![reply]);

        let rows = transcript.rows();
        assert_eq!(
            rows[1].kind,
            RowKind::File { media: "abc.pdf".into(), size: 4096, alt: "The report".into(), name: "report.pdf".into() }
        );
        assert_eq!(serde_json::to_value(&rows[1]).unwrap()["kind"], "file");
    }

    #[test]
    fn prose_and_tool_rows_know_what_is_right_above_them() {
        let long = "word ".repeat(900);
        let reply = format!(
            "Intro\n\n```rust\nfn a() {{}}\n```\n\n## After code\n\n{long}\n\n## After a cut\n\n| A |\n|---|\n| 1 |"
        );
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Hi")),
            assistant("a", 1, &reply),
            assistant("b", 2, "The next message"),
            call("t", 3, "Read", serde_json::json!({ "file_path": "/srv/api/hello.py" }), ToolStatus::Succeeded),
            assistant("c", 4, "## After a tool call"),
        ]);

        let prose: Vec<(&str, Option<After>)> = transcript
            .rows()
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::Prose { prose } => Some((prose.text.split('\n').next().unwrap_or_default(), row.after)),
                _ => None,
            })
            .collect();
        assert_eq!(
            prose,
            vec![
                ("Intro", None),
                ("After code", Some(After::Code)),
                ("After a cut", Some(After::Prose)),
                ("The next message", Some(After::Table)),
                ("After a tool call", Some(After::Work)),
            ]
        );
        let cut = transcript.rows().iter().find(|row| row.id == "a/3").unwrap();
        assert_eq!(serde_json::to_value(cut).unwrap()["after"], "prose");
        let tool = transcript.rows().iter().find(|row| row.id == "t/0").unwrap();
        assert_eq!(tool.after, Some(After::Prose));
    }

    #[test]
    fn a_long_message_is_shown_cut() {
        let collapsible = |text: &str, skills: Vec<SkillMention>| {
            let mut transcript = Transcript::new("");
            let message = ItemKind::User {
                text: text.into(),
                attachments: vec!["/tmp/a/notes.txt".into()],
                skills,
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            };
            transcript.load(vec![item("u", 0, message)]);
            matches!(transcript.rows()[0].kind, RowKind::User { collapsible: true, .. })
        };
        let skill = || vec![SkillMention { name: "a-skill-with-a-long-name".into(), label: "Go".into() }];

        assert!(!collapsible("Short", Vec::new()));
        assert!(!collapsible(&"a".repeat(600), Vec::new()));
        assert!(collapsible(&"a".repeat(601), Vec::new()));
        assert!(!collapsible(&"line\n".repeat(8), Vec::new()));
        assert!(collapsible(&"line\n".repeat(9), Vec::new()));
        assert!(!collapsible(&"\n".repeat(20), Vec::new()), "only files");
        assert!(!collapsible(&format!("$a-skill-with-a-long-name {}", "a".repeat(590)), skill()));
    }

    #[test]
    fn streamed_text_only_replaces_the_rows_that_changed() {
        let mut transcript = Transcript::new("/srv/api");
        let mut shown: Vec<Row> = Vec::new();
        let user = item(
            "u",
            0,
            ItemKind::User {
                text: "Hi".into(),
                attachments: vec!["/tmp/a/notes.txt".into()],
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            },
        );
        apply(&mut shown, transcript.upsert(user, true).unwrap());
        apply(
            &mut shown,
            transcript.upsert(assistant("a", 1, "Intro\n\n```rust\nfn a() {}\n```\n\nOut"), true).unwrap(),
        );
        assert_eq!(shown.len(), 4);

        assert!(transcript.append_text("a", "ro", 9));
        let splice = transcript.refresh("a").unwrap();
        assert_eq!((splice.start, splice.remove, splice.rows.len()), (3, 1, 1), "only the last row is replaced");
        apply(&mut shown, splice);

        assert_eq!(shown, transcript.rows());
        assert!(matches!(&shown[0].kind, RowKind::User { attachments, .. } if attachments[0].name == "notes.txt"));
        assert!(matches!(&shown[3].kind, RowKind::Prose { prose, .. } if prose.text == "Outro"));
        assert_eq!(shown[3].id, "a/2");
        assert!(transcript.refresh("a").is_none(), "nothing changed, nothing to send");
    }

    #[test]
    fn streaming_code_is_highlighted_as_it_grows_and_stored_code_when_asked() {
        let mut live = Transcript::new("");
        live.upsert(assistant("a", 0, "```rust\nfn a() {}\n"), true);
        assert!(matches!(&live.rows()[0].kind, RowKind::Code { spans: Some(spans), .. } if !spans.is_empty()));

        let mut stored = Transcript::new("");
        stored.load(vec![assistant("b", 0, "```rust\nfn never_seen_before() {}\n```")]);
        assert!(matches!(&stored.rows()[0].kind, RowKind::Code { spans: None, .. }));
        let wanted = stored.unhighlighted(&["b/0".to_string()]);
        assert_eq!(wanted.len(), 1);
        let Uncoloured { row_id, para: None, language, code } = &wanted[0] else { panic!("a code row") };
        assert!(stored.set_spans(row_id, code, highlight::highlight(language, code)));
        assert!(stored.unhighlighted(&["b/0".to_string()]).is_empty());
        assert!(!stored.set_spans(row_id, "something else", Spans::default()));
    }

    fn pre_spans(row: &Row) -> Vec<Option<Spans>> {
        let (RowKind::Prose { prose } | RowKind::Thinking { prose }) = &row.kind else { panic!("expected prose") };
        let spans = prose.paras.iter().filter_map(|para| match &para.kind {
            ParaKind::Pre { spans, .. } => Some(spans.clone()),
            _ => None,
        });
        spans.collect()
    }

    #[test]
    fn code_inside_a_list_is_highlighted_while_streaming_and_when_asked() {
        let reply = "1. Run:\n\n   ```rust\n   fn listed_and_never_seen() {}\n   ```\n2. Done";
        let mut live = Transcript::new("");
        live.upsert(assistant("a", 0, reply), true);
        assert!(matches!(&pre_spans(&live.rows()[0])[..], [Some(spans)] if !spans.is_empty()));

        let mut stored = Transcript::new("");
        stored.load(vec![assistant("b", 0, &reply.replace("listed", "stored"))]);
        assert_eq!(pre_spans(&stored.rows()[0]), vec![None]);
        let wanted = stored.unhighlighted(&["b/0".to_string()]);
        let [Uncoloured { row_id, para: Some(para), language, code }] = &wanted[..] else { panic!("one paragraph") };
        assert_eq!(code, "fn stored_and_never_seen() {}");

        assert!(stored.set_para_spans(row_id, *para, "changed meanwhile", Spans::default()).is_none());
        let splice = stored.set_para_spans(row_id, *para, code, highlight::highlight(language, code)).unwrap();
        assert_eq!((splice.start, splice.remove), (0, 1));
        assert!(matches!(&pre_spans(&splice.rows[0])[..], [Some(spans)] if !spans.is_empty()));
        assert!(stored.unhighlighted(&["b/0".to_string()]).is_empty());
    }

    #[test]
    fn code_in_a_thought_is_highlighted_when_asked() {
        let text = "Like this:\n\n```rust\nfn thought_and_never_seen() {}\n```\n\n".to_string();
        let mut stored = Transcript::new("");
        stored.load(vec![item("t", 0, ItemKind::Thinking { text })]);
        let row_id = stored.rows()[0].id.clone();
        let wanted = stored.unhighlighted(std::slice::from_ref(&row_id));
        let [Uncoloured { para: Some(para), language, code, .. }] = &wanted[..] else { panic!("one paragraph") };
        assert_eq!(code, "fn thought_and_never_seen() {}");

        let splice = stored.set_para_spans(&row_id, *para, code, highlight::highlight(language, code)).unwrap();
        assert!(matches!(&pre_spans(&splice.rows[0])[..], [Some(spans)] if !spans.is_empty()));
    }

    #[test]
    fn an_item_that_arrives_late_goes_where_its_position_says() {
        let mut transcript = Transcript::new("");
        transcript.upsert(assistant("c", 2, "third"), false);
        transcript.upsert(assistant("a", 0, "first"), false);
        let splice = transcript.upsert(assistant("b", 1, "second"), false).unwrap();

        assert_eq!(splice.start, 1);
        let ids: Vec<&str> = transcript.rows().iter().map(|row| row.item.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }

    #[test]
    fn earlier_turns_are_let_go_whole_and_come_back_in_front() {
        let turn = |start: u64| {
            vec![
                item(&format!("u{start}"), start, said("Go on")),
                assistant(&format!("a{start}"), start + 1, "Done."),
                item(&format!("e{start}"), start + 2, ItemKind::TurnEnd { summary: Default::default() }),
            ]
        };
        let mut transcript = Transcript::new("");
        transcript.load((0..4).flat_map(|index| turn(index * 3)).collect());
        let whole = transcript.rows().to_vec();

        assert!(transcript.trim(12).is_none());
        assert!(transcript.trim(0).is_none());
        let splice = transcript.trim(4).unwrap();

        assert_eq!((splice.start, splice.remove, splice.rows.len()), (0, 6, 0));
        assert_eq!(transcript.first_seq(), Some(6));

        let splice = transcript.prepend(turn(0).into_iter().chain(turn(3)).collect()).unwrap();

        assert_eq!((splice.start, splice.remove, splice.rows.len()), (0, 0, 6));
        assert_eq!(transcript.rows(), whole);
    }

    #[test]
    fn a_fork_and_a_merge_stand_on_lines_between_the_turns() {
        let mut transcript = Transcript::new("");
        let ended = || ItemKind::TurnEnd { summary: Default::default() };
        let (thread_id, title) = ("f".to_string(), "Blue one".to_string());
        let merged = |told: bool| ItemKind::MergedBack {
            thread_id: thread_id.clone(),
            title: title.clone(),
            server: None,
            text: String::new(),
            told,
        };
        let forked = ItemKind::Forked { thread_id: thread_id.clone(), title: title.clone(), server: Some("s".into()) };
        for (id, seq, kind) in [("a", 1, ended()), ("b", 2, forked), ("c", 3, merged(false))] {
            transcript.upsert(item(id, seq, kind), false);
        }
        let lines = |transcript: &Transcript| -> Vec<(String, String)> {
            let fork = |row: &Row| match &row.kind {
                RowKind::Fork { label, url, .. } => Some((label.clone(), url.clone())),
                _ => None,
            };
            transcript.rows().iter().filter_map(fork).collect()
        };
        let shown = lines(&transcript);
        assert_eq!(shown[0], ("Forked from Blue one".to_string(), "motile://thread/s/f".to_string()));
        assert_eq!(shown[1].0, "Merged back from Blue one · Goes with your next message");
        transcript.upsert(item("c", 3, merged(true)), false);
        assert_eq!(lines(&transcript)[1].0, "Merged back from Blue one");
    }

    #[test]
    fn rows_are_flat_json_objects_tagged_by_kind() {
        let mut transcript = Transcript::new("");
        transcript.upsert(assistant("a", 0, "Hi **you**\n\n```sh\nls\n```"), false);
        let rows = serde_json::to_value(transcript.rows()).unwrap();

        assert_eq!(
            rows,
            serde_json::json!([
                {
                    "id": "a/0", "item": "a", "kind": "prose", "text": "Hi you",
                    "runs": [[3, 3, 1]], "links": [],
                    "paras": [{"start": 0, "len": 6, "kind": "body"}],
                },
                {"id": "a/1", "item": "a", "kind": "code", "language": "sh", "code": "ls", "spans": null},
            ])
        );
    }

    fn call(id: &str, seq: u64, name: &str, input: Value, status: ToolStatus) -> Item {
        let call = ToolCall {
            id: id.into(),
            name: name.into(),
            input: input.to_string(),
            output: None,
            status,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        item(id, seq, ItemKind::Tool { call })
    }

    /// The rows in short: their kind, and for groups and folds what they say.
    fn outline(transcript: &Transcript) -> Vec<String> {
        let rows = transcript.rows().iter().map(|row| match &row.kind {
            RowKind::User { .. } => "user".to_string(),
            RowKind::Prose { prose, .. } => prose.text.clone(),
            RowKind::Tool { tool } if row.nested => format!("  {} {}", tool.verb, tool.target),
            RowKind::Tool { tool } => format!("{} {}", tool.verb, tool.target),
            RowKind::Group { title, target, open, .. } => {
                format!("[{}]{}", format!("{title} {target}").trim(), if *open { " open" } else { "" })
            }
            RowKind::Fold { open, live: Some(live), .. } => {
                let now = if live.now.is_empty() { String::new() } else { format!(" · {}", live.now) };
                format!("{}{now}{}", live.words, if *open { " open" } else { "" })
            }
            RowKind::Fold { open, .. } => format!("fold{}", if *open { " open" } else { "" }),
            RowKind::FoldEnd => "fold end".to_string(),
            RowKind::TurnEnd { folded, .. } => format!("end{}", if *folded { " folded" } else { "" }),
            RowKind::Handoff { from, to } => format!("{} -> {}", from.label, to.label),
            RowKind::Compaction { label } | RowKind::ServerNote { label, .. } | RowKind::Fork { label, .. } => {
                label.clone()
            }
            RowKind::Agent { agent } => {
                let card = agent.card.map(|card| format!(" {card:?}")).unwrap_or_default();
                format!("({}: {}{card})", agent.title, agent.label)
            }
            RowKind::Agents { title, summary, open, .. } => {
                let summary: Vec<&str> = summary.iter().map(|count| count.text.as_str()).collect();
                format!("({title}: {}){}", summary.join(" · "), if *open { " open" } else { "" })
            }
            RowKind::Routine { name, detail, open, .. } => {
                format!("routine {name} · {detail}{}", if *open { " open" } else { "" })
            }
            RowKind::Page { slug, title, text, .. } => format!("page {slug}: {title} · {text}"),
            RowKind::Member { name, quiet: true, .. } => format!("member {name} quiet"),
            RowKind::Member { name, .. } => format!("member {name}"),
            RowKind::Time { .. } => "time".to_string(),
            _ => "other".to_string(),
        });
        rows.collect()
    }

    fn working_turn() -> Transcript {
        let done = ToolStatus::Succeeded;
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            item("u", 0, said("Fix it")),
            assistant("a1", 1, "Looking."),
            call("t1", 2, "Read", serde_json::json!({"file_path": "/srv/api/a.rs"}), done),
            call("t2", 3, "Read", serde_json::json!({"file_path": "/srv/api/b.rs"}), done),
            call("t3", 4, "Edit", serde_json::json!({"file_path": "/srv/api/a.rs"}), done),
            assistant("a2", 5, "Testing."),
            call("t4", 6, "Bash", serde_json::json!({"command": "cargo check"}), done),
            call("t5", 7, "Bash", serde_json::json!({"command": "cargo test"}), ToolStatus::Running),
        ]);
        transcript
    }

    #[test]
    fn tool_calls_in_a_row_are_one_row_that_opens() {
        let mut transcript = working_turn();
        // The calls being made now are named; the ones behind them are summed up.
        assert_eq!(
            outline(&transcript),
            ["user", "Looking.", "[Read 2 files and changed 1 file]", "Testing.", "[Running cargo test]"]
        );

        let mut shown = transcript.rows().to_vec();
        let splice = transcript.toggle("t1/group").unwrap();
        assert_eq!((splice.start, splice.remove, splice.rows.len()), (2, 1, 4));
        apply(&mut shown, splice);
        assert_eq!(shown, transcript.rows());
        assert_eq!(
            outline(&transcript)[2..6],
            ["[Read 2 files and changed 1 file] open", "  Read a.rs", "  Read b.rs", "  Edited a.rs"]
        );

        apply(&mut shown, transcript.toggle("t1/group").unwrap());
        assert_eq!(shown, transcript.rows());
        assert_eq!(shown.len(), 5);
    }

    #[test]
    fn a_frozen_transcript_counts_no_time_until_it_thaws() {
        let mut transcript = working_turn();
        let clock = |transcript: &Transcript| match &transcript.rows().last().unwrap().kind {
            RowKind::Group { running, started_at, .. } => (*running, started_at.is_some()),
            kind => panic!("{kind:?}"),
        };
        assert_eq!(clock(&transcript), (true, true));

        let mut shown = transcript.rows().to_vec();
        apply(&mut shown, transcript.freeze(true).unwrap());
        assert_eq!(shown, transcript.rows());
        assert_eq!(clock(&transcript), (false, false));
        assert!(transcript.freeze(true).is_none());

        apply(&mut shown, transcript.freeze(false).unwrap());
        assert_eq!(shown, transcript.rows());
        assert_eq!(clock(&transcript), (true, true));
    }

    fn agent_call(id: &str, seq: u64, description: &str, progress: Option<&str>, status: ToolStatus) -> Item {
        let mut item = call(id, seq, "Agent", serde_json::json!({"description": description}), ToolStatus::Succeeded);
        let ItemKind::Tool { call } = &mut item.kind else { unreachable!() };
        call.agent = Some(motile_protocol::wire::Subagent {
            kind: None,
            status,
            progress: progress.map(String::from),
            result: None,
            tokens: None,
            tool_uses: None,
            duration_ms: None,
            cost_usd: None,
            workflow: None,
            runs_on: None,
            waits: None,
            stopped: false,
            limited: false,
        });
        item
    }

    fn agent_row(transcript: &Transcript, index: usize) -> AgentRow {
        let RowKind::Agent { agent } = &transcript.rows()[index].kind else { panic!("not an agent's row") };
        agent.clone()
    }

    #[test]
    fn agents_started_one_after_the_other_are_one_row_that_opens_into_a_card_of_them() {
        let mut transcript = Transcript::new("");
        transcript.load(vec![agent_call("t1", 0, "Review", Some("Reading a.rs"), ToolStatus::Running)]);
        let review = agent_row(&transcript, 0);
        assert_eq!(
            (review.state, review.label.as_str(), review.detail.as_str()),
            (AgentState::Working, "Working", "Reading a.rs")
        );
        assert!(!review.flagged);

        transcript.upsert(agent_call("t2", 1, "Test", None, ToolStatus::Running), true);
        assert_eq!(outline(&transcript), ["(2 agents: 2 working)"]);
        let RowKind::Agents { started_at, avatars, .. } = &transcript.rows()[0].kind else { panic!() };
        assert_eq!((*started_at, avatars.len()), (Some(0.0), 2));
        transcript.toggle("t1/agents");
        assert_eq!(
            outline(&transcript),
            ["(2 agents: 2 working) open", "(Review: Working First)", "(Test: Working Last)"]
        );

        let mut stopped = agent_call("t2", 1, "Test", None, ToolStatus::Failed);
        let ItemKind::Tool { call } = &mut stopped.kind else { unreachable!() };
        call.agent.as_mut().unwrap().stopped = true;
        transcript.upsert(agent_call("t1", 0, "Review", None, ToolStatus::Succeeded), true);
        transcript.upsert(stopped, true);
        assert_eq!(outline(&transcript)[0], "(2 agents: 1 done · 1 stopped) open");
        assert!(agent_row(&transcript, 2).flagged, "a stopped agent says so beside its title");
    }

    #[test]
    fn a_paragraph_after_agents_is_as_far_from_them_as_from_work() {
        let after = |agents: u64| {
            let mut items: Vec<Item> =
                (0..agents).map(|n| agent_call(&format!("t{n}"), n, "Look", None, ToolStatus::Succeeded)).collect();
            items.push(assistant("a", agents, "They found nothing."));
            let mut transcript = Transcript::new("");
            transcript.load(items);
            transcript.rows().last().unwrap().after
        };
        assert_eq!([after(1), after(2)], [Some(After::Work), Some(After::Work)]);
    }

    #[test]
    fn a_row_of_agents_shows_a_fourth_avatar_rather_than_one_more() {
        let avatars = |count: u64| {
            let mut transcript = Transcript::new("");
            transcript
                .load((0..count).map(|n| agent_call(&format!("t{n}"), n, "Look", None, ToolStatus::Running)).collect());
            let RowKind::Agents { avatars, more, .. } = &transcript.rows()[0].kind else { panic!() };
            (avatars.len(), *more)
        };
        assert_eq!([avatars(4), avatars(5)], [(4, 0), (3, 2)]);
    }

    #[test]
    fn an_agent_says_what_it_waits_for_and_what_it_runs_on() {
        let mut item = agent_call("t1", 0, "Run greet.py", None, ToolStatus::Running);
        let ItemKind::Tool { call } = &mut item.kind else { unreachable!() };
        let agent = call.agent.as_mut().unwrap();
        agent.waits = Some(Ask::Approval);
        agent.runs_on = Some(Box::new(motile_protocol::wire::RunsOn {
            agent: Agent::Codex,
            model: Some("GPT-6.1-Sol".into()),
            account: Some("work".into()),
            gateway: true,
            pinned: true,
            thread_id: Some("c".into()),
            server: None,
        }));
        let mut transcript = Transcript::new("");
        transcript.load(vec![item]);
        let row = agent_row(&transcript, 0);
        assert_eq!((row.state, row.label.as_str(), row.flagged), (AgentState::Waiting, "Needs approval", true));
        assert_eq!(
            (row.agent, row.runs_on.as_str(), row.thread.as_deref()),
            (Some(Agent::Codex), "6.1-Sol · work", Some("c"))
        );
        assert_eq!((row.gateway, row.pinned), (true, true));
    }

    #[test]
    fn an_agent_that_never_started_opens_nothing() {
        let failed = call("s", 0, "mcp__motile__start_agent", serde_json::json!({}), ToolStatus::Failed);
        let mut transcript = Transcript::new("");
        transcript.load(vec![failed, agent_call("t", 1, "Review", None, ToolStatus::Succeeded)]);
        transcript.toggle("s/agents");
        let opens = |index: usize| agent_row(&transcript, index).opens;
        assert_eq!((opens(1), opens(2)), (false, true));
    }

    #[test]
    fn an_agent_s_row_follows_the_thread_it_works_in_while_it_works() {
        let mut item = agent_call("t1", 0, "Run greet.py", Some("Waiting for your approval"), ToolStatus::Running);
        let ItemKind::Tool { call } = &mut item.kind else { unreachable!() };
        let agent = call.agent.as_mut().unwrap();
        agent.waits = Some(Ask::Approval);
        agent.runs_on = Some(Box::new(motile_protocol::wire::RunsOn {
            agent: Agent::Codex,
            model: None,
            account: None,
            gateway: false,
            pinned: false,
            thread_id: Some("c".into()),
            server: None,
        }));
        let started = [item.clone()];
        let mut transcript = Transcript::new("");
        transcript.load(vec![item]);
        assert_eq!(agent_row(&transcript, 0).state, AgentState::Waiting);

        let working = HashMap::from([("c".to_string(), ThreadState::Working)]);
        assert!(transcript.set_agents(&started, &working).is_some());
        let row = agent_row(&transcript, 0);
        assert_eq!((row.state, row.label.as_str(), row.detail.as_str()), (AgentState::Working, "Working", "Working"));
    }

    #[test]
    fn a_notice_of_an_agent_that_worked_since_shows_it_as_it_is_now() {
        let started = |status: ToolStatus, duration_ms: Option<u64>| {
            let mut item = agent_call("t1", 0, "Kernel", None, status);
            let ItemKind::Tool { call } = &mut item.kind else { unreachable!() };
            let agent = call.agent.as_mut().unwrap();
            agent.duration_ms = duration_ms;
            agent.runs_on = Some(Box::new(motile_protocol::wire::RunsOn {
                agent: Agent::Claude,
                model: None,
                account: None,
                gateway: false,
                pinned: false,
                thread_id: Some("c".into()),
                server: None,
            }));
            item
        };
        let notice = AgentNotice {
            thread_id: "c".into(),
            title: "Kernel".into(),
            event: NoticeEvent::Finished,
            agent: Agent::Claude,
            summary: Some("It compiles.".into()),
            repair: false,
            server: None,
            journal_only: false,
            bot: None,
            chain: Vec::new(),
        };
        let notice = Item { created_at: 12.0, ..item("n", 5, ItemKind::Notice { notice, text: String::new() }) };
        let mut transcript = Transcript::new("");
        transcript.set_agents(&[started(ToolStatus::Succeeded, Some(10_000))], &HashMap::new());
        transcript.load(vec![notice]);
        let told = agent_row(&transcript, 0);
        assert_eq!((told.label.as_str(), told.at), ("Finished", Some(12.0)));

        assert!(transcript.set_agents(&[started(ToolStatus::Running, None)], &HashMap::new()).is_some());
        let working = agent_row(&transcript, 0);
        assert_eq!((working.state, working.label.as_str(), working.at), (AgentState::Working, "Working", None));

        transcript.set_agents(&[started(ToolStatus::Succeeded, Some(30_000))], &HashMap::new());
        let done = agent_row(&transcript, 0);
        assert_eq!((done.state, done.at, done.duration_ms), (AgentState::Done, None, Some(30_000)));
    }

    #[test]
    fn a_notice_of_a_bots_reply_is_a_row_with_the_bots_face() {
        let notice = AgentNotice {
            thread_id: "juniper-chat".into(),
            title: "Juniper".into(),
            event: NoticeEvent::Finished,
            agent: Agent::Claude,
            summary: Some("All three deploys went out fine.".into()),
            repair: false,
            server: Some("workshop".into()),
            journal_only: false,
            bot: Some(motile_protocol::wire::NoticeBot { id: "juniper".into(), face: Default::default() }),
            chain: Vec::new(),
        };
        let mut transcript = Transcript::new("");
        transcript.load(vec![item("n", 0, ItemKind::Notice { notice, text: String::new() })]);
        let heard = agent_row(&transcript, 0);
        let bot = heard.bot.expect("the row shows the bot");
        assert_eq!((bot.bot_id.as_str(), bot.name.as_str()), ("juniper", "Juniper"));
    }

    #[test]
    fn the_agents_a_finished_turn_started_stay_in_view_past_its_fold() {
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Go")),
            call("t0", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            agent_call("t1", 2, "Review", None, ToolStatus::Running),
            assistant("a", 3, "It works on it."),
            item("e", 4, ItemKind::TurnEnd { summary: Default::default() }),
        ]);
        assert_eq!(outline(&transcript), ["user", "fold", "(Review: Working)", "It works on it.", "end folded"]);
    }

    fn routine_run(id: &str, seq: u64, outcome: Option<RunOutcome>) -> Item {
        let ended_at = outcome.map(|_| 100.0);
        item(
            id,
            seq,
            ItemKind::RoutineRun { routine_id: "r".into(), name: "Check the deploys".into(), outcome, ended_at },
        )
    }

    #[test]
    fn a_routine_run_starts_with_its_line_and_a_quiet_one_folds_under_it() {
        let run = |outcome| {
            let mut transcript = Transcript::new("");
            transcript.load(vec![
                item("u", 0, said("Hi")),
                assistant("a0", 1, "Hello."),
                item("e0", 2, ItemKind::TurnEnd { summary: summary() }),
                routine_run("r", 3, outcome),
                call("t", 4, "Bash", serde_json::json!({"command": "gh run list"}), ToolStatus::Succeeded),
                assistant("a1", 5, "All went out."),
                item("e1", 6, ItemKind::TurnEnd { summary: summary() }),
            ]);
            transcript
        };
        let reported = run(Some(RunOutcome::Done));
        assert_eq!(
            outline(&reported),
            ["user", "Hello.", "end", "routine Check the deploys · 1m 40s", "fold", "All went out.", "end folded"]
        );
        assert_eq!(outline(&run(None))[3], "routine Check the deploys · ");

        let mut quiet = run(Some(RunOutcome::NothingNew));
        assert_eq!(outline(&quiet), ["user", "Hello.", "end", "routine Check the deploys · No change"]);
        let routine = quiet.rows()[3].id.clone();
        quiet.toggle(&routine);
        let open = outline(&quiet);
        assert_eq!(
            open[3..],
            ["routine Check the deploys · No change open", "Ran gh run list", "All went out.", "end", "fold end"]
        );
        assert_eq!(quiet.rows().last().and_then(|row| row.after), Some(After::Prose));
        assert!(
            quiet.rows()[4..].iter().all(|row| !row.nested),
            "what it did starts where the line does, as an open fold's work does"
        );
        quiet.set_chat(Some(Vec::new()));
        assert!(
            quiet.rows()[4..].iter().all(|row| row.bubble.is_none() && !row.in_fold),
            "its answer is part of the fold, not a message, and it starts where the line does"
        );
        let routine = quiet.rows().iter().find(|row| matches!(row.kind, RowKind::Routine { .. }));
        assert!(routine.is_some_and(|row| row.apart), "in a chat its line stands apart, chevron or not");
    }

    #[test]
    fn in_a_chat_the_reply_after_an_open_note_stands_clear_of_its_line() {
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Hi")),
            assistant("a0", 1, "Hello."),
            item("e0", 2, ItemKind::TurnEnd { summary: summary() }),
            sent("n", 3, CONTINUE_PROMPT, Actor::Server { reason: ServerReason::Restart }),
            assistant("a1", 4, "Going on."),
            item("e1", 5, ItemKind::TurnEnd { summary: summary() }),
        ]);
        transcript.set_chat(Some(Vec::new()));
        transcript.toggle("n/0");
        let line = transcript.rows().iter().position(|row| matches!(row.kind, RowKind::FoldEnd)).unwrap();
        assert_eq!(transcript.rows()[line].after, Some(After::Prose));
        let reply = &transcript.rows()[line + 1];
        assert!(!reply.under_line && reply.bubble.as_ref().is_some_and(|bubble| !bubble.after_work));
    }

    #[test]
    fn each_member_of_a_group_chat_answers_under_its_face_and_one_with_nothing_to_add_leaves_its_line() {
        use motile_protocol::wire::{BotColor, BotFace, BotShape};
        let member = |id: &str, seq, bot_id: &str, name: &str, quiet| {
            let face = BotFace { shape: BotShape::Square, color: BotColor::Amber };
            item(id, seq, ItemKind::MemberTurn { bot_id: bot_id.into(), name: name.into(), face, quiet })
        };
        let by = |mut item: Item, bot_id: &str, name: &str| {
            item.actor = Actor::Bot { bot_id: bot_id.into(), name: name.into(), face: None };
            item
        };
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("How are the deploys? @Ledger, the invoices?")),
            member("m1", 1, "scout", "Scout", false),
            by(assistant("a1", 2, "Scout: all green."), "scout", "Scout"),
            by(item("e1", 3, ItemKind::TurnEnd { summary: summary() }), "scout", "Scout"),
            member("m2", 4, "nap", "Nap", true),
            by(assistant("a2", 5, "Nothing to add."), "nap", "Nap"),
            by(item("e2", 6, ItemKind::TurnEnd { summary: summary() }), "nap", "Nap"),
            member("m3", 7, "ledger", "Ledger", false),
            by(assistant("a3", 8, "Ledger: two are due."), "ledger", "Ledger"),
            by(item("e3", 9, ItemKind::TurnEnd { summary: summary() }), "ledger", "Ledger"),
        ]);
        assert_eq!(
            outline(&transcript),
            [
                "user",
                "member Scout",
                "Scout: all green.",
                "end",
                "member Nap quiet",
                "member Ledger",
                "Ledger: two are due.",
                "end"
            ]
        );
        let RowKind::Member { bot_id, color, drawing, .. } = &transcript.rows()[5].kind else { panic!() };
        assert_eq!((bot_id.as_str(), *color), ("ledger", "bot-amber"));
        assert_eq!(*drawing, crate::bots::drawing(BotShape::Square));
    }

    #[test]
    fn a_member_s_line_stays_while_it_works_its_turn_shows_something_or_it_had_nothing_to_add() {
        use motile_protocol::wire::{BotColor, BotFace, BotShape, TurnSummary};
        let member = |id: &str, seq, bot_id: &str, name: &str| {
            let face = BotFace { shape: BotShape::Square, color: BotColor::Amber };
            item(id, seq, ItemKind::MemberTurn { bot_id: bot_id.into(), name: name.into(), face, quiet: false })
        };
        let by = |mut item: Item, bot_id: &str| {
            item.actor = Actor::Bot { bot_id: bot_id.into(), name: bot_id.into(), face: None };
            item
        };
        let face = |bot_id: &str| MemberView {
            bot_id: bot_id.into(),
            name: bot_id.into(),
            drawing: crate::bots::drawing(BotShape::Blob),
            color: BotColor::Blue.token(),
        };
        let read = |id: &str, seq, status| call(id, seq, "Read", serde_json::json!({"file_path": "AGENTS.md"}), status);
        let routine = serde_json::json!({"name": "Check the deploys"});
        let stopped = TurnSummary { stopped: true, ..summary() };
        let chat = |ledger: Vec<Item>, speaking: Option<&str>| {
            let mut items = vec![
                item("u", 0, said("Hand over slowly")),
                member("m1", 1, "scout", "Scout"),
                by(read("t1", 2, ToolStatus::Succeeded), "scout"),
                by(assistant("a1", 3, "@Ledger, over to you."), "scout"),
                by(item("e1", 4, ItemKind::TurnEnd { summary: summary() }), "scout"),
            ];
            items.extend(ledger.into_iter().map(|item| by(item, "ledger")));
            items.push(item("u2", 20, said("Thanks")));
            let mut transcript = Transcript::new("");
            transcript.set_chat(Some(vec![face("scout"), face("ledger")]));
            transcript.set_speaking(speaking.map(str::to_string));
            transcript.load(items);
            transcript
        };
        let laid_out = |transcript: &Transcript| -> Vec<(String, bool, bool)> {
            let outline = outline(transcript).into_iter();
            outline.zip(transcript.rows()).map(|(row, shown)| (row, shown.under_line, shown.gap_below)).collect()
        };
        let without_ledger = laid_out(&chat(Vec::new(), None));

        let ledger_stopped = |work: Vec<Item>| {
            let end = item("e2", 9, ItemKind::TurnEnd { summary: stopped.clone() });
            [vec![member("m2", 5, "ledger", "Ledger")], work, vec![end]].concat()
        };
        let before_anything = chat(ledger_stopped(Vec::new()), None);
        assert_eq!(laid_out(&before_anything), without_ledger, "a turn stopped before anything leaves no line");
        let while_reading = chat(ledger_stopped(vec![read("t2", 6, ToolStatus::Failed)]), None);
        assert_eq!(
            outline(&while_reading),
            ["time", "user", "\u{a0}Ledger, over to you.", "fold", "member Ledger", "fold", "user"],
            "one stopped in a call keeps its line with the fold that holds the call"
        );
        let at_names =
            |chat: &Transcript| -> Vec<bool> { chat.rows().iter().map(|row| row.at_name.is_some()).collect() };
        assert_eq!(at_names(&while_reading), [false, false, false, false, true, true, false], "beside its name");

        let mut reading = chat(Vec::new(), Some("ledger"));
        reading.load(vec![
            item("u", 0, said("Hand over")),
            by(member("m2", 5, "ledger", "Ledger"), "ledger"),
            by(read("t2", 6, ToolStatus::Succeeded), "ledger"),
            by(read("t3", 7, ToolStatus::Running), "ledger"),
        ]);
        reading.set_activity(&Activity { running: true, ..Activity::default() }, false);
        assert_eq!(outline(&reading), ["time", "user", "member Ledger", "Working · Reading AGENTS.md"]);
        assert_eq!(at_names(&reading), [false, false, true, true], "the working line stays beside the name");
        assert!(!reading.rows()[3].gap_below, "the face keeps the room under it");
        reading.toggle(&reading.rows()[3].id.clone());
        assert_eq!(
            at_names(&reading),
            [false, false, true, true, true, true],
            "what it opens onto starts under the name"
        );
        reading.upsert(by(assistant("a2", 8, "Still reading."), "ledger"), true);
        assert!(!at_names(&reading).contains(&true), "its name is in its bubble now, with the line under that");

        let working = chat(vec![member("m2", 5, "ledger", "Ledger")], Some("ledger"));
        assert_eq!(
            outline(&working),
            ["time", "user", "\u{a0}Ledger, over to you.", "fold", "member Ledger", "user"],
            "the line stays over the member's work before any of it shows"
        );
        let RowKind::Member { working: true, .. } = working.rows()[4].kind else { panic!("it says it works") };
        let stale = chat(vec![member("m2", 5, "ledger", "Ledger")], Some("scout"));
        assert!(!outline(&stale).contains(&"member Ledger".to_string()), "only the member that speaks works");

        let routine = call("t2", 6, "mcp__motile__create_routine", routine, ToolStatus::Succeeded);
        let did_something = chat(ledger_stopped(vec![routine]), None);
        assert_eq!(
            outline(&did_something),
            [
                "time",
                "user",
                "\u{a0}Ledger, over to you.",
                "fold",
                "member Ledger",
                "Created routine · Check the deploys",
                "user"
            ],
            "a turn stopped before its reply keeps the line over what it did"
        );
        let RowKind::Member { working: false, .. } = did_something.rows()[4].kind else { panic!("it works no more") };

        let quiet = item(
            "m2",
            5,
            ItemKind::MemberTurn {
                bot_id: "ledger".into(),
                name: "Ledger".into(),
                face: BotFace { shape: BotShape::Square, color: BotColor::Amber },
                quiet: true,
            },
        );
        let nothing_new = call("t2", 6, "mcp__motile__nothing_new", serde_json::json!({}), ToolStatus::Succeeded);
        let said_nothing = vec![
            quiet,
            nothing_new,
            assistant("a2", 7, "Nothing to add."),
            item("e2", 8, ItemKind::TurnEnd { summary: summary() }),
        ];
        let had_nothing = chat(said_nothing, None);
        assert_eq!(
            outline(&had_nothing),
            ["time", "user", "\u{a0}Ledger, over to you.", "fold", "member Ledger quiet", "user"],
            "a member with nothing to add keeps only its line"
        );
        let RowKind::Member { working: false, quiet: true, .. } = had_nothing.rows()[4].kind else {
            panic!("it says it had nothing to add")
        };
    }

    #[test]
    fn a_saved_page_is_a_card_past_the_fold_and_a_refused_one_a_tool_call() {
        let done = ToolStatus::Succeeded;
        let program = serde_json::json!({"slug": "ci-health", "title": "CI health", "program": "root = Card([])"});
        let mut saved = call("t1", 2, pages::SAVE_PAGE_TOOL, program.clone(), done);
        let ItemKind::Tool { call: saved_call } = &mut saved.kind else { unreachable!() };
        let page = serde_json::json!({"id": "p", "slug": "ci-health", "title": "CI health",
            "description": "Builds and tests of the last week", "updated_at": 1.0, "version": 2});
        saved_call.output = Some(page.to_string());
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Make a page")),
            call("t0", 1, "Bash", serde_json::json!({"command": "gh run list"}), done),
            saved,
            call("t2", 3, pages::SAVE_PAGE_TOOL, program, ToolStatus::Failed),
            assistant("a", 4, "It's saved."),
            item("e", 5, ItemKind::TurnEnd { summary: summary() }),
        ]);
        assert_eq!(
            outline(&transcript),
            [
                "user",
                "fold",
                "page ci-health: CI health · Builds and tests of the last week",
                "It's saved.",
                "end folded"
            ]
        );
        transcript.toggle(&transcript.rows()[1].id.clone());
        let open = outline(&transcript);
        let page = "page ci-health: CI health · Builds and tests of the last week";
        assert_eq!(open[2..5], ["Ran gh run list", page, "Used motile: save_page"]);
    }

    #[test]
    fn questions_the_user_answered_stay_in_view_past_the_fold_and_apart_from_other_calls() {
        let done = ToolStatus::Succeeded;
        let asked = serde_json::json!({
            "questions": [{"question": "Which color?"}, {"question": "Rounded?"}],
            "answers": {"Which color?": "Blue", "Rounded?": "Yes"},
        });
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Go")),
            call("t0", 1, "Read", serde_json::json!({"file_path": "a.rs"}), done),
            call("t1", 2, QUESTION_TOOL, asked, done),
            call("t2", 3, "Read", serde_json::json!({"file_path": "b.rs"}), done),
            call("t3", 4, "Read", serde_json::json!({"file_path": "c.rs"}), done),
        ]);
        assert_eq!(outline(&transcript)[1..], ["Read a.rs", "Which color? · Rounded? Blue · Yes", "[Read c.rs]"]);

        transcript.upsert(assistant("a", 5, "Blue it is."), true);
        transcript.upsert(item("e", 6, ItemKind::TurnEnd { summary: Default::default() }), true);
        assert_eq!(
            outline(&transcript),
            ["user", "fold", "Which color? · Rounded? Blue · Yes", "Blue it is.", "end folded"]
        );
    }

    #[test]
    fn what_the_agent_sent_the_user_reads_as_a_reply_and_stays_in_view_past_the_fold() {
        let done = ToolStatus::Succeeded;
        let read = |id: &str, seq, path: &str| call(id, seq, "Read", serde_json::json!({"file_path": path}), done);
        let message = "The page:\n\n![The page](/tmp/page.png)";
        let mut sent = call("t1", 2, SEND_TO_USER_TOOL, serde_json::json!({ "message": message }), done);
        sent.media = vec![Media {
            id: "abc.png".into(),
            src: "/tmp/page.png".into(),
            video: false,
            file: false,
            size: 10,
            width: Some(640),
            height: Some(400),
            poster: None,
        }];
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Show me")),
            read("t0", 1, "a.rs"),
            sent,
            read("t2", 3, "b.rs"),
            read("t3", 4, "c.rs"),
        ]);
        let page = |transcript: &Transcript| {
            transcript.rows().iter().any(|row| matches!(&row.kind, RowKind::Media { media, .. } if media == "abc.png"))
        };
        assert_eq!(outline(&transcript)[1..], ["Read a.rs", "The page:", "other", "[Read c.rs]"]);
        assert!(page(&transcript));

        transcript.upsert(assistant("a", 5, "Done."), true);
        transcript.upsert(item("e", 6, ItemKind::TurnEnd { summary: Default::default() }), true);
        assert_eq!(outline(&transcript), ["user", "fold", "The page:", "other", "Done.", "end folded"]);
        assert!(page(&transcript));

        let refused = call("t4", 7, SEND_TO_USER_TOOL, serde_json::json!({ "message": "" }), ToolStatus::Failed);
        assert!(matches!(&rendered(&refused, "")[0].kind, RowKind::Tool { .. }), "a refused message is a call");
    }

    #[test]
    fn highlighted_words_are_marked_in_a_reply_and_in_a_message_of_the_users() {
        let highlight = |start: u32, end: u32| Highlight { id: "h".into(), start, end, by: Actor::Unknown, at: 1.0 };
        let mark = |start, len| vec![Mark { start, len, id: "h".into() }];
        let mut reply = assistant("a", 0, "The **migration** runs first.\n\nThen the servers.");
        reply.highlights = vec![highlight(0, 22)];
        let RowKind::Prose { prose } = &rendered(&reply, "")[0].kind else { panic!("the reply is prose") };
        assert_eq!(prose.highlights, mark(0, 18));

        let mut message = item("u", 1, said("Deploy it on Friday"));
        message.highlights = vec![highlight(10, 19)];
        let RowKind::User { highlights, .. } = &rendered(&message, "")[0].kind else { panic!("a message") };
        assert_eq!(*highlights, mark(10, 9));
    }

    #[test]
    fn a_question_says_each_answer_or_that_it_was_skipped() {
        let input = serde_json::json!({"questions": [{"question": "Which  color?"}, {"question": "Rounded?"}]});
        let mut call = ToolCall {
            id: "t".into(),
            name: QUESTION_TOOL.into(),
            input: input.to_string(),
            output: None,
            status: ToolStatus::Running,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        let waiting = describe(&call, "", 0.0);
        assert_eq!((waiting.verb.as_str(), waiting.target.as_str()), ("Which color? · Rounded?", ""));
        assert_eq!(waiting.asked[0], Answered { question: "Which color?".into(), answer: None });

        // Claude Code names the answers in its result, which is all a call from before the server kept them has.
        call.output = Some(r#"User has answered your questions: "Which  color?"="Blue, Green", "Rounded?"="Yes". You can now continue with the user's answers in mind."#.into());
        call.status = ToolStatus::Succeeded;
        let answered = describe(&call, "", 0.0);
        assert_eq!(answered.target, "Blue, Green · Yes");
        assert_eq!(answered.parts, []);

        call.output = Some("The user doesn't want to proceed with this tool use.".into());
        call.status = ToolStatus::Failed;
        let skipped = describe(&call, "", 0.0);
        assert_eq!(skipped.target, "Skipped");
        assert!(skipped.asked.iter().all(|asked| asked.answer.is_none()));
    }

    #[test]
    fn the_last_tool_calls_of_a_transcript_that_has_ended_are_summed_up() {
        let done = ToolStatus::Succeeded;
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            call("t1", 0, "Read", serde_json::json!({"file_path": "a.rs"}), done),
            call("t2", 1, "Read", serde_json::json!({"file_path": "b.rs"}), done),
        ]);
        assert_eq!(outline(&transcript), ["[Read b.rs]"]);
        transcript.set_settled(true);
        assert_eq!(outline(&transcript), ["[Read 2 files]"]);
    }

    #[test]
    fn a_finished_turn_folds_what_led_to_its_last_message() {
        let mut transcript = working_turn();
        let done = serde_json::json!({"command": "cargo test"});
        transcript.upsert(call("t5", 7, "Bash", done, ToolStatus::Succeeded), true);
        transcript.upsert(assistant("a3", 8, "Fixed."), true);
        assert_eq!(
            outline(&transcript)[3..],
            ["Testing.", "[Ran 2 commands]", "Fixed."],
            "nothing folds while it runs"
        );

        let summary = motile_protocol::wire::TurnSummary { duration_ms: Some(42_000), ..Default::default() };
        transcript.upsert(item("e", 9, ItemKind::TurnEnd { summary }), true);
        assert_eq!(outline(&transcript), ["user", "fold", "Fixed.", "end folded"]);

        transcript.toggle("a1/fold");
        assert_eq!(
            outline(&transcript),
            [
                "user",
                "fold open",
                "Looking.",
                "[Read 2 files and changed 1 file]",
                "Testing.",
                "[Ran 2 commands]",
                "fold end",
                "Fixed.",
                "end folded"
            ]
        );
        assert_eq!(transcript.rows()[7].after, Some(After::Work), "the answer stands off the line as off a fold's");

        // The next turn is its own: it neither joins the fold nor is folded while it runs.
        transcript.toggle("a1/fold");
        transcript.upsert(item("u2", 10, said("Thanks")), true);
        transcript.upsert(assistant("b1", 11, "Welcome."), true);
        assert_eq!(outline(&transcript), ["user", "fold", "Fixed.", "end folded", "user", "Welcome."]);
    }

    #[test]
    fn showing_a_row_opens_the_fold_it_is_in() {
        let mut transcript = working_turn();
        transcript.upsert(assistant("a3", 8, "Fixed."), true);
        let summary = motile_protocol::wire::TurnSummary::default();
        transcript.upsert(item("e", 9, ItemKind::TurnEnd { summary }), true);
        transcript.upsert(item("u2", 10, said("Thanks")), true);
        transcript.upsert(assistant("b1", 11, "Welcome."), true);
        assert!(transcript.show_row("b1/0").is_none(), "a row in sight stays as it is");

        assert!(transcript.show_row("a2/0").is_some());
        assert_eq!(outline(&transcript)[..4], ["user", "fold open", "Looking.", "[Read 2 files and changed 1 file]"]);
    }

    #[test]
    fn a_fold_opened_on_part_of_a_turn_stays_open_as_the_rest_of_it_loads() {
        let mut whole = working_turn();
        whole.upsert(assistant("a3", 8, "Fixed."), true);
        let summary = motile_protocol::wire::TurnSummary::default();
        whole.upsert(item("e", 9, ItemKind::TurnEnd { summary }), true);
        let items = whole.items().to_vec();
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(items[5..].to_vec());
        assert!(transcript.show_row("a2/0").is_some());

        transcript.prepend(items[2..5].to_vec());
        assert_eq!(outline(&transcript)[..3], ["fold open", "[Read 2 files and changed 1 file]", "Testing."]);
        transcript.place(items[..2].to_vec());
        transcript.show();
        assert_eq!(outline(&transcript)[..3], ["user", "fold open", "Looking."]);
    }

    #[test]
    fn a_fold_opened_after_a_gap_stays_with_its_turn_as_the_gap_fills() {
        let read = |id: &str, seq| {
            call(id, seq, "Read", serde_json::json!({"file_path": "/srv/api/a.rs"}), ToolStatus::Succeeded)
        };
        let end = |id: &str, seq| item(id, seq, ItemKind::TurnEnd { summary: Default::default() });
        let items = vec![
            item("u1", 0, said("Go")),
            assistant("a1", 1, "Looking."),
            read("t1", 2),
            end("e1", 3),
            item("u2", 4, said("Again")),
            assistant("b1", 5, "Looking again."),
            read("t2", 6),
            assistant("b2", 7, "Testing."),
            read("t3", 8),
            assistant("b3", 9, "Fixed."),
            end("e2", 10),
        ];
        let open_fold = |transcript: &Transcript| {
            transcript
                .rows()
                .iter()
                .find(|row| matches!(row.kind, RowKind::Fold { open: true, .. }))
                .map(|row| row.id.clone())
        };
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(items[7..].to_vec());
        transcript.set_gaps(std::iter::once(0..7).collect());
        transcript.show_row("b2/0");
        assert_eq!(open_fold(&transcript).as_deref(), Some("b2/fold"));

        transcript.place(items[..2].to_vec());
        transcript.set_gaps(std::iter::once(2..7).collect());
        assert_eq!(open_fold(&transcript).as_deref(), Some("b2/fold"), "the turn before the gap doesn't take it");
        assert!(transcript.rows().iter().any(|row| row.id == "b2/0"));
        transcript.place(items[2..7].to_vec());
        transcript.set_gaps(Vec::new());
        assert_eq!(open_fold(&transcript).as_deref(), Some("b1/fold"));
    }

    #[test]
    fn a_row_brought_into_sight_stays_there_as_the_end_of_its_turn_loads() {
        let read = |id: &str, seq| {
            call(id, seq, "Read", serde_json::json!({"file_path": "/srv/api/a.rs"}), ToolStatus::Succeeded)
        };
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            item("u", 0, said("Go")),
            assistant("a1", 1, "Looking."),
            read("t1", 2),
            assistant("a2", 3, "Here it is."),
            read("t2", 4),
        ]);
        transcript.set_gaps(std::iter::once(5..8).collect());
        assert!(transcript.show_row("a2/0").is_none(), "it shows already");

        transcript.place(vec![
            assistant("a3", 5, "Fixed."),
            item("e", 6, ItemKind::TurnEnd { summary: Default::default() }),
            item("u2", 7, said("Thanks")),
        ]);
        transcript.set_gaps(Vec::new());
        assert_eq!(outline(&transcript)[..3], ["user", "fold open", "Looking."]);
        assert!(transcript.rows().iter().any(|row| row.id == "a2/0"));

        transcript.toggle("a1/fold");
        transcript.place(vec![assistant("b1", 8, "Welcome.")]);
        transcript.show();
        assert_eq!(outline(&transcript)[..3], ["user", "fold", "Fixed."], "closed by hand, it stays closed");
    }

    #[test]
    fn a_row_brought_into_sight_stays_there_as_its_turn_ends_live() {
        let mut transcript = working_turn();
        transcript.show_row("a2/0");
        transcript.upsert(assistant("a3", 8, "Fixed."), true);
        transcript.upsert(item("e", 9, ItemKind::TurnEnd { summary: Default::default() }), true);
        assert_eq!(outline(&transcript)[..3], ["user", "fold open", "Looking."]);
    }

    #[test]
    fn work_before_a_message_the_agent_took_folds_once_the_turn_has_ended() {
        let read = |id: &str, seq| {
            call(id, seq, "Read", serde_json::json!({"file_path": "/srv/api/a.rs"}), ToolStatus::Succeeded)
        };
        let at = |created_at, item: Item| Item { created_at, ..item };
        let user = |id: &str, seq| item(id, seq, said("Go"));
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            at(100.0, user("u1", 0)),
            assistant("a1", 1, "Looking."),
            read("t1", 2),
            read("t2", 3),
            at(130.0, user("u2", 4)),
            read("t3", 5),
            assistant("a2", 6, "Done."),
        ]);
        assert_eq!(
            outline(&transcript),
            ["user", "Looking.", "[Read 2 files]", "user", "Read a.rs", "Done."],
            "nothing folds while the turn runs"
        );

        let summary = motile_protocol::wire::TurnSummary { duration_ms: Some(90_000), ..Default::default() };
        transcript.upsert(at(190.0, item("e", 7, ItemKind::TurnEnd { summary })), true);
        assert_eq!(outline(&transcript), ["user", "fold", "user", "fold", "Done.", "end folded"]);
        let end = &transcript.rows().last().unwrap().kind;
        assert!(matches!(end, RowKind::TurnEnd { at, .. } if *at == 190.0), "the end says when the turn ended");
        let folds = transcript.rows().iter().filter_map(|row| match row.kind {
            RowKind::Fold { duration_ms, .. } => duration_ms,
            _ => None,
        });
        assert_eq!(folds.collect::<Vec<_>>(), [30_000, 60_000], "each fold says how long its own part took");

        transcript.toggle("a1/fold");
        assert_eq!(
            outline(&transcript),
            ["user", "fold open", "Looking.", "[Read 2 files]", "user", "fold", "Done.", "end folded"]
        );
    }

    #[test]
    fn what_a_turn_changed_is_listed_under_its_folders_before_the_turn_ends() {
        let file = |path: &str, added, removed| ChangedFile {
            path: path.to_string(),
            from: None,
            change: Change::Modified,
            added,
            removed,
        };
        let files = vec![
            file("README.md", 1, 1),
            file("apps/server/src/git.rs", 40, 2),
            file("apps/server/src/hub.rs", 10, 0),
            file("crates/core/src/render/rows.rs", 5, 5),
        ];
        let changes = TurnChanges { snapshot: "abc".into(), files };
        let summary = motile_protocol::wire::TurnSummary { changes: Some(changes), ..Default::default() };
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Go")),
            assistant("a", 1, "Done."),
            item("e", 2, ItemKind::TurnEnd { summary }),
        ]);

        let listed = |transcript: &Transcript| {
            let row = &transcript.rows()[2];
            let RowKind::Changes { files, added, removed, entries, .. } = &row.kind else { panic!("the changes") };
            assert_eq!((row.id.as_str(), row.item.as_str(), *files, *added, *removed), ("e/changes", "e", 4, 56, 8));
            let line = |entry: &ChangeEntry| format!("{}{} +{}", "  ".repeat(entry.depth), entry.name, entry.added);
            entries.iter().map(line).collect::<Vec<_>>()
        };
        assert_eq!(
            listed(&transcript),
            [
                "apps/server/src +50",
                "  git.rs +40",
                "  hub.rs +10",
                "crates/core/src/render +5",
                "  rows.rs +5",
                "README.md +1"
            ]
        );
        assert!(matches!(transcript.rows()[3].kind, RowKind::TurnEnd { .. }));

        let splice = transcript.toggle("e/changes/apps/server/src").unwrap();
        assert_eq!((splice.start, splice.remove, splice.rows.len()), (2, 1, 1));
        assert_eq!(
            listed(&transcript),
            ["apps/server/src +50", "crates/core/src/render +5", "  rows.rs +5", "README.md +1"]
        );
    }

    #[test]
    fn the_errors_a_turn_ended_on_come_after_what_it_changed() {
        let file = ChangedFile { path: "a.rs".into(), from: None, change: Change::Modified, added: 1, removed: 0 };
        let changes = TurnChanges { snapshot: "abc".into(), files: vec![file] };
        let summary = motile_protocol::wire::TurnSummary { changes: Some(changes), ..Default::default() };
        let error = |id: &str, seq| item(id, seq, ItemKind::Error { message: "Rate limited".into(), sign_in: None });
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Go")),
            assistant("a", 1, "Working."),
            error("x1", 2),
            error("x2", 3),
            item("e", 4, ItemKind::TurnEnd { summary }),
        ]);
        let ids = transcript.rows().iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids, ["u/0", "a/0", "e/changes", "x1/0", "x2/0", "e/0"]);
    }

    #[test]
    fn hidden_changes_leave_the_turn_and_come_back_as_they_were() {
        let file = ChangedFile { path: "a.rs".into(), from: None, change: Change::Modified, added: 1, removed: 0 };
        let changes = TurnChanges { snapshot: "abc".into(), files: vec![file] };
        let summary = motile_protocol::wire::TurnSummary { changes: Some(changes), ..Default::default() };
        let mut transcript = Transcript::new("");
        transcript.hide_changes(true);
        transcript.load(vec![
            item("u", 0, said("Go")),
            assistant("a", 1, "Done."),
            item("e", 2, ItemKind::TurnEnd { summary }),
        ]);
        let ids = |transcript: &Transcript| transcript.rows().iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&transcript), ["u/0", "a/0", "e/0"]);
        assert_eq!(ids(&transcript.beside()), Vec::<String>::new());
        assert!(transcript.beside().changes_hidden());

        let splice = transcript.hide_changes(false).unwrap();
        assert_eq!((splice.start, splice.remove, splice.rows.len()), (2, 0, 1));
        assert_eq!(ids(&transcript), ["u/0", "a/0", "e/changes", "e/0"]);
    }

    #[test]
    fn a_compaction_says_how_far_it_shrank_the_context_in_a_row_of_its_own() {
        use motile_protocol::wire::TurnSummary;
        let compaction = |before, after| ItemKind::Compaction { before, after };
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            item("u1", 0, said("$compact")),
            item("c1", 1, compaction(Some(21_438), Some(2_856))),
            item("e1", 2, ItemKind::TurnEnd { summary: TurnSummary::default() }),
            item("u2", 3, said("$compact")),
            item("c2", 4, compaction(Some(15_040), None)),
            item("c3", 5, compaction(None, None)),
            item("e2", 6, ItemKind::TurnEnd { summary: TurnSummary::default() }),
        ]);
        assert_eq!(
            outline(&transcript),
            [
                "user",
                "Context compacted · 21k → 2.9k tokens",
                "end",
                "user",
                "Context compacted · 15k tokens before",
                "Context compacted",
                "end"
            ]
        );
    }

    #[test]
    fn a_threads_fold_leaves_its_last_compaction_in_view() {
        let compaction = |id, seq, before| item(id, seq, ItemKind::Compaction { before: Some(before), after: None });
        let read = |id, seq| call(id, seq, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded);
        let end = |seq| item("e", seq, ItemKind::TurnEnd { summary: summary() });
        let worked = vec![
            item("u", 0, said("Fix it")),
            read("t1", 1),
            compaction("c1", 2, 300_000),
            read("t2", 3),
            compaction("c2", 4, 400_000),
            read("t3", 5),
            assistant("a", 6, "Fixed."),
            end(7),
        ];
        let (first, last) = ("Context compacted · 300k tokens before", "Context compacted · 400k tokens before");

        let mut thread = Transcript::new("");
        thread.load(worked.clone());
        assert_eq!(outline(&thread), ["user", "fold", last, "Fixed.", "end folded"]);
        thread.toggle("t1/fold");
        assert_eq!(
            outline(&thread),
            [
                "user",
                "fold open",
                "Read a.rs",
                first,
                "Read a.rs",
                last,
                "Read a.rs",
                "fold end",
                "Fixed.",
                "end folded"
            ],
            "open, each shows where it happened"
        );

        let mut only = Transcript::new("");
        only.load(vec![item("u", 0, said("Hi")), compaction("c", 1, 300_000), assistant("a", 2, "Hello."), end(3)]);
        assert_eq!(outline(&only), ["user", first, "Hello.", "end"], "a compaction alone is no work to fold");

        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(worked);
        assert_eq!(outline(&chat), ["time", "user", "Fixed.", "fold"], "a chat folds them all");
    }

    #[test]
    fn a_handoff_is_a_row_of_its_own_between_two_turns() {
        use motile_protocol::wire::{Agent, HandoffEnd, TurnSummary};
        let end = |agent, model: Option<&str>, name: Option<&str>| HandoffEnd {
            agent,
            model: model.map(str::to_string),
            name: name.map(str::to_string),
            account: None,
            gateway: false,
            pinned: false,
        };
        let user = |id: &str, seq| item(id, seq, said("Go"));
        let read = call("t1", 2, "Read", serde_json::json!({"file_path": "/srv/api/a.rs"}), ToolStatus::Succeeded);
        let from = end(Agent::Claude, Some("claude-opus-5-5"), Some("Claude Opus 5.5"));
        let to = end(Agent::Codex, Some("gpt-6.1-sol"), Some("GPT-6.1-Sol"));
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            user("u1", 0),
            assistant("a1", 1, "Looking."),
            read,
            assistant("a2", 3, "Done."),
            item("e1", 4, ItemKind::TurnEnd { summary: TurnSummary::default() }),
            item("h", 5, ItemKind::Handoff { from, to, by: Actor::Unknown }),
            user("u2", 6),
            assistant("b1", 7, "Sure."),
            item("e2", 8, ItemKind::TurnEnd { summary: TurnSummary::default() }),
        ]);
        assert_eq!(
            outline(&transcript),
            ["user", "fold", "Done.", "end folded", "Opus 5.5 -> 6.1-Sol", "user", "Sure.", "end"]
        );

        let label = |end: HandoffEnd| HandoffLabel::new(&end).label;
        assert_eq!(label(end(Agent::Codex, Some("codex-auto-review"), Some("Codex Auto Review"))), "Codex Auto Review");
        assert_eq!(label(end(Agent::Codex, Some("gpt-6.1-sol"), None)), "gpt-6.1-sol");
        assert_eq!(label(end(Agent::Claude, None, None)), "Claude Code");
        assert_eq!(label(end(Agent::Codex, None, None)), "Codex");

        let on = |account: &str, gateway| {
            let label = HandoffLabel::new(&HandoffEnd {
                account: Some(account.into()),
                gateway,
                ..end(Agent::Claude, None, None)
            });
            (label.account, label.gateway)
        };
        assert_eq!(on("Work", false), (Some("Work".into()), false));
        assert_eq!(on("work@example.com", true), (Some("work@example.com".into()), true));
        assert_eq!(on("Gateway", false), (None, true));
    }

    #[test]
    fn queued_messages_are_the_last_rows_and_say_how_they_wait() {
        use motile_protocol::wire::{Agent, HandoffEnd};
        let message = |id: &str, held| Queued {
            id: id.into(),
            text: "Also this".into(),
            attachments: vec!["/tmp/a/notes.txt".into()],
            media: Vec::new(),
            skills: Vec::new(),
            held,
            steers: false,
            sending: false,
            notice: None,
            by: Actor::Unknown,
            context: None,
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        };
        let statuses = |transcript: &Transcript| {
            let rows = transcript.rows().iter().filter_map(|row| match &row.kind {
                RowKind::Queued { status, .. } => Some(*status),
                _ => None,
            });
            rows.collect::<Vec<_>>()
        };
        let mut transcript = Transcript::new("");
        transcript.load(vec![assistant("a", 0, "Working on it.")]);

        let waiting = vec![message("m1", true), message("m2", false), message("m3", false)];
        let splice = transcript.set_queued(waiting).unwrap();
        assert_eq!((splice.start, splice.remove, splice.rows.len()), (1, 0, 3));
        assert_eq!(statuses(&transcript), ["Held", "Queued", "Queued"]);
        let first = &transcript.rows()[1];
        assert_eq!((first.id.as_str(), first.item.as_str()), ("queued/m1", "m1"));
        assert!(matches!(&first.kind, RowKind::Queued { attachments, .. } if attachments[0].name == "notes.txt"));

        transcript.set_queued(vec![message("m2", false), message("m3", false)]);
        assert_eq!(statuses(&transcript), ["Queued", "Queued"]);

        let to = HandoffEnd {
            agent: Agent::Codex,
            model: Some("gpt-6".into()),
            name: Some("GPT-6-Sol".into()),
            account: None,
            gateway: false,
            pinned: false,
        };
        let switching = |held| Queued { switches_to: Some(to.clone()), ..message("m2", held) };
        let shown = |queued| match &queued_rows(&[queued])[0].kind {
            RowKind::Queued { status, sends, switches_to, .. } => {
                (*status, *sends, switches_to.as_ref().map(|to| to.label.clone()))
            }
            _ => panic!("expected a queued message"),
        };
        assert_eq!(shown(message("m2", false)), ("Queued", Some("Steer"), None));
        assert_eq!(shown(Queued { steers: true, ..message("m2", false) }), (STEERS_SOON, None, None));
        assert_eq!(shown(Queued { steers: true, ..message("m2", true) }), ("Held", Some("Steer"), None));
        assert_eq!(shown(switching(false)), (SWITCHES_AFTER, None, Some("6-Sol".into())));
        assert_eq!(shown(switching(true)), ("Held", Some("Send"), Some("6-Sol".into())));

        // What the agent says next goes above the messages that still wait.
        transcript.upsert(assistant("b", 1, "Still working."), true);
        let kinds: Vec<bool> = transcript.rows().iter().map(|row| matches!(row.kind, RowKind::Queued { .. })).collect();
        assert_eq!(kinds, [false, false, true, true]);
        assert!(transcript.set_queued(Vec::new()).is_some());
        assert!(statuses(&transcript).is_empty());
    }

    #[test]
    fn a_queued_message_becomes_the_users_message_in_one_splice() {
        let message = Queued {
            id: "m1".into(),
            text: "Also this".into(),
            attachments: Vec::new(),
            media: Vec::new(),
            skills: Vec::new(),
            held: false,
            steers: false,
            sending: false,
            notice: None,
            by: Actor::Unknown,
            context: None,
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        };
        let mut transcript = Transcript::new("");
        transcript.load(vec![assistant("a", 0, "Working on it.")]);
        transcript.set_queued(vec![message]);
        let mut rows = transcript.rows().to_vec();

        let user = said("Also this");
        apply(&mut rows, transcript.upsert(item("m1", 1, user), true).unwrap());
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["a/0", "m1/0"]);
        assert!(transcript.set_queued(Vec::new()).is_none());
    }

    #[test]
    fn what_a_monitoring_agent_does_later_is_a_turn_of_its_own() {
        let summary = motile_protocol::wire::TurnSummary::default();
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Watch the deploy")),
            call(
                "t1",
                1,
                "Monitor",
                serde_json::json!({"command": "./status", "description": "deploy"}),
                ToolStatus::Succeeded,
            ),
            assistant("a1", 2, "Watching."),
            item("e1", 3, ItemKind::TurnEnd { summary: summary.clone() }),
            call("t2", 4, "Bash", serde_json::json!({"command": "./logs"}), ToolStatus::Succeeded),
            assistant("a2", 5, "It is healthy."),
            item("e2", 6, ItemKind::TurnEnd { summary }),
            call("t3", 7, "Bash", serde_json::json!({"command": "./logs"}), ToolStatus::Running),
        ]);
        assert_eq!(
            outline(&transcript),
            ["user", "fold", "Watching.", "end folded", "fold", "It is healthy.", "end folded", "Running ./logs"]
        );
    }

    #[test]
    fn a_turn_with_one_message_or_an_error_is_shown_as_it_is() {
        let summary = motile_protocol::wire::TurnSummary::default();
        let mut short = Transcript::new("");
        short.load(vec![
            item("u", 0, said("Hi")),
            assistant("a", 1, "Hello."),
            item("e", 2, ItemKind::TurnEnd { summary: summary.clone() }),
        ]);
        assert_eq!(outline(&short), ["user", "Hello.", "end"]);

        let mut failed = Transcript::new("");
        failed.load(vec![
            item("u", 0, said("Hi")),
            call("t", 1, "Bash", serde_json::json!({"command": "ls"}), ToolStatus::Succeeded),
            assistant("a", 2, "Listing."),
            item("x", 3, ItemKind::Error { message: "The agent stopped.".into(), sign_in: None }),
            item("e", 4, ItemKind::TurnEnd { summary }),
        ]);
        assert_eq!(outline(&failed), ["user", "Ran ls", "Listing.", "other", "end"]);
    }

    #[test]
    fn a_tool_call_that_waits_for_approval_is_worded_like_the_others() {
        let transcript = Transcript::new("/srv/api");
        let input = serde_json::json!({"file_path": "/srv/api/greet.py", "old_string": "a", "new_string": "b"});
        let approval = Approval { id: "r1".into(), tool_name: "Edit".into(), input: input.to_string() };
        let waiting = transcript.waiting(&approval);
        assert_eq!((waiting.id.as_str(), waiting.title.as_str(), waiting.target.as_str()), ("r1", "Edit", "greet.py"));
        assert_eq!((waiting.allow, waiting.refuse, waiting.questions.len()), ("Allow", "Refuse", 0));
        assert!(waiting.spans.is_empty());

        let changes =
            serde_json::json!([{"path": "/srv/api/a.rs"}, {"path": "/srv/web/b.rs"}, {"path": "/srv/api/a.rs"}]);
        let input = serde_json::json!({"file_path": "/srv/api/a.rs", "changes": changes});
        let approval = Approval { id: "r4".into(), tool_name: "Edit".into(), input: input.to_string() };
        assert_eq!(transcript.waiting(&approval).target, "a.rs\n/srv/web/b.rs", "every file it would change");

        let input = serde_json::json!({"description": "Use folders outside the project", "permissions": ["/etc/*"]});
        let approval = Approval { id: "r5".into(), tool_name: "Permissions".into(), input: input.to_string() };
        assert_eq!(transcript.waiting(&approval).target, "Use folders outside the project\n/etc/*");

        let input = serde_json::json!({"command": "cd /srv/api\ncargo test"});
        let approval = Approval { id: "r3".into(), tool_name: "Bash".into(), input: input.to_string() };
        let waiting = transcript.waiting(&approval);
        assert_eq!(waiting.target, "cd /srv/api\ncargo test");
        assert!(!waiting.spans.is_empty());

        let options = serde_json::json!([
            {"label": "Red", "description": "Warm"},
            {"label": "Blue (Recommended)", "description": "Calm"}
        ]);
        let input =
            serde_json::json!({"questions": [{"question": "Which color?", "options": options, "multiSelect": true}]});
        let approval = Approval { id: "r2".into(), tool_name: "AskUserQuestion".into(), input: input.to_string() };
        let waiting = transcript.waiting(&approval);
        let question = &waiting.questions[0];
        assert_eq!((waiting.allow, question.text.as_str(), question.multiple), ("Answer", "Which color?", true));
        assert_eq!(question.options[0], Choice { label: "Red".into(), detail: "Warm".into(), recommended: false });
        assert_eq!(question.options[1], Choice { label: "Blue".into(), detail: "Calm".into(), recommended: true });

        let approval = Approval { id: "r3".into(), tool_name: "ExitPlanMode".into(), input: "{}".into() };
        let waiting = transcript.waiting(&approval);
        assert_eq!(
            (waiting.title.as_str(), waiting.allow, waiting.refuse),
            ("The plan is ready", "Implement", "Keep planning")
        );
    }

    fn places(moved_to: Option<&str>, moved_from: Option<(&str, f64)>) -> Places {
        let at = |server: &str| ThreadAt { server: server.into(), thread_id: format!("on-{server}") };
        let names = [("s".to_string(), "studio".to_string()), ("w".to_string(), "workshop".to_string())];
        Places {
            server_id: "s".into(),
            names: names.into_iter().collect(),
            moved_to: moved_to.map(|server| Moved::new(true, &at(server), "workshop".into())),
            moved_from: moved_from.map(|(server, since)| (Moved::new(false, &at(server), "studio".into()), since)),
            models: Vec::new(),
            servers: Vec::new(),
            bots: Vec::new(),
        }
    }

    fn moved_rows(transcript: &Transcript) -> Vec<(usize, Value)> {
        let rows = transcript.rows().iter().enumerate();
        rows.filter(|(_, row)| matches!(row.kind, RowKind::Moved { .. }))
            .map(|(index, row)| (index, serde_json::to_value(row).unwrap()))
            .collect()
    }

    #[test]
    fn a_moved_thread_says_where_it_went_at_its_end_and_where_it_came_from_above_what_it_did_since() {
        let at = |mut item: Item, created_at: f64| {
            item.created_at = created_at;
            item
        };
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![
            at(item("a", 0, said("Fix the deploy")), 1.0),
            at(assistant("b", 1, "Fixed."), 2.0),
            at(item("c", 2, said("Now the tests")), 5.0),
        ]);

        assert!(transcript.set_places(places(None, Some(("s", 4.0)))).is_some());
        let [(index, row)] = &moved_rows(&transcript)[..] else { panic!("one moved row") };
        let below = &transcript.rows()[index + 1];
        assert!(
            below.item == "c" && matches!(below.kind, RowKind::User { .. }) && transcript.rows()[index - 1].item == "b"
        );
        assert_eq!(
            (&row["kind"], &row["label"], &row["to"], &row["server_id"], &row["thread_id"]),
            (&"moved".into(), &"Moved from studio".into(), &false.into(), &"s".into(), &"on-s".into())
        );

        transcript.set_places(places(Some("w"), None));
        let [(index, row)] = &moved_rows(&transcript)[..] else { panic!("one moved row") };
        assert_eq!((*index, &row["label"]), (transcript.rows().len() - 1, &"Moved to workshop".into()));
        assert!(transcript.set_places(places(Some("w"), None)).is_none());
    }

    #[test]
    fn a_model_a_message_names_is_a_chip_named_by_the_servers_once_they_run_it() {
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![item("a", 0, said("Have model:claude-code/claude-opus-5-5 review it"))]);
        let chip = |transcript: &Transcript| serde_json::to_value(&transcript.rows()[0]).unwrap()["skills"][0].clone();
        assert_eq!(
            (chip(&transcript)["label"].as_str(), chip(&transcript)["start"].as_u64()),
            (Some("claude-opus-5-5"), Some(5))
        );
        assert_eq!(chip(&transcript)["model"]["written"], "model:claude-code/claude-opus-5-5");

        let opus = KnownModel {
            agent: Agent::Claude,
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
            contexts: Vec::new(),
        };
        assert!(transcript.set_places(Places { models: vec![opus], ..places(None, None) }).is_some());
        assert_eq!(chip(&transcript)["label"], "Claude Opus 5.5");
    }

    #[test]
    fn a_server_a_message_names_is_a_chip_with_its_name_and_icon_once_the_account_has_it() {
        let mut transcript = Transcript::new("/srv/api");
        transcript.load(vec![item("a", 0, said("Run it on [box](motile://server/w1)"))]);
        let chip = |transcript: &Transcript| serde_json::to_value(&transcript.rows()[0]).unwrap()["skills"][0].clone();
        assert_eq!(
            (chip(&transcript)["label"].as_str(), chip(&transcript)["server"]["icon"].as_str()),
            (Some("box"), Some("server"))
        );

        let workshop =
            KnownServer { id: "w1".into(), name: "workshop".into(), icon: "pc-case".into(), ..KnownServer::default() };
        assert!(transcript.set_places(Places { servers: vec![workshop], ..places(None, None) }).is_some());
        assert_eq!(
            (chip(&transcript)["label"].as_str(), chip(&transcript)["server"]["icon"].as_str()),
            (Some("workshop"), Some("pc-case"))
        );
    }

    #[test]
    fn an_agent_of_another_server_is_named_with_its_server() {
        let mut message = item("a", 0, said("Look over greet.py"));
        if let ItemKind::User { by, .. } = &mut message.kind {
            *by = Actor::Agent {
                thread_id: "lead".into(),
                agent: Agent::Claude,
                account: "a".into(),
                model: String::new(),
                effort: None,
                server: Some("w".into()),
            };
        }
        let mut remote = agent_call("t1", 1, "Review", Some("Reading a.rs"), ToolStatus::Running);
        let ItemKind::Tool { call } = &mut remote.kind else { unreachable!() };
        call.agent.as_mut().unwrap().runs_on = Some(Box::new(motile_protocol::wire::RunsOn {
            agent: Agent::Codex,
            model: None,
            account: None,
            gateway: false,
            pinned: false,
            thread_id: Some("child".into()),
            server: Some("w".into()),
        }));
        let mut transcript = Transcript::new("/srv/api");
        transcript.set_places(places(None, None));
        transcript.load(vec![message, remote]);

        let sender = serde_json::to_value(&transcript.rows()[0]).unwrap()["sender"].clone();
        assert_eq!(
            (&sender["thread_id"], &sender["server_id"], &sender["server"]),
            (&"lead".into(), &"w".into(), &"workshop".into())
        );
        let agent = agent_row(&transcript, 1);
        assert_eq!(
            (agent.thread.as_deref(), agent.server_id.as_deref(), agent.server.as_deref()),
            (Some("child"), Some("w"), Some("workshop"))
        );
    }

    #[test]
    fn asks_to_link_servers_and_to_move_the_thread_have_cards_of_their_own() {
        let mut transcript = Transcript::new("/srv/api");
        transcript.set_places(places(None, None));
        let input = serde_json::json!({"from": "s", "to": "w", "reason": "Run the tests on the GPU"});
        let approval = Approval { id: "r1".into(), tool_name: LINK_ASK_TOOL.into(), input: input.to_string() };
        let waiting = transcript.waiting(&approval);
        assert_eq!(
            (waiting.title.as_str(), waiting.target.as_str(), waiting.allow, waiting.refuse),
            ("Link studio to workshop", "Run the tests on the GPU", "Link", "Refuse")
        );
        let card = serde_json::to_value(&waiting.card).unwrap();
        assert_eq!((&card["kind"], &card["to_name"]), (&"link".into(), &"workshop".into()));
        assert_eq!(
            card["choices"],
            serde_json::json!([
                {"direction": "both", "label": "Both Ways", "detail": "Each controls the other"},
                {"direction": "one_way", "label": "One Way", "detail": "Only studio controls workshop"},
            ])
        );

        let input = serde_json::json!({"to": "w", "linked": false});
        let approval = Approval { id: "r2".into(), tool_name: MOVE_ASK_TOOL.into(), input: input.to_string() };
        let waiting = transcript.waiting(&approval);
        assert_eq!((waiting.title.as_str(), waiting.allow, waiting.refuse), ("Move to workshop", "Move", "Keep Here"));
        let card = serde_json::to_value(&waiting.card).unwrap();
        assert_eq!(
            (&card["kind"], &card["from_name"], &card["links_first"]),
            (&"move".into(), &"studio".into(), &"studio and workshop will be connected both ways first.".into())
        );

        let approval = Approval { id: "r3".into(), tool_name: "Edit".into(), input: "{}".into() };
        assert_eq!(transcript.waiting(&approval).card, None);
    }

    #[test]
    fn a_plan_is_shown_as_prose_and_not_put_away_with_the_tool_calls() {
        let mut transcript = Transcript::new("");
        transcript.load(vec![
            item("u", 0, said("Plan it")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            call("t2", 2, "ToolSearch", serde_json::json!({"query": "select:ExitPlanMode"}), ToolStatus::Succeeded),
            call("p", 3, "ExitPlanMode", serde_json::json!({"plan": "Add `hello`."}), ToolStatus::Running),
        ]);
        assert_eq!(outline(&transcript), ["user", "[Read 1 file and used 1 tool]", "Add hello."]);
    }

    #[test]
    fn calls_with_no_words_of_their_own_are_counted_together_as_tools() {
        let mut transcript = Transcript::new("");
        let screen = format!("{}click", computer_use::TOOL_PREFIX);
        transcript.load(vec![
            item("u", 0, said("Look")),
            call("t1", 1, "Bash", serde_json::json!({"command": "ls"}), ToolStatus::Succeeded),
            call("t2", 2, &screen, serde_json::json!({}), ToolStatus::Succeeded),
            call("t3", 3, "mcp__linear__get_issue", serde_json::json!({}), ToolStatus::Succeeded),
            assistant("a", 4, "Done."),
        ]);
        assert_eq!(outline(&transcript), ["user", "[Ran 1 command and used 2 tools]", "Done."]);
    }

    fn shown(tool: &Tool) -> Vec<(PartKind, &str)> {
        tool.parts.iter().map(|part| (part.kind, part.text.as_str())).collect()
    }

    #[test]
    fn an_opened_command_is_coloured_once_the_client_asks() {
        let mut transcript = Transcript::new("");
        let command = "cat > colours.py <<'PY'\nprint(1)\nPY";
        transcript.load(vec![call("t", 0, "Bash", serde_json::json!({"command": command}), ToolStatus::Running)]);
        let row_id = transcript.rows()[0].id.clone();
        let mut asked = transcript.unhighlighted(std::slice::from_ref(&row_id));
        let Uncoloured { para, language, code, .. } = asked.pop().expect("the command has no colours yet");
        let spans = highlight::highlight(&language, &code);
        assert!(transcript.set_para_spans(&row_id, para.unwrap(), &code, spans).is_some());
        assert!(transcript.unhighlighted(&[row_id]).is_empty());
    }

    #[test]
    fn tool_calls_are_worded_for_a_person() {
        let running = tool("Bash", serde_json::json!({"command": "cargo test\ncargo clippy"}), ToolStatus::Running);
        assert_eq!((running.verb.as_str(), running.target.as_str()), ("Running", "cargo test …"));
        assert_eq!(shown(&running), [(PartKind::Command, "cargo test\ncargo clippy")]);

        let read = tool("Read", serde_json::json!({"file_path": "/srv/api/src/main.rs"}), ToolStatus::Succeeded);
        assert_eq!((read.verb.as_str(), read.target.as_str(), read.icon), ("Read", "src/main.rs", "file"));

        let edit = serde_json::json!({"file_path": "/etc/hosts", "old_string": "a\nb", "new_string": "c"});
        let edited = tool("Edit", edit, ToolStatus::Succeeded);
        assert_eq!((edited.target.as_str(), shown(&edited)), ("/etc/hosts", vec![(PartKind::Diff, "-a\n-b\n+c")]));
        let changes = serde_json::json!([{"path": "/srv/api/a.rs", "kind": "update", "diff": "@@ -1 +1 @@\n-a\n+b"}]);
        let changed =
            tool("Edit", serde_json::json!({"file_path": "/srv/api/a.rs", "changes": changes}), ToolStatus::Succeeded);
        assert_eq!((changed.target.as_str(), shown(&changed)), ("a.rs", vec![(PartKind::Diff, "@@ -1 +1 @@\n-a\n+b")]));

        let monitor = serde_json::json!({"command": "tail -f deploy.log", "description": "deploy log"});
        let watching = tool("Monitor", monitor, ToolStatus::Succeeded);
        assert_eq!(
            (watching.verb.as_str(), watching.target.as_str(), watching.icon),
            ("Started watching", "deploy log", "watch")
        );
        assert_eq!(shown(&watching), [(PartKind::Command, "tail -f deploy.log")]);

        let mcp = tool("mcp__linear__get_issue", serde_json::json!({"id": "UNB-1"}), ToolStatus::Failed);
        assert_eq!((mcp.verb.as_str(), mcp.target.as_str()), ("Used", "linear: get_issue"));

        let asked = tool("mcp__motile__use_screen", serde_json::json!({}), ToolStatus::Succeeded);
        assert_eq!((asked.verb.as_str(), asked.target.as_str(), asked.icon), ("Connected to the screen", "", "screen"));
    }

    #[test]
    fn a_group_chat_s_mentions_of_its_members_are_chips_in_messages_and_replies() {
        let member = |bot_id: &str, name: &str| MemberView {
            bot_id: bot_id.into(),
            name: name.into(),
            drawing: crate::bots::drawing(motile_protocol::wire::BotShape::Blob),
            color: motile_protocol::wire::BotColor::Blue.token(),
        };
        let mut transcript = Transcript::new("/srv");
        transcript.load(vec![
            item("u", 0, said("@Scout check, mail@scout.dev and @Nobody")),
            assistant("a", 1, "Over to you, @ledger. `@Scout` stays code."),
        ]);
        let chips = |transcript: &Transcript| -> Vec<(u32, u32, String)> {
            let rows = transcript.rows().iter();
            let chips = rows.flat_map(|row| match &row.kind {
                RowKind::User { skills, .. } => skills.clone(),
                RowKind::Prose { prose } => prose.chips.clone(),
                _ => Vec::new(),
            });
            chips.filter_map(|chip| Some((chip.start, chip.len, chip.member?.bot_id))).collect()
        };
        assert!(chips(&transcript).is_empty(), "only a group chat's members are chips");

        assert!(transcript.set_chat(Some(vec![member("s", "Scout"), member("l", "Ledger")])).is_some());
        assert_eq!(chips(&transcript), [(0, 6, "s".to_string()), (13, 7, "l".to_string())]);
        let reply = transcript.rows().iter().find_map(|row| match &row.kind {
            RowKind::Prose { prose } => Some(prose.text.clone()),
            _ => None,
        });
        assert_eq!(reply.as_deref(), Some("Over to you, \u{a0}ledger. @Scout stays code."), "the @ is the face's room");
        assert!(transcript.set_chat(Some(vec![member("s", "Scout"), member("l", "Ledger")])).is_none());
    }

    #[test]
    fn a_chat_s_message_is_one_bubble_around_its_text_code_and_programs_and_the_time_ends_a_run() {
        let at = |mut item: Item, created_at: f64| {
            item.created_at = created_at;
            item
        };
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            at(item("u", 0, said("List them")), 10.0),
            at(assistant("a", 1, "Here they are:\n\n```sh\nls\n```\n\nThat's all."), 10.0),
            at(assistant("b", 2, "Short."), 10.0),
            at(assistant("c", 3, "Later."), 10.0 + 2.0 * 3600.0),
        ]);
        let parts: Vec<(&str, bool, bool, bool, bool, bool)> = chat
            .rows()
            .iter()
            .filter_map(|row| {
                let bubble = row.bubble.as_ref()?;
                let kind = if matches!(row.kind, RowKind::Code { .. }) { "code" } else { "prose" };
                Some((kind, bubble.joins_above, bubble.joins_below, bubble.wide, bubble.first, bubble.last))
            })
            .collect();
        assert_eq!(
            parts,
            [
                ("prose", false, true, true, true, false),
                ("code", true, true, true, false, false),
                ("prose", true, false, true, false, false),
                ("prose", false, false, false, false, true),
                ("prose", false, false, false, true, true),
            ]
        );
        let sent: Vec<Option<f64>> =
            chat.rows().iter().filter_map(|row| row.bubble.as_ref()).map(|bubble| bubble.at).collect();
        assert_eq!(
            sent,
            [None, None, Some(10.0), Some(10.0), Some(10.0 + 2.0 * 3600.0)],
            "a message's last part says when it was sent"
        );
        let under_time: Vec<&str> =
            chat.rows().iter().filter(|row| row.under_line).map(|row| row.item.as_str()).collect();
        assert_eq!(under_time, ["u", "c"], "a message under the time keeps no gap of its own");
    }

    #[test]
    fn a_chat_s_reply_that_starts_with_an_agent_keeps_the_speaker_s_gap_above_the_agent() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Ask another server to look over the deploys")),
            agent_call("t", 1, "Check the deploys", None, ToolStatus::Succeeded),
            assistant("a", 2, "It looked them over."),
            item("u2", 3, said("Thanks")),
            assistant("b", 4, "Any time."),
        ]);
        let gaps: Vec<(&str, bool)> = chat
            .rows()
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::User { work_below, .. } => Some(("user", *work_below)),
                RowKind::Prose { .. } => row.bubble.as_ref().map(|bubble| ("bubble", bubble.after_work)),
                RowKind::Agent { .. } => Some(("agent", false)),
                _ => None,
            })
            .collect();
        assert_eq!(gaps, [("user", true), ("agent", false), ("bubble", true), ("user", false), ("bubble", false)]);
    }

    #[test]
    fn a_chat_s_agent_right_under_a_bubble_keeps_a_run_s_gap_above_it() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Ship the models")),
            assistant("a", 1, "The uploads are done."),
            item("e1", 2, ItemKind::TurnEnd { summary: summary() }),
            agent_call("t", 3, "Open the worker's pull request", None, ToolStatus::Succeeded),
            assistant("b", 4, "Everything is done."),
            item("e2", 5, ItemKind::TurnEnd { summary: summary() }),
        ]);
        let agents: Vec<bool> = chat
            .rows()
            .iter()
            .filter(|row| matches!(row.kind, RowKind::Agent { .. }))
            .map(|row| row.under_bubble)
            .collect();
        assert_eq!(agents, [true]);
        let marked = chat.rows().iter().filter(|row| row.under_bubble).count();
        assert_eq!(marked, 1, "only the agent's row keeps it");
    }

    #[test]
    fn a_chat_s_fold_knows_when_it_is_right_under_its_answer() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Look into it")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            assistant("a", 2, "It looks fine."),
            item("e1", 3, ItemKind::TurnEnd { summary: summary() }),
            item("u2", 4, said("And the tests")),
            call("t2", 5, "Read", serde_json::json!({"file_path": "b.rs"}), ToolStatus::Succeeded),
            item("u3", 6, said("Never mind")),
            assistant("b", 7, "Stopped."),
            item("e2", 8, ItemKind::TurnEnd { summary: summary() }),
        ]);
        let folds: Vec<bool> = chat
            .rows()
            .iter()
            .filter(|row| matches!(row.kind, RowKind::Fold { .. }))
            .map(|row| row.under_bubble)
            .collect();
        assert_eq!(folds, [true, false], "the second fold stands under the user's message, not a bubble");
    }

    #[test]
    fn a_chat_s_message_right_under_another_of_the_user_s_keeps_a_run_s_gap() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Make the images")),
            assistant("a", 1, "On it."),
            item("u2", 2, said("Not too fast")),
            item("u3", 3, said("We have time")),
            item("u4", 4, said("No rush")),
            assistant("b", 5, "Slowing down."),
            item("u5", 6, said("Thanks")),
        ]);
        let runs: Vec<bool> = chat
            .rows()
            .iter()
            .filter_map(|row| match row.kind {
                RowKind::User { after_own, .. } => Some(after_own),
                _ => None,
            })
            .collect();
        assert_eq!(runs, [false, false, true, true, false]);
    }

    #[test]
    fn a_chat_s_queued_message_keeps_a_run_s_gap_under_another_of_the_user_s() {
        let message = |id: &str| Queued {
            id: id.into(),
            text: "Also this".into(),
            attachments: Vec::new(),
            media: Vec::new(),
            skills: Vec::new(),
            held: false,
            steers: false,
            sending: false,
            notice: None,
            by: Actor::Unknown,
            context: None,
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        };
        let runs = |chat: &Transcript| {
            let rows = chat.rows().iter().filter_map(|row| match row.kind {
                RowKind::User { after_own, .. } => Some(("user", after_own)),
                RowKind::Queued { after_own, .. } => Some(("queued", after_own)),
                _ => None,
            });
            rows.collect::<Vec<_>>()
        };
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![item("u", 0, said("Make the images")), assistant("a", 1, "On it.")]);
        chat.set_queued(vec![message("m1"), message("m2"), message("m3")]);
        assert_eq!(runs(&chat), [("user", false), ("queued", false), ("queued", true), ("queued", true)]);

        chat.upsert(item("u2", 2, said("Not too fast")), true);
        assert_eq!(
            runs(&chat),
            [("user", false), ("user", false), ("queued", true), ("queued", true), ("queued", true)]
        );
    }

    #[test]
    fn a_bot_s_message_after_its_turn_s_fold_starts_a_run_of_its_own() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Ask an agent in the background")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            assistant("a", 2, "An agent is on it."),
            item("e1", 3, ItemKind::TurnEnd { summary: summary() }),
            call("t2", 4, "Read", serde_json::json!({"file_path": "b.rs"}), ToolStatus::Succeeded),
            assistant("b", 5, "It found nothing."),
            item("e2", 6, ItemKind::TurnEnd { summary: summary() }),
        ]);
        let bubbles = |chat: &Transcript| -> Vec<(bool, bool, bool)> {
            let bubbles = chat.rows().iter().filter_map(|row| row.bubble.as_ref());
            bubbles.map(|bubble| (bubble.first, bubble.last, bubble.after_work)).collect()
        };
        let gaps = |chat: &Transcript| -> Vec<(bool, bool)> {
            chat.rows().iter().skip(2).map(|row| (row.gap_below, row.under_line)).collect()
        };
        assert_eq!(outline(&chat), ["time", "user", "An agent is on it.", "fold", "It found nothing.", "fold"]);
        assert_eq!(bubbles(&chat), [(true, true, false), (true, true, false)]);
        assert_eq!(
            gaps(&chat),
            [(false, false), (true, false), (false, true), (true, false)],
            "a fold keeps the gap under it, and the message under it keeps none"
        );
        chat.toggle(&chat.rows()[3].id.clone());
        assert_eq!(
            outline(&chat),
            ["time", "user", "An agent is on it.", "fold open", "Read a.rs", "It found nothing.", "fold"]
        );
        assert_eq!(bubbles(&chat), [(true, true, false), (true, true, false)], "nor after what an open fold shows");
        assert_eq!(
            gaps(&chat),
            [(false, false), (false, false), (true, false), (false, true), (true, false)],
            "an open fold's last call keeps it"
        );
    }

    #[test]
    fn a_fold_under_a_message_keeps_the_only_gap_between_them() {
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![
            item("u", 0, said("Look into it")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            item("u2", 2, said("And the tests")),
            assistant("a", 3, "Both look fine."),
            item("e", 4, ItemKind::TurnEnd { summary: summary() }),
        ]);
        let users: Vec<(bool, bool)> = chat
            .rows()
            .iter()
            .filter_map(|row| match row.kind {
                RowKind::User { work_below, .. } => Some((work_below, row.under_line)),
                _ => None,
            })
            .collect();
        assert_eq!(outline(&chat)[1..3], ["user", "fold"]);
        assert_eq!(users, [(false, true), (false, true)], "the first under the time, the second under the fold");

        let fold = chat.rows()[2].id.clone();
        chat.load(vec![
            item("u", 0, said("Look into it")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            assistant("p", 2, "The tests are next."),
            item("u2", 3, said("And the docs")),
            assistant("a", 4, "Both look fine."),
            item("e", 5, ItemKind::TurnEnd { summary: summary() }),
        ]);
        chat.toggle(&fold);
        let gaps: Vec<(bool, bool)> = chat.rows()[3..6].iter().map(|row| (row.gap_below, row.under_line)).collect();
        assert_eq!(outline(&chat)[3..6], ["Read a.rs", "The tests are next.", "user"]);
        assert_eq!(
            gaps,
            [(false, false), (true, false), (false, true)],
            "what it said before the steer ends the open fold"
        );
    }

    #[test]
    fn a_chat_says_when_a_message_sent_next_gets_the_time_above_it() {
        use chrono::TimeZone;
        let local =
            |hour, minute| chrono::Local.with_ymd_and_hms(2026, 3, 10, hour, minute, 0).unwrap().timestamp() as f64;
        let said_at = |id: &str, seq, created_at| {
            let mut said = item(id, seq, said("Hi"));
            said.created_at = created_at;
            said
        };
        let mut thread = Transcript::new("");
        thread.load(vec![said_at("u", 0, local(12, 0))]);
        assert_eq!(thread.time_after(), None, "a thread isn't a chat");

        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(Vec::new());
        assert_eq!(chat.time_after(), Some(0.0), "the first message gets the time");
        chat.load(vec![said_at("u", 0, local(12, 0))]);
        assert_eq!(chat.time_after(), Some(local(13, 0)), "an hour after the last message");
        chat.load(vec![said_at("u", 0, local(23, 30))]);
        let midnight = chrono::Local.with_ymd_and_hms(2026, 3, 11, 0, 0, 0).unwrap().timestamp() as f64;
        assert_eq!(chat.time_after(), Some(midnight), "or on the next day, if that comes first");
    }

    #[test]
    fn a_chat_s_replies_are_bubbles_in_runs_with_the_time_above_after_a_pause_and_its_work_under_them() {
        use motile_protocol::wire::{BotColor, BotFace, BotShape};
        let at = |mut item: Item, created_at: f64| {
            item.created_at = created_at;
            item
        };
        let member = |id: &str, seq, bot_id: &str, name: &str| {
            let face = BotFace { shape: BotShape::Square, color: BotColor::Amber };
            at(
                item(id, seq, ItemKind::MemberTurn { bot_id: bot_id.into(), name: name.into(), face, quiet: false }),
                10.0,
            )
        };
        let by = |mut item: Item, bot_id: &str| {
            item.actor = Actor::Bot { bot_id: bot_id.into(), name: bot_id.into(), face: None };
            at(item, 10.0)
        };
        let face = |bot_id: &str| MemberView {
            bot_id: bot_id.into(),
            name: bot_id.into(),
            drawing: crate::bots::drawing(BotShape::Blob),
            color: BotColor::Blue.token(),
        };
        let mut routine = call(
            "t",
            2,
            "mcp__motile__create_routine",
            serde_json::json!({"name": "Check the deploys"}),
            ToolStatus::Succeeded,
        );
        routine.created_at = 10.0;
        let mut transcript = Transcript::new("");
        transcript.set_chat(Some(vec![face("scout"), face("ledger")]));
        transcript.load(vec![
            at(item("u", 0, said("Watch the deploys, and the invoices?")), 10.0),
            member("m1", 1, "scout", "Scout"),
            by(routine, "scout"),
            by(assistant("a1", 3, "On it."), "scout"),
            by(item("e1", 4, ItemKind::TurnEnd { summary: summary() }), "scout"),
            member("m2", 5, "ledger", "Ledger"),
            by(assistant("a2", 6, "Two are due."), "ledger"),
            by(item("e2", 7, ItemKind::TurnEnd { summary: summary() }), "ledger"),
            at(item("u2", 8, said("Thanks")), 10.0 + 2.0 * 3600.0),
        ]);
        let bubbles = |transcript: &Transcript| -> Vec<(String, Option<String>, bool, bool)> {
            let rows = transcript.rows().iter();
            rows.filter_map(|row| match &row.kind {
                RowKind::Prose { prose } => row.bubble.as_ref().map(|bubble| {
                    let member = bubble.member.as_ref().map(|member| member.bot_id.clone());
                    (prose.text.clone(), member, bubble.first, bubble.last)
                }),
                _ => None,
            })
            .collect()
        };
        assert_eq!(
            outline(&transcript),
            ["time", "user", "Created routine · Check the deploys", "On it.", "Two are due.", "time", "user"],
            "a turn that only made a routine has no fold"
        );
        assert_eq!(
            bubbles(&transcript),
            [
                ("On it.".into(), Some("scout".into()), true, true),
                ("Two are due.".into(), Some("ledger".into()), true, true)
            ]
        );
        let under_line: Vec<bool> = transcript
            .rows()
            .iter()
            .filter_map(|row| match &row.kind {
                RowKind::Prose { .. } => row.bubble.as_ref().map(|_| row.under_line),
                _ => None,
            })
            .collect();
        assert_eq!(under_line, [true, false], "a bubble under the routine's line keeps no gap of its own above it");
        let apart: Vec<bool> = transcript.rows().iter().map(|row| row.apart).collect();
        assert_eq!(apart, [false, false, true, false, false, false, false], "a line across the chat stands apart");

        let mut bot = Transcript::new("");
        bot.set_chat(Some(Vec::new()));
        bot.load(vec![item("u", 0, said("Hi")), assistant("a1", 1, "Hello."), assistant("a2", 2, "What should I do?")]);
        assert_eq!(outline(&bot), ["time", "user", "Hello.", "What should I do?"]);
        assert_eq!(
            bubbles(&bot),
            [("Hello.".into(), None, true, false), ("What should I do?".into(), None, false, true)]
        );

        let mut working = Transcript::new("");
        working.set_chat(Some(Vec::new()));
        let read = call("t", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded);
        working.load(vec![item("u", 0, said("Look")), read]);
        assert_eq!(outline(&working), ["time", "user"], "a chat doesn't show the calls its bot makes");
        working.upsert(assistant("a", 2, "Done."), true);
        working.upsert(item("e", 3, ItemKind::TurnEnd { summary: summary() }), true);
        assert_eq!(outline(&working), ["time", "user", "Done.", "fold"]);
        working.toggle(&working.rows()[3].id.clone());
        assert_eq!(outline(&working), ["time", "user", "Done.", "fold open", "Read a.rs"]);

        let mut talking = Transcript::new("");
        talking.set_chat(Some(Vec::new()));
        let read = call("t", 2, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded);
        talking.load(vec![
            item("u", 0, said("Look")),
            assistant("a1", 1, "Looking."),
            read,
            assistant("a2", 3, "Done."),
            item("e", 4, ItemKind::TurnEnd { summary: summary() }),
        ]);
        talking.toggle(&talking.rows()[3].id.clone());
        assert_eq!(outline(&talking), ["time", "user", "Done.", "fold open", "Looking.", "Read a.rs"]);
        assert_eq!(
            bubbles(&talking),
            [("Done.".into(), None, true, true)],
            "what the bot said on its way to the answer is its work's, not a bubble"
        );
        let in_fold: Vec<bool> = talking.rows().iter().map(|row| row.in_fold).collect();
        assert_eq!(in_fold, [false, false, false, false, true, true], "the fold's work starts where its words do");

        let mut scheduling = Transcript::new("");
        scheduling.set_chat(Some(Vec::new()));
        let routine = serde_json::json!({"name": "Check the deploys"});
        scheduling.load(vec![
            item("u", 0, said("Check the deploys every morning")),
            call("t1", 1, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded),
            call("t2", 2, "mcp__motile__create_routine", routine, ToolStatus::Succeeded),
            assistant("a", 3, "Done."),
            item("e", 4, ItemKind::TurnEnd { summary: summary() }),
        ]);
        assert_eq!(outline(&scheduling), ["time", "user", "Created routine · Check the deploys", "Done.", "fold"]);
        scheduling.toggle(&scheduling.rows()[4].id.clone());
        assert_eq!(
            outline(&scheduling),
            ["time", "user", "Created routine · Check the deploys", "Done.", "fold open", "Read a.rs"],
            "opening the fold leaves what stays in view above the answer"
        );

        let saved = |id: &str, seq| {
            let input = serde_json::json!({"slug": "ci-health", "title": "CI health", "program": "root = Card([])"});
            let mut saved = call(id, seq, pages::SAVE_PAGE_TOOL, input, ToolStatus::Succeeded);
            let ItemKind::Tool { call } = &mut saved.kind else { unreachable!() };
            let page = serde_json::json!({"id": "p", "slug": "ci-health", "title": "CI health", "description": "Builds",
                "updated_at": 1.0, "version": 2});
            call.output = Some(page.to_string());
            saved
        };
        let mut pages = Transcript::new("");
        pages.set_chat(Some(Vec::new()));
        pages.load(vec![
            item("u1", 0, said("Make a page")),
            saved("p1", 1),
            assistant("a1", 2, "Saved."),
            item("e1", 3, ItemKind::TurnEnd { summary: summary() }),
            item("u2", 4, said("Update it")),
            saved("p2", 5),
            assistant("a2", 6, "Updated."),
            item("e2", 7, ItemKind::TurnEnd { summary: summary() }),
        ]);
        assert_eq!(
            outline(&pages),
            [
                "time",
                "user",
                "Updated page · CI health",
                "Saved.",
                "user",
                "page ci-health: CI health · Builds",
                "Updated."
            ],
            "only the latest save of a page is its card"
        );
    }

    #[test]
    fn a_chat_s_working_line_opens_onto_what_its_turn_has_done_and_becomes_the_turn_s_fold() {
        let read = |id: &str, seq, status| call(id, seq, "Read", serde_json::json!({"file_path": "a.rs"}), status);
        let run = |id: &str, seq, status| call(id, seq, "Bash", serde_json::json!({"command": "make"}), status);
        let working = Activity { running: true, started_at: Some(5.0), ..Activity::default() };
        let toggle_fold = |chat: &mut Transcript| {
            let fold = chat.rows().iter().rfind(|row| matches!(row.kind, RowKind::Fold { .. })).unwrap().id.clone();
            chat.toggle(&fold);
        };
        let mut chat = Transcript::new("");
        chat.set_chat(Some(Vec::new()));
        chat.load(vec![item("u", 0, said("Look"))]);
        chat.set_activity(&working, false);
        assert_eq!(outline(&chat), ["time", "user"], "a turn that did nothing yet has nothing to open");

        chat.upsert(assistant("a1", 1, "Looking."), true);
        chat.upsert(read("t1", 2, ToolStatus::Succeeded), true);
        chat.upsert(run("t2", 3, ToolStatus::Running), true);
        assert_eq!(outline(&chat), ["time", "user", "Looking.", "Working · Running make"]);
        toggle_fold(&mut chat);
        let opened = ["time", "user", "Looking.", "Working open", "Read a.rs", "Running make"];
        assert_eq!(outline(&chat), opened, "what it said stays above, and each call is listed");
        let in_fold: Vec<bool> = chat.rows().iter().map(|row| row.in_fold).collect();
        assert_eq!(in_fold, [false, false, false, false, true, true]);
        let RowKind::Fold { live: Some(live), .. } = &chat.rows()[3].kind else { panic!("the turn runs") };
        assert_eq!((live.since, live.waits), (Some(5.0), false));

        chat.set_activity(&Activity { thinking: true, ..working.clone() }, false);
        assert_eq!(outline(&chat)[3], "Thinking open", "it thinks, so the call is behind it");
        let approval = serde_json::json!({"id": "p", "tool_name": "Bash", "input": "{}"});
        let approvals = vec![serde_json::from_value(approval).unwrap()];
        chat.set_activity(&Activity { approvals, ..working.clone() }, false);
        assert_eq!(outline(&chat)[3], "Waiting for your approval open");
        chat.set_activity(&working, true);
        assert_eq!(outline(&chat), ["time", "user", "Looking."], "no one knows what a server out of reach does");
        chat.set_activity(&working, false);

        chat.upsert(item("u2", 4, said("Did you hang?")), true);
        assert_eq!(
            outline(&chat),
            ["time", "user", "Looking.", "user", "Working open", "Read a.rs", "Running make"],
            "a message it takes leaves the line open, over all of the turn"
        );
        chat.upsert(run("t2", 3, ToolStatus::Succeeded), true);
        chat.upsert(read("t3", 5, ToolStatus::Running), true);
        assert_eq!(outline(&chat)[4..], ["Working open", "Read a.rs", "Ran make", "Reading a.rs"].map(String::from));

        let live = chat.rows()[4].id.clone();
        chat.upsert(read("t3", 5, ToolStatus::Succeeded), true);
        chat.upsert(assistant("a2", 6, "Done."), true);
        chat.upsert(item("e", 7, ItemKind::TurnEnd { summary: summary() }), true);
        assert_eq!(outline(&chat), ["time", "user", "fold", "user", "Done.", "fold open", "Read a.rs"]);
        assert_eq!(chat.rows()[5].id, live, "the line is the fold, still open");
    }

    #[test]
    fn a_chat_s_turn_that_fails_or_never_answers_keeps_what_it_did_in_a_fold() {
        let turn = |said_first: bool, error: bool| {
            let mut chat = Transcript::new("");
            chat.set_chat(Some(Vec::new()));
            let read = call("t", 2, "Read", serde_json::json!({"file_path": "a.rs"}), ToolStatus::Succeeded);
            let mut items = vec![item("u", 0, said("Look")), read];
            if said_first {
                items.insert(1, assistant("a", 1, "Looking."));
            }
            if error {
                items.push(item("x", 3, ItemKind::Error { message: "Overloaded".into(), sign_in: None }));
            }
            let summary = motile_protocol::wire::TurnSummary { is_error: error, stopped: !error, ..summary() };
            items.push(item("e", 4, ItemKind::TurnEnd { summary }));
            chat.load(items);
            chat
        };
        let mut failed = turn(true, true);
        assert_eq!(outline(&failed), ["time", "user", "Looking.", "fold", "other", "end folded"]);
        failed.toggle(&failed.rows()[3].id.clone());
        assert_eq!(
            outline(&failed),
            ["time", "user", "Looking.", "fold open", "Read a.rs", "other", "end folded"],
            "the error stays under the fold, and what the bot said stays a bubble"
        );
        let mut stopped = turn(false, false);
        assert_eq!(outline(&stopped), ["time", "user", "fold"]);
        stopped.toggle(&stopped.rows()[2].id.clone());
        assert_eq!(outline(&stopped), ["time", "user", "fold open", "Read a.rs"]);
    }

    #[test]
    fn a_gap_between_loaded_turns_shows_as_a_row_and_goes_once_its_turns_are_in() {
        let mut transcript = Transcript::new("/srv");
        transcript.load(vec![assistant("a", 0, "Before"), assistant("d", 5, "After")]);
        transcript.set_gaps(std::iter::once(1..5).collect());
        let shown = |transcript: &Transcript| transcript.rows().iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        let gap = transcript.rows().iter().find(|row| matches!(row.kind, RowKind::Gap)).unwrap();
        assert_eq!((gap.id.as_str(), gap.item.as_str()), ("gap/1-5", "d"));
        assert_eq!(transcript.rows().iter().position(|row| row.id == gap.id), Some(1));

        transcript.insert(vec![assistant("c", 3, "Later"), assistant("b", 1, "Sooner")]);
        transcript.set_gaps(std::iter::once(2..3).collect());
        assert_eq!(transcript.items().iter().map(|item| item.seq).collect::<Vec<_>>(), [0, 1, 3, 5]);
        assert!(shown(&transcript).contains(&"gap/2-3".to_string()));

        transcript.set_gaps(Vec::new());
        assert!(!transcript.rows().iter().any(|row| matches!(row.kind, RowKind::Gap)));
    }

    #[test]
    fn items_upserted_together_show_as_they_do_one_by_one_in_one_splice() {
        let items =
            || vec![assistant("b", 2, "Second"), assistant("a", 1, "First"), assistant("b", 2, "Second, longer")];
        let mut one_by_one = Transcript::new("/srv");
        one_by_one.load(vec![assistant("z", 0, "Before")]);
        let mut together = Transcript::new("/srv");
        together.load(vec![assistant("z", 0, "Before")]);

        for item in items() {
            one_by_one.upsert(item, false);
        }
        let splices = together.upsert_all(items(), false);

        assert_eq!(together.rows(), one_by_one.rows());
        let ids = |rows: &[Row]| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!(splices.len(), 1);
        assert_eq!((splices[0].start, splices[0].remove), (1, 0));
        assert_eq!(ids(&splices[0].rows), ids(&together.rows()[1..]));
        assert!(together.upsert_all(Vec::new(), false).is_empty());

        let mut far = Transcript::new("/srv");
        far.load((0..100).map(|seq| assistant(&format!("i{seq}"), seq, "Said")).collect());
        let splices = far.upsert_all(vec![assistant("i1", 1, "Said again"), assistant("new", 200, "New")], false);
        assert_eq!(splices.iter().map(|splice| splice.rows.len()).sum::<usize>(), 2);
    }

    #[test]
    fn a_message_s_marks_of_its_files_are_chips_that_know_their_file() {
        let skills = [SkillMention { name: "review".into(), label: "Review".into() }];
        let files = ["/up/a.png", "/up/spec.pdf", "/up/b.png"];
        let chips = message_chips("é $review [Image #2] with [File #1], not [Image #3]", &skills, &files);
        let shown: Vec<(u32, u32, &str, Option<usize>)> = chips
            .iter()
            .map(|chip| (chip.start, chip.len, chip.label.as_str(), chip.attachment.as_ref().map(|it| it.index)))
            .collect();
        assert_eq!(shown, [(2, 7, "Review", None), (10, 10, "b.png", Some(2)), (26, 9, "spec.pdf", Some(1))]);
    }

    #[test]
    fn a_message_s_thread_links_are_chips_and_so_are_the_side_chats_it_pointed_at_before() {
        let skills = [SkillMention { name: "review".into(), label: "Review".into() }];
        let text = "$review [Why $review](motile://thread/s1/t1) please";
        let chips = skill_chips(text, &skills);
        let found: Vec<(u32, u32, &str)> =
            chips.iter().map(|chip| (chip.start, chip.len, chip.label.as_str())).collect();
        assert_eq!(found, [(0, 7, "Review"), (8, 36, "Why $review")]);
        assert_eq!(chips[1].thread.as_ref().unwrap().url, "motile://thread/s1/t1");
        let side_chats = [SideChatMention { thread_id: "s2".into(), title: "Names".into() }];
        assert_eq!(with_side_chats("Go on", &side_chats), "Go on\n[Names](motile://thread/s2)");
        assert_eq!(with_side_chats("", &side_chats), "[Names](motile://thread/s2)");
    }

    #[test]
    fn a_message_s_quotes_and_answers_are_chips_whatever_their_words_hold() {
        let skills = [SkillMention { name: "review".into(), label: "Review".into() }];
        let quote =
            quotes::link(quotes::Kind::Quote, "s1", "t1", "i1", "run $review on [it](motile://thread/t9)").unwrap();
        let text = format!("Why {quote}?");
        let chips = skill_chips(&text, &skills);
        assert_eq!(chips.len(), 1);
        assert_eq!((chips[0].start, chips[0].len as usize), (4, quote.len()));
        assert_eq!(chips[0].label, "run $review on…");
        let pointed = chips[0].quote.as_ref().unwrap();
        assert_eq!(
            (pointed.kind, pointed.item_id.as_str(), pointed.written.as_str()),
            (quotes::Kind::Quote, "i1", quote.as_str())
        );
    }
}
