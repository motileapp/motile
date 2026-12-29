//! Running Claude Code, Codex, Antigravity and OpenCode: the command for a turn, the lines its
//! process is given, and the events read from its output. Each CLI prints one JSON object per line;
//! `claude.rs`, `codex.rs` and `antigravity.rs` turn those into the same `AgentEvent`s so the rest
//! of the server doesn't care which agent is running. OpenCode is a server that the threads share,
//! and `opencode/` has it look like a process of each thread's own.

pub mod antigravity;
pub mod ask;
pub mod claude;
pub mod codex;
pub mod environment;
pub mod installs;
pub mod models;
pub mod opencode;
mod prompt;
pub mod skills;
pub mod updates;

use std::collections::HashMap;

use base64::Engine;
use motile_protocol::models::{LARGE_CONTEXT, split_window};
use motile_protocol::wire::{Access, Agent, Approval, SkillMention, Subagent, Tokens, ToolCall, TurnSummary};
use serde_json::Value;

use crate::forks::ForkAt;
use crate::handoff::Handoff;
use crate::mcp::McpAccess;

pub use prompt::Prompt;

const SHOWING_MEDIA: &str = "You can show the user an image or a video by embedding it in your reply as a \
     Markdown image with the absolute path of the file, like ![what it shows](/path/to/file.png). Give a \
     video a preview image as its title, like ![what it shows](/path/to/video.mp4 \"/path/to/preview.png\"), \
     so that it shows before it plays. Send videos as H.264 MP4. Any other file embedded the same way, like \
     ![The report](/path/to/report.pdf), is sent to the user to download; send a folder as an archive. The user sees such a file as a card to \
     download, never its contents. Beyond images and videos, you can show what you made or found as a program that \
     Motile draws inside your reply (openui-lang, below): a 3D model to turn, a chart of its numbers, a map, a table, \
     a game or a small tool to try. When something is better looked at or tried than read about, pick whichever of \
     these shows it best.";

/// What differs on a Windows server.
const ON_WINDOWS: &str = " This server runs Windows. Write paths in Markdown links and images with / (C:/Users/me/a.png), \
     in <…> when they have spaces, since Markdown drops a \\ before punctuation. Scripts for routines and project setup \
     are sh, run in Git Bash. You can't elevate: a UAC prompt or an elevated window can't be seen or used from here, so \
     ask the user to do what needs an administrator.";

/// Told to an agent when it starts: where it runs, that it shows or sends what it made instead of
/// naming a file, and how it shows a program, which one with the motile MCP server reads with
/// `openui_guide`. Codex is told its model and effort last, so that the rest stays the same when a
/// thread switches models; Claude Code knows its own.
pub fn instructions(turn: &Turn) -> String {
    let harness = match turn.agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Antigravity => "Antigravity",
        Agent::OpenCode => "OpenCode",
    };
    let mut text = format!(
        "You run in Motile through the {harness} harness, on a server: one of the user's machines. The user reads this \
         thread from a Motile client on another device. No need to mention this unless asked. "
    );
    text += SHOWING_MEDIA;
    if cfg!(windows) {
        text += ON_WINDOWS;
    }
    if let Some(bot) = turn.bot {
        text += &crate::bots::instructions(bot);
    }
    match turn.mcp {
        Some(mcp) => {
            text += SENDING_MID_TURN;
            if let Some(driver) = &mcp.computer_use {
                text += &crate::computer_use::instructions(driver, turn.agent == Agent::OpenCode);
            }
            text += &starting_agents(turn.bot.is_some());
            text += "\n\n";
            text += motile_openui::motile::PREAMBLE;
            text += READING_THE_GUIDE;
        }
        None => {
            text += "\n\n";
            text += &crate::ui::PROMPT;
        }
    }
    if let Some(folder) = turn.config_folder {
        let variable = crate::agent_accounts::folder_variable(turn.agent);
        text += &format!(
            "\n\nThis account's {harness} folder is {folder} ({variable}), not the usual one: its settings, skills and \
             memory are there."
        );
    }
    if turn.agent == Agent::Codex && (turn.model.is_some() || turn.effort.is_some()) {
        text += "\n\nIn case you're asked, you run";
        if let Some(model) = turn.model {
            text += &format!(" as {model}");
        }
        if let Some(effort) = turn.effort {
            text += &format!(" with {effort} reasoning effort");
        }
        text += ".";
    }
    text
}

/// Claude Code passes on what an agent writes before a tool call only as a summary, and every
/// client folds it away once the turn ends.
const SENDING_MID_TURN: &str = " Text you write before a tool call may reach the user only as a one-line summary, \
     without its images, files or programs, and it folds away once your turn ends. When the user must see something \
     before your turn ends, such as a screenshot, a draft, or what a question you are about to ask refers to, send it \
     with the motile tool send_to_user. Put everything else in your final message. When the user asks for a \
     highlight or a note, use highlight_for_user.";

const READING_THE_GUIDE: &str = "\n\nBefore you write a program, read the motile tool openui_guide: the language, \
     Motile's components and functions, and the tools a program's Query and Mutation call. Read all of its pages, once \
     in a thread and again when they are no longer in your context. Check a program you aren't sure of with the motile \
     tool check_ui before you send it.";

/// How the agents start agents on the server's other accounts, and reach its other threads. A
/// bot's agent has no project of its own and stays on its server.
fn starting_agents(bot: bool) -> String {
    let (projects, moving) = match bot {
        true => (
            " You have no project of your own: what you start works in a fresh empty folder unless you name a \
             project with `project`, which you do only for work in its repository.",
            "",
        ),
        false => ("", ", and move_thread moves your thread to one with your work"),
    };
    format!(
        "\n\nYou can start agents on the server's other accounts, other Claude Code logins, Codex, \
         Antigravity or OpenCode, with the motile tools: list_accounts, start_agent, agent_status, message_agent, answer_agent, \
         approve_agent, stop_agent and compact_agent. Use them when the user asks for another account, agent or \
         model, or for work that goes better apart while you go on. For work your own subagents do as well, use \
         those. Each agent sees only the prompt you write. You are told when one finishes, asks something or \
         waits for a tool call to be allowed, so end your turn instead of checking on it, unless you need its \
         result to go on, which start_agent's and agent_status's wait is for. agent_status also says how full each \
         one's context is; compact_agent frees it. The same tools reach the server's other threads (approve_agent \
         only those you started and theirs), and create_thread, fork_thread, merge_back, list_threads, \
         update_thread, thread_queue, list_projects, add_project, read_pull_request, link_pull_request and git_status \
         start, list, search and change threads, projects and pull requests when the user asks. read_thread reads a \
         bot's chat by its id or name, and ask_bot asks it something when the user wants you to: you are told its \
         reply. list_highlights finds what the user and the agents highlighted, in every thread or one, and \
         highlight_for_user highlights a message of any thread.{projects} \
         Given `server`, they do it on another of the user's servers, which list_servers \
         lists{moving}. To point the user at a thread, a message or words in one, write the `link` \
         these tools give it, a Markdown link the clients show as a chip that opens it. read_thread says how to link \
         a message. A motile tool that isn't listed may load only when first used: \
         look it up with your tool search, or call it by name, before you decide it's missing."
    )
}

pub use motile_protocol::wire::PLAN_TOOL;

/// An image a tool call showed the agent: its bytes, or the file it looked at.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolImage {
    Data(Vec<u8>),
    File(String),
}

/// The images of a tool result's content blocks, Claude Code's (`source`) and MCP's (`data`).
pub fn content_images(content: &Value) -> Vec<ToolImage> {
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    blocks
        .iter()
        .filter(|block| block["type"] == "image")
        .filter_map(|block| {
            let data = block["source"]["data"].as_str().or_else(|| block["data"].as_str())?;
            base64::engine::general_purpose::STANDARD.decode(data).ok().map(ToolImage::Data)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// The agent's own session, and the model it runs.
    Session {
        id: String,
        model: Option<String>,
    },
    /// How far its session has come, by the agent's own name for the message or the turn, which a fork
    /// can end with.
    Mark {
        id: String,
    },
    /// What comes after the turn that ended last starts with this message, by the agent's own name for
    /// it, or with nothing that has one, which leaves it empty.
    Began {
        id: String,
    },
    /// The agent has taken the turn it was started for, with what it was told of the thread.
    Accepted,
    /// Whether the turn ran in fast mode, as Claude Code says when it ends.
    Fast(bool),
    /// Output tokens that went into reasoning since it last said, as Codex counts them.
    Reasoning(u64),
    /// The session the agent was told to resume isn't there; nothing of the turn was done.
    SessionMissing,
    TextStarted {
        id: String,
    },
    TextDelta {
        id: String,
        text: String,
    },
    /// The final text of a block; sent even when nothing streamed.
    Text {
        id: String,
        text: String,
    },
    Thinking {
        active: bool,
    },
    ThinkingText {
        id: String,
        text: String,
    },
    ToolStarted {
        id: String,
        name: String,
    },
    ToolInput {
        id: String,
        name: String,
        input: String,
    },
    ToolResult {
        id: String,
        output: String,
        is_error: bool,
    },
    /// What a command ended with, said before its result.
    ToolExit {
        id: String,
        code: i32,
    },
    /// More of what a tool call that still runs printed.
    ToolOutput {
        id: String,
        text: String,
    },
    /// A tool call reported whole, as Codex does.
    Tool {
        call: Box<ToolCall>,
    },
    /// The images a tool call's result showed the agent, after the result.
    ToolImages {
        id: String,
        images: Vec<ToolImage>,
    },
    Completed {
        summary: TurnSummary,
        result_text: Option<String>,
        /// The turn goes on with a message the agent was given, if there is one.
        preempted: bool,
    },
    /// What the agent spent, by model, since it last said.
    Usage {
        spent: Vec<ModelUsage>,
        /// How large the model's context is, and how much of it the session's last request took.
        context_window: Option<u64>,
        context_used: Option<u64>,
    },
    /// A tool call the turn waits with until the user has allowed or refused it.
    Approval(Approval),
    /// The agent no longer waits for that answer.
    ApprovalWithdrawn {
        id: String,
    },
    /// Something an agent did that the thread's agent started with the tool call `parent`.
    Sub {
        parent: String,
        event: Box<AgentEvent>,
    },
    /// How far the agent is that the tool call `tool_id` started. What is `None` is as it was.
    Task {
        tool_id: String,
        agent: Subagent,
    },
    Compacting {
        active: bool,
    },
    /// It summarized its conversation so far: from `before` tokens of context to `after`.
    Compacted {
        before: Option<u64>,
        after: Option<u64>,
    },
    Goal(GoalChange),
    /// What the agent has running in the background, whenever that changes.
    Background(Background),
    /// Another turn started in the same process: for a prompt it was given, or by itself for
    /// something it monitors.
    Woke,
    /// The agent has read the message with this id, which it was given while it worked.
    Taken {
        id: String,
    },
    /// The turn that runs takes messages from now on, as Antigravity's does once it works on its prompt.
    Steerable,
    /// The message with this id came for a turn that had ended. It starts the next one.
    TooLate {
        id: String,
    },
    /// The agent's own name for the turn that has started, which stopping it takes.
    Turn {
        id: String,
    },
    /// The agent's usage limit ended the turn. `resets_at` is when it resets, when that is known.
    Limited {
        resets_at: Option<f64>,
    },
    /// The agent's session takes no more turns, though a new one would.
    SessionBlocked,
    /// The turn failed because the agent's account is no longer signed in.
    SignedOut,
    /// Lines the agent's process has to be given now.
    Write(String),
    /// Claude Code refused the MCP servers it was given while it ran, so it keeps what it had.
    McpRefused,
    /// Something went wrong that doesn't end the turn, or came after it.
    Trouble {
        message: String,
    },
    Failed {
        message: String,
    },
}

/// What became of the goal Claude Code works towards. It doesn't say that one ended, which is read from
/// its session.
#[derive(Debug, Clone, PartialEq)]
pub enum GoalChange {
    Set {
        text: String,
    },
    /// A check found that it isn't met yet, so the agent goes on.
    Unmet {
        reason: String,
    },
    Cleared,
}

/// When the agent may work again: once the last of the limits that stopped it resets. `None`
/// when no limit said when it resets.
fn latest_reset(resets: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    let resets: Option<Vec<f64>> = resets.into_iter().collect();
    resets?.into_iter().reduce(f64::max)
}

/// When the limit that ran out resets, of an account's windows as `(percent used, reset)`: the
/// fullest one's, or the last to reset of those as full, as a limit refuses before it says 100%.
pub fn fullest_reset(windows: &[(f64, Option<f64>)]) -> Option<f64> {
    let fullest = windows.iter().map(|(used, _)| *used).reduce(f64::max)?;
    let full = windows.iter().filter(|(used, _)| *used >= fullest.min(100.0));
    latest_reset(full.map(|(_, reset)| *reset))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelUsage {
    pub model: String,
    pub tokens: Tokens,
    /// What the agent says it cost at the API's prices.
    pub cost_usd: Option<f64>,
}

/// The work that outlives a turn. Claude Code's process stays until all of it has ended.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Background {
    /// Commands it watches: monitors and shells left running.
    pub watches: usize,
    pub agents: usize,
}

impl Background {
    pub fn is_empty(&self) -> bool {
        self.watches == 0 && self.agents == 0
    }
}

pub struct Turn<'a> {
    pub agent: Agent,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub access: Access,
    pub session_id: Option<&'a str>,
    /// The session is another thread's, which the turn goes on from in a session of its own, up to here.
    pub fork: Option<&'a ForkAt>,
    /// What the agent is told of the thread before the prompt, which Codex is given as messages.
    pub handoff: Option<&'a Handoff>,
    /// Where the agent reads the thread from.
    pub mcp: Option<&'a McpAccess>,
    /// The bot whose chat this is.
    pub bot: Option<&'a crate::bots::BotBrief>,
    /// Delegates this thread's OpenAI requests to the account's gateway.
    pub gateway_token: Option<&'a str>,
    /// The agent's folder, when the account keeps it somewhere other than the usual one.
    pub config_folder: Option<&'a str>,
    /// The skills the thread's messages started.
    pub skills: &'a [SkillMention],
    pub thread_id: &'a str,
    /// Where the files are that the user attaches.
    pub attachments_folder: &'a str,
    /// The ids of the messages the prompt repeats, as the agent ended before it read them.
    pub repeated: &'a [String],
    /// The session has asked for the computer use driver's tools, so it has them from the start.
    pub uses_screen: bool,
}

/// What the agent calls the model that `id` names, and the context window that its process has to be
/// started with for it, as neither Claude Code nor Codex changes it while it runs.
pub fn model_and_window(agent: Agent, id: &str) -> (&str, Option<u64>) {
    match agent {
        Agent::Claude if id.ends_with(LARGE_CONTEXT) => (id, None),
        Agent::Claude | Agent::Codex => split_window(id),
        Agent::Antigravity | Agent::OpenCode => (id, None),
    }
}

/// The context window a process that runs the model is started with, when it isn't the model's own.
pub fn window_of(agent: Agent, model: Option<&str>) -> Option<u64> {
    model.and_then(|id| model_and_window(agent, id).1)
}

/// What a turn of a process that runs already is started with.
#[derive(Clone, Copy, Default)]
pub struct Settings<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub access: Access,
}

impl Turn<'_> {
    /// Arguments for the process of a turn. The prompt goes over stdin. OpenCode has none of its own.
    pub fn arguments(&self) -> Vec<String> {
        match self.agent {
            Agent::Claude => claude::arguments(self),
            Agent::Codex => codex::arguments(),
            Agent::Antigravity => antigravity::arguments(self.access),
            Agent::OpenCode => vec![],
        }
    }
}

/// What the agents are given to summarize their conversation so far, which frees their context.
pub const COMPACT: &str = "/compact";

/// Whether a message is the command that compacts the context, as typed or picked from the menu.
pub fn compacts(text: &str, attachments: &[String]) -> bool {
    attachments.is_empty() && matches!(text.trim(), "/compact" | "$compact")
}

/// The first line a new process is given. Claude Code takes the prompt at once; the others are
/// given it by their parsers, once the session is there.
pub fn opening(agent: Agent, prompt: &Prompt, skills: &[SkillMention], id: &str) -> String {
    match agent {
        Agent::Claude => claude::input(prompt, skills, id),
        Agent::Codex => codex::opening(),
        Agent::Antigravity => antigravity::opening(),
        Agent::OpenCode => opencode::opening(),
    }
}

/// A prompt for a process whose turn has ended; it starts the next one with `settings`, which
/// Claude Code is told apart. `id` comes back in `Taken`. `None` while the agent's own session
/// isn't known yet. `skills` are those the thread's messages started.
pub fn input(
    agent: Agent,
    session_id: Option<&str>,
    prompt: &Prompt,
    skills: &[SkillMention],
    id: &str,
    settings: Settings,
) -> Option<String> {
    match agent {
        Agent::Claude => Some(claude::input(prompt, skills, id)),
        Agent::Codex => Some(codex::input(session_id?, &prompt.whole(), id, settings)),
        Agent::Antigravity => Some(antigravity::input(session_id?, &prompt.whole(), id, settings)),
        Agent::OpenCode => Some(opencode::input(&prompt.whole(), skills, id, settings)),
    }
}

/// A prompt for a process whose turn runs, to take at once. `None` while the turn it is for
/// isn't known yet.
pub fn steer(
    agent: Agent,
    session_id: Option<&str>,
    turn_id: Option<&str>,
    prompt: &Prompt,
    skills: &[SkillMention],
    id: &str,
) -> Option<String> {
    match agent {
        Agent::Claude => Some(claude::steer(prompt, skills, id)),
        Agent::Codex => Some(codex::steer(session_id?, turn_id?, &prompt.whole(), id)),
        Agent::Antigravity => Some(antigravity::steer(session_id?, &prompt.whole(), id)),
        Agent::OpenCode => session_id.map(|_| opencode::steer(&prompt.whole(), skills, id)),
    }
}

/// The line that allows or refuses what the process asked about. `answers` is what the user chose
/// when it asked them questions, and `access` what an approved plan is carried out with. `None`
/// when the process needs no answer.
pub fn answer(
    agent: Agent,
    approval: &Approval,
    allow: bool,
    answers: &HashMap<String, String>,
    access: Access,
) -> Option<String> {
    match agent {
        Agent::Claude => Some(claude::answer(approval, allow, answers, access)),
        Agent::Codex => codex::answer(approval, allow, answers),
        Agent::Antigravity => antigravity::answer(approval, allow, answers),
        Agent::OpenCode => opencode::answer(approval, allow, answers),
    }
}

/// The line that asks the process to stop its turn.
pub fn stop(agent: Agent, session_id: Option<&str>, turn_id: Option<&str>) -> Option<String> {
    match agent {
        Agent::Claude => Some(claude::interrupt()),
        Agent::Codex => Some(codex::stop(session_id?, turn_id?)),
        Agent::Antigravity => Some(antigravity::stop(session_id?)),
        Agent::OpenCode => Some(opencode::stop()),
    }
}

pub enum Parser {
    Claude(Box<claude::Parser>),
    Codex(Box<codex::Parser>),
    Antigravity(Box<antigravity::Parser>),
    OpenCode(Box<opencode::parser::Parser>),
}

impl Parser {
    /// Reads the output of the process started for `turn` with this prompt. Claude Code counts what
    /// it spends on from `spent_before`, what the session it resumes had spent, and brings the
    /// agents it had `started` back on their calls.
    pub fn new(
        turn: &Turn,
        cwd: &str,
        prompt: &str,
        prompt_id: &str,
        spent_before: Vec<ModelUsage>,
        started: Vec<claude::StartedAgent>,
    ) -> Self {
        match turn.agent {
            Agent::Claude => Self::Claude(Box::new(claude::Parser::resuming(spent_before, started))),
            Agent::Codex => Self::Codex(Box::new(codex::Parser::new(turn, cwd, prompt, prompt_id))),
            Agent::Antigravity => Self::Antigravity(Box::new(antigravity::Parser::new(turn, cwd, prompt))),
            Agent::OpenCode => Self::OpenCode(Box::new(opencode::parser::Parser::new(turn, cwd, prompt, prompt_id))),
        }
    }

    pub fn parse(&mut self, line: &str) -> Vec<AgentEvent> {
        match self {
            Self::Claude(parser) => parser.parse(line),
            Self::Codex(parser) => parser.parse(line),
            Self::Antigravity(parser) => parser.parse(line),
            Self::OpenCode(parser) => parser.parse(line),
        }
    }

    /// The agent hasn't said yet whether it is signed in.
    pub fn is_signing_in(&self) -> bool {
        matches!(self, Self::Antigravity(parser) if parser.is_signing_in())
    }

    /// Antigravity's own, for what only it does.
    pub fn antigravity(&mut self) -> Option<&mut antigravity::Parser> {
        match self {
            Self::Antigravity(parser) => Some(parser),
            Self::Claude(_) | Self::Codex(_) | Self::OpenCode(_) => None,
        }
    }

    /// The agent waited for a sign-in that doesn't come.
    pub fn never_signed_in(&mut self) -> Vec<AgentEvent> {
        match self {
            Self::Antigravity(parser) => parser.signed_out(),
            Self::Claude(_) | Self::Codex(_) | Self::OpenCode(_) => vec![],
        }
    }
}

pub fn executable_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "agy",
        Agent::OpenCode => "opencode",
    }
}
