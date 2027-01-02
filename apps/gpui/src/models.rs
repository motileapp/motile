//! What the app keeps of what the core sends: its views of servers, projects and threads, with
//! the lookups the screens need, and what is read out of the answers to commands.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use motile_core::api::{
    Children, CopiedBotView, Moved, MovingTo, Pick, ProjectView, Section, ServerAccess, ServerView, SyncState,
    SyncView, ThreadView,
};
use motile_core::computer_use::{ComputerUseView, FullDiskAccessView, ScreenSetupView};
use motile_core::connection::PathKind;
use motile_core::git::Control;
use motile_core::goals::GoalView;
use motile_core::link::State;
use motile_core::media_list::Listed;
use motile_core::render::agents::AgentView;
use motile_core::render::rows::{HandoffLabel, Waiting};
use motile_core::server_stats::MachineView;
use motile_core::sign_ins::{SignIn, SignInPage};
use motile_protocol::auth_api::{DEFAULT_SERVER_ICON, server_icon};
use motile_protocol::screen::ScreenState;
use motile_protocol::server_groups::GROUP_ICON;
use motile_protocol::wire::{
    Access, AccountSwitching, Agent, AgentAccount, AgentUpdate, Ask, ContinueSettings, GitStatus, GoalState,
    Interruption, ModelContext, ModelInfo, PullRequest, PullRequestSettings, Queued, RunSettings, Thread,
    WorktreeCleanup, WriterPick, WriterPurpose,
};
use serde::{Deserialize, Serialize};

use crate::store::settings::SettingsSection;

/// How an agent's CLI stands on a server: its version (none when it isn't installed), its newest
/// release, what updates or installs it, and the update the server runs or the last that failed.
pub use motile_protocol::wire::AgentInfo as AgentRelease;

/// What a writer can run a model at: its efforts but ultracode, which plans with agents.
pub fn writer_efforts(model: &ModelInfo) -> Vec<String> {
    model.efforts.iter().filter(|effort| *effort != "ultracode").cloned().collect()
}

pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Antigravity => "Antigravity",
        Agent::OpenCode => "OpenCode",
    }
}

/// The server icon of that name, or the default one.
pub fn server_icon_named(name: &str) -> &'static str {
    server_icon(name).unwrap_or(DEFAULT_SERVER_ICON)
}

/// The icon a server's or a group's mention shows: the server icon of that name, else the default
/// one of a server or the group symbol.
pub fn mention_icon(name: &str, group: bool) -> &'static str {
    server_icon(name).unwrap_or(if group { GROUP_ICON } else { DEFAULT_SERVER_ICON })
}

#[derive(Clone, PartialEq, Debug)]
pub struct Server {
    pub id: String,
    pub name: String,
    /// The name cut short, for the places a long name crowds.
    pub short_name: String,
    pub platform: String,
    /// The server was removed from the account: its threads are copies, read from the other
    /// servers, which go on only on another server.
    pub removed: bool,
    /// It is being deleted completely.
    pub deleting: bool,
    /// It is off some of the time, as a machine that sleeps.
    pub sometimes_off: bool,
    /// The icon it is shown with, Lucide's name or a Mac's: the one chosen for it, else
    /// `detected_icon`.
    pub icon: &'static str,
    /// The icon its machine says it is.
    pub detected_icon: &'static str,
    /// What its machine has, once it has said.
    pub machine: Option<MachineView>,
    /// The version the other servers keep an update to for it, until it is back.
    pub queued_update: Option<String>,
    pub state: State,
    pub error: Option<String>,
    /// "relay" or "direct".
    pub path: Option<String>,
    pub rtt_ms: Option<u64>,
    /// Since when this client has lost its connection to it, in seconds since 1970.
    pub offline_since: Option<f64>,
    pub home: String,
    /// Where it makes new projects and clones; None from a server that makes them in `~/projects`.
    pub projects_folder: Option<String>,
    /// The version of the server's program.
    pub version: String,
    pub protocol_version: u32,
    pub models: Vec<ModelInfo>,
    /// The shorter names of its models, and those of the models its threads and bots run that it
    /// doesn't list, by model id.
    pub short_model_names: HashMap<String, String>,
    /// What its writers run: titles, commit messages and pull requests, and dictations' cleanup.
    pub text_writer: WriterPick,
    pub dictation_writer: WriterPick,
    pub ask_writer: WriterPick,
    /// It takes an effort for its writers and a writer for dictations.
    pub picks_writers: bool,
    /// How the writer there is told to name branches, and what that is until it is changed.
    pub branch_instructions: String,
    pub default_branch_instructions: String,
    /// It ends the names of the branches it makes with random characters; None from a server too old to.
    pub random_branch_suffix: Option<bool>,
    /// What the server does with pull requests by itself.
    pub pull_request_settings: PullRequestSettings,
    /// What the server goes on with by itself: threads whose usage limit reset, and threads whose
    /// agents worked when it restarted.
    pub continue_settings: ContinueSettings,
    /// Which account of its agent its threads take by themselves.
    pub account_switching: AccountSwitching,
    /// It installs each new release by itself; None for a server too old to.
    pub auto_update: Option<bool>,
    /// Its agents answer the system's dialogs themselves; None for a server too old to.
    pub answer_dialogs: Option<bool>,
    /// It allows what agents with full access still ask for; None for a server too old to.
    pub auto_approve: Option<bool>,
    /// The agents installed on the server, with their versions.
    pub agents: HashMap<Agent, String>,
    /// Every agent the server knows, installed or not, with its newest release and its update.
    pub agent_releases: Vec<AgentRelease>,
    /// The agents' accounts, the default ones first.
    pub agent_accounts: Vec<AgentAccount>,
    /// The account a new thread is better off starting on, by account id and model id.
    pub roomier_accounts: HashMap<String, HashMap<String, String>>,
    /// What each agent account has used of its limits, by account id.
    pub account_limits: HashMap<String, Vec<motile_core::limits::Row>>,
    /// The limit resets of each agent account that holds some, by account id.
    pub account_resets: HashMap<String, motile_core::limits::Resets>,
    /// The name of the gateway's account whose limits a Gateway account's are, by account id.
    pub next_accounts: HashMap<String, String>,
    /// Its agents' accounts' ids, the one a new thread would start on first.
    pub accounts_by_room: Vec<String>,
    /// Whether the server has ever told us about itself.
    pub known: bool,
    /// The update the server is putting in place, as it last said.
    pub update: Option<ServerUpdate>,
    /// How its copies of the account's other servers' threads stand.
    pub sync: Option<SyncView>,
    /// None for a server that can't give its agents its screen.
    pub computer_use: Option<ComputerUseView>,
    /// None for a server that can't show its screen.
    pub screen: Option<ScreenState>,
    /// What its Screen tab shows in place of the picture: what its screen still needs.
    pub screen_setup: Option<ScreenSetupView>,
    /// None unless it is a Mac whose program lacks Full Disk Access.
    pub full_disk_access: Option<FullDiskAccessView>,
    /// It keeps terminals for its threads.
    pub terminals: bool,
    /// The servers it controls, itself first, and those that control it.
    pub access: ServerAccess,
    /// A removed server's bots that another server can take over.
    pub copied_bots: Vec<CopiedBotView>,
    /// The connected servers that can take them over, by id.
    pub bot_takers: Vec<String>,
}

fn path_name(path: PathKind) -> String {
    match path {
        PathKind::Relay => "relay".to_string(),
        PathKind::Direct => "direct".to_string(),
    }
}

impl Server {
    pub fn reached_over(&mut self, path: Option<PathKind>, rtt_ms: Option<u64>) {
        self.path = path.map(path_name);
        self.rtt_ms = rtt_ms;
    }
}

impl From<ServerView> for Server {
    fn from(view: ServerView) -> Self {
        let info = view.info;
        let version = info.as_ref().map(|info| info.version.clone()).unwrap_or_default();
        let accounts = info.as_ref().map(|info| info.agent_accounts.clone()).unwrap_or_default();
        let agent_releases = info.as_ref().map(|info| info.agents.clone()).unwrap_or_default();
        Self {
            id: view.id,
            name: view.name,
            short_name: view.short_name,
            platform: view.platform,
            removed: view.removed,
            deleting: view.deleting,
            sometimes_off: view.sometimes_off,
            icon: server_icon_named(&view.icon),
            detected_icon: server_icon_named(&view.detected_icon),
            machine: view.machine,
            queued_update: view.queued_update,
            state: view.state,
            error: view.error,
            path: view.path.map(path_name),
            rtt_ms: view.rtt_ms,
            offline_since: view.offline_since,
            known: info.is_some(),
            home: info.as_ref().map(|info| info.home.clone()).unwrap_or_default(),
            projects_folder: info.as_ref().and_then(|info| info.projects_folder.clone()),
            update: info.as_ref().and_then(|info| info.update).map(|update| ServerUpdate::reported(update, &version)),
            version,
            protocol_version: info.as_ref().map_or(0, |info| info.protocol),
            models: info.as_ref().map(|info| info.models.clone()).unwrap_or_default(),
            short_model_names: view.short_model_names,
            roomier_accounts: view.roomier_accounts,
            account_limits: view.account_limits,
            account_resets: view.account_resets,
            next_accounts: view.next_accounts,
            accounts_by_room: view.accounts_by_room,
            sync: view.sync,
            computer_use: view.computer_use,
            screen_setup: view.screen_setup,
            full_disk_access: view.full_disk_access,
            access: view.access,
            copied_bots: view.copied_bots,
            bot_takers: view.bot_takers,
            screen: info.as_ref().and_then(|info| info.screen.as_ref()).map(|screen| screen.state.clone()),
            terminals: info.as_ref().is_some_and(|info| info.terminals),
            picks_writers: info.as_ref().is_some_and(|info| info.writers.is_some()),
            text_writer: info
                .as_ref()
                .map(|info| match &info.writers {
                    Some(writers) => writers.text.clone(),
                    None => WriterPick { model: info.text_model.clone(), effort: None },
                })
                .unwrap_or_default(),
            ask_writer: info
                .as_ref()
                .and_then(|info| info.writers.as_ref())
                .map(|writers| writers.ask.clone())
                .unwrap_or_default(),
            dictation_writer: info
                .as_ref()
                .and_then(|info| info.writers.as_ref())
                .map(|writers| writers.dictation.clone())
                .unwrap_or_default(),
            branch_instructions: info.as_ref().map(|info| info.branch_instructions.text.clone()).unwrap_or_default(),
            default_branch_instructions: info
                .as_ref()
                .map(|info| info.branch_instructions.default.clone())
                .unwrap_or_default(),
            random_branch_suffix: info.as_ref().and_then(|info| info.branch_instructions.random_suffix),
            pull_request_settings: info.as_ref().map(|info| info.pull_request_settings).unwrap_or_default(),
            continue_settings: info.as_ref().map(|info| info.continue_settings).unwrap_or_default(),
            account_switching: info.as_ref().map(|info| info.account_switching).unwrap_or_default(),
            auto_update: info.as_ref().and_then(|info| info.auto_update),
            answer_dialogs: info.as_ref().and_then(|info| info.answer_dialogs),
            auto_approve: info.as_ref().and_then(|info| info.auto_approve),
            agents: agent_releases
                .iter()
                .filter_map(|release| Some((release.agent, release.version.clone()?)))
                .collect(),
            agent_releases,
            agent_accounts: if accounts.is_empty() {
                [Agent::Claude, Agent::Codex].into_iter().map(default_account).collect()
            } else {
                accounts
            },
        }
    }
}

/// The part of the composer its picker opened from, whose column the arrow keys start in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComposerPickerPart {
    Model,
    Effort,
    Access,
}

/// Every agent, in the order they are offered.
pub const AGENTS: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Antigravity, Agent::OpenCode];

/// The account a server from before accounts has for each agent.
fn default_account(agent: Agent) -> AgentAccount {
    AgentAccount {
        id: agent_id(agent).into(),
        agent,
        name: "Default".into(),
        folder: String::new(),
        shares_sessions: false,
        variables: Vec::new(),
        email: None,
        plan: None,
        gateway: false,
        pin: None,
        sign_in_again: false,
    }
}

/// The agent as its CLI is named, and as a server from before accounts names its account.
fn agent_id(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    }
}

/// A new account of `agent`, until the server keeps it.
pub fn new_account(agent: Agent) -> AgentAccount {
    AgentAccount {
        id: String::new(),
        agent,
        name: String::new(),
        folder: String::new(),
        shares_sessions: false,
        variables: Vec::new(),
        email: None,
        plan: None,
        gateway: false,
        pin: None,
        sign_in_again: false,
    }
}

/// What the app asks of an agent's account.
pub trait AgentAccountExt {
    /// Who is signed in, or how it signs in, and its folder: what the settings say of it.
    /// None when there is nothing to say, as a chip says it isn't signed in.
    fn settings_description(&self) -> Option<String>;
    /// What its chip says beside its name while nothing works until it is signed in.
    fn sign_in_warning(&self) -> Option<&'static str>;
    /// Nothing works until it is signed in: its sign-in stopped working, or it has none and no
    /// variables. OpenCode's free models work without one.
    fn needs_sign_in(&self) -> bool;
    /// "loop@gmail.com · Max", or the providers OpenCode is signed in to.
    fn signed_in_as(&self) -> Option<String>;
    /// What signing it in is called, or none for the gateway's, which signs in on the gateway.
    fn sign_in_label(&self) -> Option<&'static str>;
    /// The variable the account's folder is given to its agent as.
    fn folder_variable(&self) -> &'static str;
    /// The folder the agent's CLI keeps its sign-in in when the account has none.
    fn usual_folder(&self) -> &'static str;
    /// The folder the name suggests, as `~/.claude-personal`, with a number when another account
    /// keeps that one.
    fn suggested_folder(&self, besides: &[AgentAccount]) -> String;
    /// What signs the account in, run on its server.
    fn sign_in_command(&self) -> String;
}

/// What the app asks of a sign-in that stopped working.
pub trait SignInExt {
    /// The settings' page that signs it in.
    fn section(&self) -> SettingsSection;
}

impl SignInExt for SignIn {
    fn section(&self) -> SettingsSection {
        match self.page {
            SignInPage::Providers => SettingsSection::Accounts,
            SignInPage::AgentGateway => SettingsSection::AgentGateway,
            SignInPage::McpGateway => SettingsSection::McpGateway,
        }
    }
}

/// "1 sign-in stopped working".
pub fn sign_ins_summary(sign_ins: &[SignIn]) -> String {
    match sign_ins.len() {
        1 => "1 sign-in stopped working".to_string(),
        count => format!("{count} sign-ins stopped working"),
    }
}

/// Who is signed in, with the plan where it has one.
pub fn signed_in_as(email: Option<&str>, plan: Option<&str>) -> Option<String> {
    let email = email.filter(|email| !email.is_empty())?;
    Some(match plan.filter(|plan| !plan.is_empty()) {
        Some(plan) => format!("{email} · {plan}"),
        None => email.to_string(),
    })
}

impl AgentAccountExt for AgentAccount {
    fn needs_sign_in(&self) -> bool {
        let signed_out =
            !self.gateway && self.email.is_none() && self.variables.is_empty() && self.agent != Agent::OpenCode;
        self.sign_in_again || signed_out
    }

    fn signed_in_as(&self) -> Option<String> {
        signed_in_as(self.email.as_deref(), self.plan.as_deref())
    }

    fn sign_in_label(&self) -> Option<&'static str> {
        if self.gateway {
            return None;
        }
        if self.agent == Agent::OpenCode {
            return Some("Add a Provider");
        }
        let never_signed_in = self.email.is_none() && !self.sign_in_again;
        Some(if never_signed_in { "Sign In" } else { "Sign In Again" })
    }

    fn settings_description(&self) -> Option<String> {
        let who = match self.signed_in_as() {
            _ if self.gateway => Some("Your gateway's accounts".to_string()),
            None if !self.variables.is_empty() => Some("Signs in with its variables".to_string()),
            who => who,
        };
        let folder = (!self.gateway && !self.folder.is_empty()).then(|| self.folder.clone());
        let parts: Vec<String> = [who, folder].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn sign_in_warning(&self) -> Option<&'static str> {
        if self.sign_in_again {
            return Some("Sign in again");
        }
        self.needs_sign_in().then_some("Not signed in")
    }

    fn folder_variable(&self) -> &'static str {
        match self.agent {
            Agent::Claude => "CLAUDE_CONFIG_DIR",
            Agent::Codex => "CODEX_HOME",
            Agent::Antigravity => "GEMINI_HOME",
            Agent::OpenCode => "XDG_DATA_HOME",
        }
    }

    fn usual_folder(&self) -> &'static str {
        usual_folder(self.agent)
    }

    fn suggested_folder(&self, besides: &[AgentAccount]) -> String {
        if self.name.trim().is_empty() {
            return String::new();
        }
        let name = self.name.to_lowercase();
        let words: Vec<&str> =
            name.split(|character: char| !character.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
        let agent = match self.agent {
            Agent::Antigravity => "gemini",
            agent => agent_id(agent),
        };
        let base = format!("~/.{agent}-{}", if words.is_empty() { "account".into() } else { words.join("-") });
        (1..)
            .map(|number| if number == 1 { base.clone() } else { format!("{base}-{number}") })
            .find(|folder| besides.iter().all(|account| &account.folder != folder))
            .unwrap_or(base)
    }

    fn sign_in_command(&self) -> String {
        if self.agent == Agent::Antigravity && !self.folder.is_empty() {
            return format!("agy acp --login --gemini-dir {}", self.folder);
        }
        let folder =
            if self.folder.is_empty() { String::new() } else { format!("{}={} ", self.folder_variable(), self.folder) };
        let login = match self.agent {
            Agent::Claude => "claude auth login",
            Agent::Codex => "codex login",
            Agent::Antigravity => "agy acp --login",
            Agent::OpenCode => "opencode auth login",
        };
        format!("{folder}{login}")
    }
}

/// The folder the agent's CLI keeps its sign-in in when the account has none.
pub fn usual_folder(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "~/.claude",
        Agent::Codex => "~/.codex",
        Agent::Antigravity => "~/.gemini",
        Agent::OpenCode => "~/.local/share",
    }
}

/// What the app asks of an agent's release on a server, and what the Providers settings say of it.
pub trait AgentReleaseExt {
    /// Whether a newer release is out than the one installed.
    fn behind(&self) -> bool;
    fn updating(&self) -> bool;
    fn failure(&self) -> Option<&str>;
    /// What its row says under the agent's name: "v0.176.0 · v0.177.3 is available", "Updating to
    /// v0.177.3", "Not installed".
    fn settings_description(&self) -> String;
    /// What its button is called, or none when it is up to date or the server can't update it.
    fn action_title(&self) -> Option<&'static str>;
    fn pending_title(&self) -> &'static str;
    /// What its button's tooltip says it runs.
    fn action_help(&self) -> Option<String>;
    /// The chip beside its name after an update that failed.
    fn failure_warning(&self) -> Option<&'static str>;
}

impl AgentReleaseExt for AgentRelease {
    fn behind(&self) -> bool {
        self.version.as_deref().is_some_and(|version| is_older(version, self.latest.as_deref()))
    }

    fn updating(&self) -> bool {
        self.update == Some(AgentUpdate::Running)
    }

    fn failure(&self) -> Option<&str> {
        match &self.update {
            Some(AgentUpdate::Failed { message }) => Some(message),
            _ => None,
        }
    }

    fn settings_description(&self) -> String {
        let latest = self.latest.as_ref().map(|latest| format!("v{latest}"));
        let Some(version) = &self.version else {
            return if self.updating() { "Installing" } else { "Not installed" }.into();
        };
        if self.updating() {
            return latest.map_or("Updating".into(), |latest| format!("Updating to {latest}"));
        }
        let Some(latest) = latest else { return format!("v{version}") };
        if !self.behind() {
            return format!("v{version} · Up to date");
        }
        if self.update_command.is_none() {
            return format!("v{version} · {latest} is available. Update it the way you installed it.");
        }
        format!("v{version} · {latest} is available")
    }

    fn action_title(&self) -> Option<&'static str> {
        self.update_command.as_ref()?;
        if self.failure().is_some() {
            return Some("Try Again");
        }
        if self.version.is_none() {
            return Some("Install");
        }
        (self.behind() || self.updating()).then_some("Update")
    }

    fn pending_title(&self) -> &'static str {
        if self.version.is_none() { "Installing" } else { "Updating" }
    }

    fn action_help(&self) -> Option<String> {
        self.update_command.as_ref().map(|command| format!("Runs {command}"))
    }

    fn failure_warning(&self) -> Option<&'static str> {
        self.failure()?;
        Some(if self.version.is_none() { "Install failed" } else { "Update failed" })
    }
}

/// What the app asks of a model.
pub trait ModelInfoExt {
    /// Whether the account's agent lists it. A model of a server that lists models for an agent
    /// as a whole runs under each of its accounts.
    fn runs_under(&self, account: &AgentAccount) -> bool;
    /// What the effort menu offers: the efforts, with the agent's own default as "" ahead of them
    /// only when the server couldn't say which one that is.
    fn effort_choices(&self) -> Vec<String>;
    /// Whether `id` names it, under its own id or one of its context windows'.
    fn named(&self, id: Option<&str>) -> bool;
    /// The context window `id` asks for, or the one it runs with by default.
    fn context(&self, id: Option<&str>) -> Option<&ModelContext>;
    /// The name with its provider's, for a list of models without a section for each. Antigravity
    /// runs Claude's models too.
    fn name_with_provider(&self) -> String;
}

impl ModelInfoExt for ModelInfo {
    fn runs_under(&self, account: &AgentAccount) -> bool {
        self.agent == account.agent && (self.account.is_empty() || self.account == account.id)
    }

    fn effort_choices(&self) -> Vec<String> {
        if self.efforts.is_empty() || self.default_effort.is_some() {
            return self.efforts.clone();
        }
        std::iter::once(String::new()).chain(self.efforts.iter().cloned()).collect()
    }

    fn named(&self, id: Option<&str>) -> bool {
        Some(self.id.as_str()) == id || self.contexts.iter().any(|context| Some(context.model.as_str()) == id)
    }

    fn context(&self, id: Option<&str>) -> Option<&ModelContext> {
        let asked = self.contexts.iter().find(|context| Some(context.model.as_str()) == id);
        asked.or_else(|| self.contexts.iter().find(|context| context.default))
    }

    fn name_with_provider(&self) -> String {
        let antigravity = (self.agent == Agent::Antigravity).then(|| agent_name(self.agent));
        match self.provider.as_deref().or(antigravity) {
            Some(provider) => format!("{} · {provider}", self.name),
            None => self.name.clone(),
        }
    }
}

impl Server {
    /// The first protocol whose servers keep updates for the servers that are off.
    pub const QUEUED_UPDATES_PROTOCOL: u32 = 50;

    pub const AVAILABILITY_CAPTION: &str = "A server that is always on never goes to sleep by itself. One that is sometimes on may while no agent works there, and shows as off while it can't be reached, with its threads as they last were.";

    pub fn connected(&self) -> bool {
        self.state == State::Connected
    }

    /// Where it makes new projects and clones, with its home as `~`.
    pub fn projects_folder_label(&self) -> String {
        let Some(folder) = &self.projects_folder else { return "~/projects".into() };
        shortened(folder, &self.home)
    }

    /// It and this client can't read each other until one of them is updated.
    pub fn is_incompatible(&self) -> bool {
        self.state.is_outdated()
    }

    /// The colour of the server's state while it isn't connected.
    pub fn state_tint(&self, c: &crate::theme::Colors) -> Option<gpui_kit::Hsla> {
        match self.state {
            State::Connected => None,
            State::Connecting => Some(c.pending),
            State::Disconnected | State::Refused => Some(c.destructive),
            State::ClientOutdated | State::ServerOutdated => Some(c.warning),
            State::Off => Some(c.muted_stronger_foreground),
        }
    }

    /// What a server out of reach is called: "Off" when it is sometimes on.
    pub fn offline_word(&self) -> &'static str {
        if self.state == State::Off { "Off" } else { "Offline" }
    }

    /// "Off", and when the client last had it, once that is a while ago.
    pub fn off_label(&self) -> String {
        let Some(since) = self.offline_since.filter(|since| now() - since >= 60.) else { return "Off".into() };
        format!("Off · Seen {} ago", ago(since))
    }

    /// The word or two in the chip by its name.
    pub fn status_label(&self) -> String {
        if self.deleting {
            return "Deleting".into();
        }
        match self.state {
            State::Connected => "Connected".into(),
            State::Connecting => "Connecting".into(),
            State::Disconnected => "Offline".into(),
            State::Refused => "Refused".into(),
            State::Off => self.off_label(),
            State::ClientOutdated => "App outdated".into(),
            State::ServerOutdated => "Outdated".into(),
        }
    }

    /// How a group's card says the server is: its system while it answers, else why it doesn't.
    pub fn group_line(&self) -> String {
        match self.state {
            State::Connected => self
                .machine
                .as_ref()
                .map(|machine| machine.os.clone())
                .filter(|os| !os.is_empty())
                .unwrap_or("Online".into()),
            State::Connecting => "Connecting".into(),
            State::Disconnected => "Offline".into(),
            State::Refused => "Refused".into(),
            State::Off => self.off_label(),
            State::ClientOutdated => "App outdated".into(),
            State::ServerOutdated => "Outdated".into(),
        }
    }

    pub fn availability_label(&self) -> &'static str {
        if self.sometimes_off { "Sometimes On" } else { "Always On" }
    }

    /// The colour of the server's state while it can't be reached, which a connecting server
    /// doesn't take.
    pub fn down_tint(&self, c: &crate::theme::Colors) -> Option<gpui_kit::Hsla> {
        self.state_tint(c).filter(|_| self.state != State::Connecting)
    }

    /// Whether the server can wait for its agents before it restarts, or stop them and go on with
    /// them after.
    pub fn can_choose_restart(&self) -> bool {
        self.protocol_version >= 14
    }

    /// Whether threads there can move between accounts and agents.
    pub fn switches_accounts(&self) -> bool {
        self.protocol_version >= 19
    }

    /// Whether it picks the account for new threads and switches accounts at usage limits itself.
    pub fn keeps_account_switching(&self) -> bool {
        self.protocol_version >= motile_protocol::ACCOUNT_SWITCHING_PROTOCOL
    }

    /// Whether it signs its agents' accounts in for the client.
    pub fn signs_in_accounts(&self) -> bool {
        self.protocol_version >= 31
    }

    /// Whether it signs the agent's accounts in for the client, which it learned one agent at a time.
    pub fn signs_in(&self, agent: Agent) -> bool {
        match agent {
            Agent::Claude => self.signs_in_accounts(),
            Agent::Codex => self.protocol_version >= 42,
            Agent::Antigravity => self.protocol_version >= 52,
            Agent::OpenCode => self.protocol_version >= 65,
        }
    }

    /// Whether it answers what is asked in the command panel.
    pub fn answers_panel(&self) -> bool {
        self.protocol_version >= motile_protocol::ASK_PROTOCOL
    }

    /// Whether the server keeps where the user moves its threads in the sidebar.
    pub fn moves_threads(&self) -> bool {
        self.protocol_version >= 21
    }

    /// Whether its threads can be snoozed.
    pub fn snoozes(&self) -> bool {
        self.protocol_version >= 38
    }

    /// Whether the server asks its agents for their models when asked to.
    pub fn refreshes_models(&self) -> bool {
        self.protocol_version >= 23
    }

    /// Whether its branches are named the server's own way: by its instructions, with the random suffix.
    pub fn names_branches_by_default(&self) -> bool {
        self.branch_instructions == self.default_branch_instructions && self.random_branch_suffix != Some(false)
    }

    /// Whether the server can keep its projects' folders pulled on their default branch.
    pub fn pulls_default_branch(&self) -> bool {
        self.protocol_version >= 25
    }

    /// What the server can do with a worktree once its pull request merges.
    pub fn worktree_cleanups(&self) -> &'static [WorktreeCleanup] {
        match self.protocol_version >= 47 {
            true => &[WorktreeCleanup::Off, WorktreeCleanup::BuildFiles, WorktreeCleanup::Delete],
            false => &[WorktreeCleanup::Off, WorktreeCleanup::Delete],
        }
    }

    /// The model's name without its maker, for the model picker.
    pub fn short_name<'a>(&'a self, model: &'a ModelInfo) -> &'a str {
        self.short_model_names.get(&model.id).map_or(model.name.as_str(), String::as_str)
    }

    /// The agent's accounts a person picks from: all but those pinned to one of the gateway's
    /// accounts, which only agents pick.
    pub fn accounts(&self, agent: Agent) -> Vec<&AgentAccount> {
        self.agent_accounts.iter().filter(|account| account.agent == agent && account.pin.is_none()).collect()
    }

    /// The models its writer runs, each once however many accounts run it, for picking one by its id.
    pub fn writer_models(&self) -> Vec<&ModelInfo> {
        let mut seen = std::collections::HashSet::new();
        self.models.iter().filter(|model| seen.insert(model.id.as_str())).collect()
    }

    pub fn writer(&self, purpose: WriterPurpose) -> &WriterPick {
        match purpose {
            WriterPurpose::Text => &self.text_writer,
            WriterPurpose::Dictation => &self.dictation_writer,
            WriterPurpose::Ask => &self.ask_writer,
        }
    }

    pub fn writer_model(&self, purpose: WriterPurpose) -> Option<&ModelInfo> {
        let id = self.writer(purpose).model.as_deref()?;
        self.writer_models().into_iter().find(|model| model.id == id)
    }

    pub fn writer_model_name(&self, purpose: WriterPurpose) -> String {
        self.writer_model(purpose).map_or("Automatic".into(), |model| model.name_with_provider())
    }

    /// The efforts the picked model writes at, "" for automatic first. Only automatic without a
    /// picked model, as the server's pick decides what it runs at.
    pub fn writer_efforts(&self, purpose: WriterPurpose) -> Vec<String> {
        let efforts = self.writer_model(purpose).map(writer_efforts).unwrap_or_default();
        std::iter::once(String::new()).chain(efforts).collect()
    }

    pub fn writer_effort(&self, purpose: WriterPurpose) -> &str {
        self.writer(purpose).effort.as_deref().unwrap_or_default()
    }

    /// The account with that id, or the agent's default one.
    pub fn account(&self, id: Option<&str>, agent: Agent) -> Option<&AgentAccount> {
        let named =
            self.agent_accounts.iter().find(|account| account.agent == agent && Some(account.id.as_str()) == id);
        named.or(self.accounts(agent).first().copied())
    }

    /// The installed agents a newer release is out for, which the server can update.
    pub fn agents_behind(&self) -> Vec<&AgentRelease> {
        self.agent_releases.iter().filter(|release| release.behind() && release.update_command.is_some()).collect()
    }

    /// What updating its agents does, for a button that updates them all.
    pub fn agents_behind_text(&self) -> String {
        let names: Vec<&str> = self.agents_behind().iter().map(|release| agent_name(release.agent)).collect();
        format!("Update {} to the newest version", crate::format::list(&names))
    }

    /// Whether the account is its agent's default, the first of the agent's accounts.
    pub fn is_default_account(&self, account: &AgentAccount) -> bool {
        self.accounts(account.agent).first().is_some_and(|first| first.id == account.id)
    }

    /// The model with that id as the account lists it, or else the first one offered: of the
    /// account's agent, as another agent can have a model of the same id.
    pub fn model<'a>(
        id: Option<&str>,
        account: Option<&str>,
        models: impl IntoIterator<Item = &'a ModelInfo>,
    ) -> Option<&'a ModelInfo> {
        let mut offered: Vec<&ModelInfo> = models.into_iter().collect();
        let agent = offered.iter().find(|model| Some(model.account.as_str()) == account).map(|model| model.agent);
        offered.retain(|model| agent.is_none_or(|agent| model.agent == agent));
        let listed_by_account =
            |model: &&&ModelInfo| model.account.is_empty() || Some(model.account.as_str()) == account;
        let named = || offered.iter().filter(|model| model.named(id));
        named()
            .find(listed_by_account)
            .or_else(|| named().next())
            .or_else(|| offered.iter().find(listed_by_account))
            .or(offered.first())
            .copied()
    }

    /// The model a thread or a bot runs, as its account lists it, or by its own name when the
    /// server doesn't list it. None while the server lists none of its agent's.
    pub fn running(&self, id: Option<&str>, account: &str, agent: Agent, effort: Option<&str>) -> Option<ModelInfo> {
        let offered = self.models.iter().filter(|model| model.agent == agent);
        let offer = Server::model(id, Some(account).filter(|account| !account.is_empty()), offered)?;
        if offer.named(id) {
            return Some(offer.clone());
        }
        let effort = effort.filter(|effort| !effort.is_empty()).map(str::to_string);
        Some(ModelInfo {
            id: id.unwrap_or_default().to_string(),
            name: self.name_of_model(id, agent),
            agent,
            account: account.to_string(),
            efforts: effort.iter().cloned().collect(),
            default_effort: effort,
            contexts: Vec::new(),
            provider: None,
        })
    }

    /// The name of a model the server may not list, or its agent's without one.
    pub fn name_of_model(&self, id: Option<&str>, agent: Agent) -> String {
        let Some(id) = id else { return agent_name(agent).to_string() };
        self.short_model_names.get(id).cloned().unwrap_or_else(|| id.to_string())
    }

    /// The model with that id, or the first offered, and the account it runs under: the one with
    /// that id where the model runs under it, else the first of its agent's that does.
    pub fn runs(&self, model: Option<&str>, account: Option<&str>) -> Option<(&ModelInfo, &AgentAccount)> {
        let model = Server::model(model, account, &self.models)?;
        let accounts = self.accounts(model.agent);
        let named = accounts.iter().find(|offer| Some(offer.id.as_str()) == account && model.runs_under(offer));
        let account = named.or_else(|| accounts.iter().find(|offer| model.runs_under(offer)))?;
        Some((model, account))
    }

    /// The model and account a draft keeps when it moves here from `other`: the model it shows
    /// there, when this server runs it too, on the same account if this server has it, or else on
    /// `remembered`, the one last chosen here.
    pub fn keeps(
        &self,
        model: Option<&str>,
        account: Option<&str>,
        other: &Server,
        remembered: Option<&str>,
    ) -> Option<(String, String)> {
        let shown = Server::model(model, account, &other.models)?;
        let model_id = model.filter(|id| shown.named(Some(id))).unwrap_or(&shown.id);
        let shown_account = other.account(account, shown.agent).map(|account| account.id.as_str());
        let same = self.accounts(shown.agent).into_iter().find(|account| Some(account.id.as_str()) == shown_account);
        let kept = same.or_else(|| self.account(remembered, shown.agent))?;
        if !self.models.iter().any(|model| model.named(Some(model_id)) && model.runs_under(kept)) {
            return None;
        }
        Some((model_id.to_string(), kept.id.clone()))
    }

    /// The model a new thread with these choices would start with, and the account of its agent
    /// that has used clearly less of its limits and runs it, when there is one.
    pub fn roomier_account(&self, model: Option<&str>, account: Option<&str>) -> Option<(&ModelInfo, &str)> {
        let model = Server::model(model, account, &self.models)?;
        let account = self.account(account, model.agent)?;
        let roomier = self.roomier_accounts.get(&account.id)?.get(&model.id)?;
        Some((model, roomier.as_str()))
    }

    /// The model's name, with the account's when its agent has more than one. The Gateway account,
    /// whose threads the gateway places, has no name of its own to show: the gateway's symbol says it.
    pub fn label(&self, model: &ModelInfo, account: Option<&str>) -> String {
        let short = self.short_name(model);
        if self.accounts(model.agent).len() < 2 {
            return short.to_string();
        }
        let Some(account) = self.account(account, model.agent) else { return short.to_string() };
        if account.gateway && account.pin.is_none() {
            return short.to_string();
        }
        format!("{short} · {}", account.name)
    }

    /// Whether the account runs through the gateway, which the gateway's symbol after its name says.
    pub fn runs_through_gateway(&self, account: Option<&str>, agent: Agent) -> bool {
        self.account(account, agent).is_some_and(|account| account.gateway)
    }

    /// Whether the account is pinned to one of the gateway's, which a pin after the gateway's symbol says.
    pub fn runs_pinned(&self, account: Option<&str>, agent: Agent) -> bool {
        self.account(account, agent).is_some_and(|account| account.gateway && account.pin.is_some())
    }
}

/// A server that is installing a new version of itself.
#[derive(Clone, PartialEq, Debug)]
pub struct ServerUpdate {
    /// The version it had when the update began.
    pub from: String,
    /// How much of the download has arrived, when the server knows how much there is.
    pub fraction: Option<f64>,
    /// The new version is installed, and the server starts it once its agents have finished.
    pub waiting: bool,
    /// The new version is installed and the server is starting it.
    pub restarting: bool,
}

impl ServerUpdate {
    pub fn new(from: &str) -> Self {
        Self { from: from.to_string(), fraction: None, waiting: false, restarting: false }
    }

    /// The update as the server itself reports it.
    fn reported(update: motile_protocol::wire::ServerUpdate, from: &str) -> Self {
        use motile_protocol::wire::ServerUpdate as Reported;
        let mut shown = Self::new(from);
        match update {
            Reported::Installing { percent } => shown.fraction = percent.map(|percent| f64::from(percent) / 100.),
            Reported::Waiting => shown.waiting = true,
            Reported::Restarting => shown.restarting = true,
        }
        shown
    }
}

/// A git worktree of a project, made for the thread whose `cwd` it is.
#[derive(Clone, PartialEq, Debug)]
pub struct Worktree {
    pub path: String,
    pub branch: Option<String>,
    pub git: Option<GitStatus>,
    pub git_control: Option<Control>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Project {
    pub id: String,
    pub server_id: String,
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    /// What its server last read from git there.
    pub git: Option<GitStatus>,
    /// The git button for its repository.
    pub git_control: Option<Control>,
    /// The worktree of the thread the project is seen from, when it works in one.
    pub worktree: Option<Worktree>,
    /// Shared by every copy of the project, as a server can have hundreds.
    pub worktrees: Rc<[Worktree]>,
    /// The shell script that runs in every new worktree.
    pub setup: Option<String>,
    /// The icon as a file on this device, once the core has fetched it.
    pub icon_path: Option<String>,
    /// The project of its server that threads start in without one, each in a folder of its own.
    pub no_project: bool,
    /// The same on every server that has the project, which a picker lists once.
    pub key: String,
    pub created_at: f64,
}

impl Project {
    pub const NO_PROJECT_KEY: &str = "no-project";

    pub fn new(view: ProjectView, server_id: &str) -> Self {
        let mut controls = view.worktree_controls;
        let project = view.project;
        Self {
            worktrees: project
                .worktrees
                .into_iter()
                .map(|worktree| Worktree {
                    git_control: controls.remove(&worktree.path),
                    path: worktree.path,
                    branch: worktree.branch,
                    git: worktree.git,
                })
                .collect(),
            id: project.id,
            server_id: server_id.to_string(),
            path: project.path,
            name: project.name,
            branch: project.branch,
            git: project.git,
            git_control: view.git_control,
            worktree: None,
            setup: project.setup,
            icon_path: view.icon_path,
            no_project: project.no_project,
            key: view.key,
            created_at: project.created_at,
        }
    }

    /// How a new thread's headline reads with the project picked: "Let’s build in motile", or
    /// "Let’s build without a project".
    pub fn headline(project: Option<&Project>) -> (&'static str, String) {
        match project {
            None => ("Let’s build in", "a project".into()),
            Some(project) if project.no_project => ("Let’s build", "without a project".into()),
            Some(project) => ("Let’s build in", project.name.clone()),
        }
    }

    /// The symbol a menu shows for it when it has no icon.
    pub fn symbol(&self) -> &'static str {
        if self.no_project { "message-square-dashed" } else { "folder" }
    }

    /// The symbol of where a thread works in it: a detached head, a worktree or a branch.
    pub fn checkout_symbol(&self) -> &'static str {
        if self.git.as_ref().is_some_and(|git| git.branch.is_none()) {
            return "git-commit-horizontal";
        }
        if self.worktree.is_some() { "folder-git-2" } else { "git-branch" }
    }

    /// A thread's pull request: its own, or the one of the worktree it works in.
    pub fn pull_request(&self, thread: &ThreadInfo) -> Option<PullRequest> {
        if let Some(pull_request) = &thread.pull_request {
            return Some(pull_request.clone());
        }
        self.worktrees.iter().find(|worktree| worktree.path == thread.cwd)?.git.as_ref()?.pull_request.clone()
    }

    /// Names the checkout git runs in from here: the project's folder or the thread's worktree.
    pub fn checkout_id(&self) -> String {
        format!("{}:{}", self.id, self.worktree.as_ref().map(|worktree| worktree.path.as_str()).unwrap_or(&self.path))
    }

    /// The project as the thread works in it: with the branch and the git state of its worktree,
    /// when it has one.
    pub fn seen(&self, thread: &ThreadInfo) -> Project {
        let Some(worktree) = self.worktrees.iter().find(|worktree| worktree.path == thread.cwd) else {
            return self.clone();
        };
        let mut seen = self.clone();
        seen.branch = worktree.branch.clone();
        seen.git = worktree.git.clone();
        seen.git_control = worktree.git_control.clone();
        seen.worktree = Some(worktree.clone());
        seen
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ThreadInfo {
    pub thread: Thread,
    /// What its next message runs with, when that differs from what it runs with now.
    pub pick: Option<Pick>,
    pub server_id: String,
    pub unread: bool,
    /// It woke from a snooze by itself since the user last looked at it.
    pub woke: bool,
    /// The part of the sidebar it is listed in.
    pub section: Section,
    /// Its server was asked to delete it and hasn't yet.
    pub deleting: bool,
    /// How the agents its agent started are doing, theirs too.
    pub children: Option<Children>,
    /// It went on on another server, or came from one.
    pub moved: Option<Moved>,
    /// Where it goes, until it is there.
    pub moving_to: Option<MovingTo>,
    /// It went on on another server and is kept here to read.
    pub read_only: bool,
    /// Its server is out of reach: this is how it was when the client last reached it.
    pub out_of_reach: bool,
    /// Its replies can be forked.
    pub forks: bool,
    /// The thread it was forked from, while it has something new to merge back there.
    pub merges_into: Option<String>,
    /// What its agent works towards, or how that ended until the user puts it away.
    pub goal_shown: Option<GoalView>,
    /// When the bot or the group chat whose chat it is fell asleep, while it sleeps.
    pub asleep: Option<f64>,
}

/// What a thread whose server is out of reach shows.
pub const OFFLINE_DETAIL: &str = "This is the last known state.";

impl ThreadInfo {
    /// What the user's next message runs with, which its composer shows.
    pub fn next(&self) -> RunSettings {
        self.pick.as_ref().map_or_else(|| self.thread.run_settings(), |pick| pick.settings.clone())
    }

    /// The model its next message switches it to, which waits for the turn that runs to end.
    pub fn switches_to(&self) -> Option<&HandoffLabel> {
        self.pick.as_ref()?.switches_to.as_ref()
    }
}

impl From<ThreadView> for ThreadInfo {
    fn from(view: ThreadView) -> Self {
        Self {
            thread: view.thread,
            pick: view.pick,
            server_id: view.server_id,
            unread: view.unread,
            woke: view.woke,
            section: view.section,
            deleting: view.deleting,
            children: view.children,
            moved: view.moved,
            moving_to: view.moving_to,
            read_only: view.read_only,
            out_of_reach: view.out_of_reach,
            forks: view.forks,
            merges_into: view.merges_into,
            goal_shown: view.goal_shown,
            asleep: None,
        }
    }
}

impl std::ops::Deref for ThreadInfo {
    type Target = Thread;

    fn deref(&self) -> &Thread {
        &self.thread
    }
}

impl ThreadInfo {
    /// Whether it can be forked from its last reply.
    pub fn can_fork(&self) -> bool {
        self.forks && !self.running && !self.deleting
    }

    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }

    /// Neither archived nor snoozed.
    pub fn is_awake(&self) -> bool {
        matches!(self.section, Section::Active | Section::Working)
    }

    /// The agent's process is still there, working or monitoring.
    pub fn busy(&self) -> bool {
        self.running || self.monitoring
    }

    /// The bot whose chat it is.
    pub fn bot_id(&self) -> Option<&str> {
        motile_protocol::wire::bot_of_project(&self.project_id)
    }

    /// The group chat whose chat it is.
    pub fn group_id(&self) -> Option<&str> {
        motile_protocol::wire::group_of_project(&self.project_id)
    }

    /// It is a bot's chat or a group chat's, which is never listed or acted on as a thread.
    pub fn is_chat(&self) -> bool {
        self.bot_id().is_some() || self.group_id().is_some()
    }

    /// The thread whose agent started this one. The sidebar lists only threads without one.
    pub fn parent_id(&self) -> Option<&str> {
        self.parent.as_ref().map(|parent| parent.thread_id.as_str())
    }

    /// No agent started it, on this server or another, and it isn't a side chat.
    pub fn in_sidebar(&self) -> bool {
        self.parent.is_none()
    }

    /// It works, or an agent it started does.
    pub fn working(&self) -> bool {
        self.running || self.children.as_ref().is_some_and(|children| children.running > 0)
    }

    /// Its goal is neither met nor given up.
    pub fn pursues_goal(&self) -> bool {
        self.goal_shown.as_ref().is_some_and(|goal| goal.state == GoalState::Active)
    }

    /// Its agent ended its turn, and the agents it started work on.
    pub fn waits_on_agents(&self) -> bool {
        !self.running && self.children.as_ref().is_some_and(|children| children.running > 0)
    }

    /// Its agent's process is still there, the agents it started work or it goes to another server,
    /// so it can't be archived yet.
    pub fn unfinished(&self) -> bool {
        self.busy() || self.waits_on_agents() || self.moving_to.is_some()
    }

    /// It is on its way to another server.
    pub fn is_under_way(&self) -> bool {
        self.moving_to.as_ref().is_some_and(|moving| moving.under_way)
    }

    /// What it, or else an agent it started, waits for the user to answer, or a dialog on its
    /// server's screen.
    pub fn waits_for(&self) -> Option<WaitsOn> {
        if let Some(ask) = self.asking() {
            return Some(WaitsOn::Ask(ask));
        }
        if !self.dialogs.is_empty() {
            return Some(WaitsOn::Dialog);
        }
        self.children.as_ref()?.waiting.first().map(|child| WaitsOn::Ask(child.ask))
    }

    /// Where it is listed among the active threads, the highest first: when it was created, last
    /// finished, or came back from the archive or a snooze, until the user moves it. A server from
    /// before positions lists its threads by when they were created.
    pub fn position(&self) -> f64 {
        if self.position > 0. { self.position } else { self.created_at }
    }

    /// Where it is listed among the working threads, the highest first: when it was created, until
    /// the user moves it.
    pub fn working_position(&self) -> f64 {
        if self.working_position > 0. { self.working_position } else { self.created_at }
    }

    /// The section it is listed in once it is neither archived nor snoozed.
    pub fn awake_section(&self) -> Section {
        if self.unfinished() && self.waits_for().is_none() && !self.out_of_reach {
            Section::Working
        } else {
            Section::Active
        }
    }

    /// What its list is in order of, the highest first: when it was archived, how soon it wakes,
    /// or else its position. Active threads keep their place when something happens in them.
    pub fn listed_at(&self) -> f64 {
        if let Some(asleep) = self.asleep {
            return asleep;
        }
        match self.section {
            Section::Archived => self.archived_at.unwrap_or(0.),
            Section::Snoozed => -self.snoozed_until.unwrap_or(0.),
            Section::Active => self.position(),
            Section::Working => self.working_position(),
        }
    }

    /// The order of the sidebar's lists: the highest `listed_at` first, then the highest id.
    pub fn listed_order(one: &ThreadInfo, other: &ThreadInfo) -> std::cmp::Ordering {
        other.listed_at().total_cmp(&one.listed_at()).then_with(|| other.id.cmp(&one.id))
    }

    /// What the tool call that waits for the user asks of them. A server from before `asking`
    /// only says that something waits.
    pub fn asking(&self) -> Option<Ask> {
        self.needs_approval.then(|| self.thread.asking.unwrap_or(Ask::Approval))
    }

    pub fn monitoring_since(&self) -> f64 {
        self.turn_ended_at.unwrap_or(self.updated_at)
    }
}

/// A part of the sidebar's name and its symbol: none for the active threads, which are the
/// sidebar's own.
pub fn section_label(section: Section) -> (&'static str, Option<&'static str>) {
    match section {
        Section::Active => ("Active", None),
        Section::Working => ("Working", Some("circle-dashed")),
        Section::Snoozed => ("Snoozed", Some("alarm-clock")),
        Section::Archived => ("Archived", Some("archive")),
    }
}

/// What a thread waits on the user for: what a tool call asks, or a dialog on its server's screen,
/// which only the user can answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitsOn {
    Ask(Ask),
    Dialog,
}

/// What a thread's status says while it waits: its word and its symbol.
pub fn waiting_label(waiting: WaitsOn) -> (&'static str, &'static str) {
    match waiting {
        WaitsOn::Ask(ask) => ask_label(ask),
        WaitsOn::Dialog => ("Dialog", "app-window"),
    }
}

/// What a thread is said to do while it waits.
pub fn waiting_phrase(waiting: WaitsOn) -> &'static str {
    match waiting {
        WaitsOn::Ask(ask) => ask_phrase(ask),
        WaitsOn::Dialog => "waits on a dialog",
    }
}

/// What a thread's status says while it waits for the user: its word and its symbol.
pub fn ask_label(ask: Ask) -> (&'static str, &'static str) {
    match ask {
        Ask::Approval => ("Approval", "shield"),
        Ask::Question => ("Question", "message-circle-question-mark"),
        Ask::Plan => ("Plan", "clipboard-list"),
    }
}

/// What a thread is said to do while it waits for the user.
pub fn ask_phrase(ask: Ask) -> &'static str {
    match ask {
        Ask::Approval => "needs approval",
        Ask::Question => "has a question",
        Ask::Plan => "has a plan",
    }
}

/// What a thread's status says of why its agent stopped: its word and its symbol.
pub fn interruption_label(interruption: Interruption) -> (&'static str, &'static str) {
    match interruption {
        Interruption::Limit { .. } => ("Limited", "clock"),
        Interruption::Restart => ("Interrupted", "refresh-cw"),
    }
}

/// What the strip above the composer calls why the agent stopped.
pub fn interruption_title(interruption: Interruption) -> &'static str {
    match interruption {
        Interruption::Limit { .. } => "Usage limit reached",
        Interruption::Restart => "Interrupted",
    }
}

/// When the thread goes on, or what it waits for to be continued.
pub fn interruption_detail(interruption: Interruption, at: f64) -> String {
    match interruption {
        Interruption::Restart => "Server restarted before agent finished".into(),
        Interruption::Limit { resets_at: Some(resets_at), continues } if resets_at > at => {
            let stamp = crate::transcript::rows::stamp(resets_at);
            if continues { format!("Continues at {stamp}") } else { format!("Resets at {stamp}") }
        }
        Interruption::Limit { resets_at: Some(_), continues: true } => "Continues in a moment".into(),
        Interruption::Limit { resets_at: Some(_), continues: false } => "The limit has reset".into(),
        Interruption::Limit { resets_at: None, .. } => "Reset time unknown".into(),
    }
}

/// The path with its server's home as `~`.
pub fn shortened(path: &str, home: &str) -> String {
    if home.is_empty() {
        return path.to_string();
    }
    let Some(rest) = path.strip_prefix(home) else { return path.to_string() };
    let separators: &[char] = if motile_protocol::paths::is_windows(home) { &['/', '\\'] } else { &['/'] };
    if !rest.is_empty() && !rest.starts_with(separators) {
        return path.to_string();
    }
    format!("~{rest}")
}

pub fn access_label(access: Access) -> &'static str {
    match access {
        Access::Supervised => "Supervised",
        Access::AcceptEdits => "Auto-Accept Edits",
        Access::Auto => "Auto",
        Access::Full => "Full Access",
    }
}

pub fn access_detail(access: Access) -> &'static str {
    match access {
        Access::Supervised => "Ask before commands and file changes.",
        Access::AcceptEdits => "Approve edits, ask before the rest.",
        Access::Auto => "The agent approves routine actions itself.",
        Access::Full => "Run commands and edits without asking.",
    }
}

pub const ACCESSES: [Access; 4] = [Access::Supervised, Access::AcceptEdits, Access::Auto, Access::Full];

/// What the open thread's agent is doing, and what waits for the user.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Activity {
    pub running: bool,
    pub monitoring: bool,
    pub thinking: bool,
    /// The agent is making its conversation shorter to go on with it.
    pub compacting: bool,
    /// When the compaction that runs began. None from a server too old to say.
    pub compacting_since: Option<f64>,
    /// How many agents it has started that still work.
    pub agents: u32,
    pub started_at: Option<f64>,
    /// The tool calls the running turn waits with until they are allowed or refused.
    pub approvals: Vec<Waiting>,
    /// The messages that wait for the agent to take them.
    pub queued: Vec<Queued>,
    /// Its server is out of reach: this is what the agent did when the client last reached it.
    pub out_of_reach: bool,
}

impl Activity {
    pub fn new(activity: motile_protocol::wire::Activity, waiting: Vec<Waiting>, out_of_reach: bool) -> Self {
        Self {
            out_of_reach,
            running: activity.running,
            monitoring: activity.monitoring,
            thinking: activity.thinking,
            compacting: activity.compacting,
            compacting_since: activity.compacting_since,
            agents: activity.agents,
            started_at: activity.started_at,
            approvals: waiting,
            // What the agent is told of the agents it started isn't the user's to send or take back.
            queued: activity.queued.into_iter().filter(|queued| queued.notice.is_none()).collect(),
        }
    }

    pub fn busy(&self) -> bool {
        self.running || self.monitoring
    }

    /// When what the working line names began: the compaction while one runs, and otherwise the turn.
    pub fn working_since(&self) -> Option<f64> {
        if self.compacting { self.compacting_since } else { self.started_at }
    }

    /// What is shown between sending a first message and the server saying the turn runs.
    pub fn starting() -> Self {
        Self { running: true, started_at: Some(now()), ..Self::default() }
    }

    /// The agent at work on a message sent to it, until its server says how it is. None when it
    /// works already or can't be reached.
    pub fn started_by_sending(&self) -> Option<Self> {
        if self.running || self.out_of_reach {
            return None;
        }
        Some(Self { running: true, started_at: Some(now()), ..self.clone() })
    }

    /// The message that started the agent is taken back: it rests again, unless its server said
    /// how it is since.
    pub fn rest_if_still(&mut self, started: Option<Self>) {
        if started.as_ref() != Some(self) {
            return;
        }
        self.running = false;
        self.started_at = None;
    }
}

/// What an agent runs on, then the other server it works on: "Opus 5.5 · On workshop".
pub fn on_server(runs_on: &str, server: Option<&str>) -> String {
    match (runs_on.is_empty(), server) {
        (_, None) => runs_on.to_string(),
        (true, Some(server)) => format!("On {server}"),
        (false, Some(server)) => format!("{runs_on} · On {server}"),
    }
}

pub trait AgentViewExt {
    fn working(&self) -> bool;
    fn usage(&self) -> Option<String>;
    fn runs_on(&self) -> Option<String>;
    fn facts(&self) -> Option<String>;
}

impl AgentViewExt for AgentView {
    fn working(&self) -> bool {
        self.status == motile_protocol::wire::ToolStatus::Running
    }

    /// "21.4K context · $4.2", as far as each is known.
    fn usage(&self) -> Option<String> {
        let context = self.tokens.map(|count| format!("{} context", crate::format::abbreviated(count)));
        let cost = self.cost_usd.map(crate::format::usd);
        let parts: Vec<String> = [context, cost].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// "6.1-Sol · work", as far as either is known, and "On workshop" for an agent of another server.
    fn runs_on(&self) -> Option<String> {
        let parts: Vec<String> = [self.model.clone(), self.account.clone()].into_iter().flatten().collect();
        let runs_on = on_server(&parts.join(" · "), self.server.as_deref());
        (!runs_on.is_empty()).then_some(runs_on)
    }

    /// "6.1-Sol · work · 21.4K context · $4.2", as far as each is known.
    fn facts(&self) -> Option<String> {
        let parts: Vec<String> = [self.runs_on(), self.usage()].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// A file attached to a message, as the transcript shows it. An image or a video names the file
/// the core has it under, and a video the image that stands for it until it plays. Any other
/// `file` the core has is one to download. A side chat the message points at shows among them,
/// as a card that opens it.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct AttachedFile {
    pub name: String,
    pub media: Option<String>,
    pub video: bool,
    pub poster: Option<String>,
    #[serde(default)]
    pub file: bool,
    #[serde(default)]
    pub size: u64,
}

impl AttachedFile {
    /// Shown as a tile with its picture, not by its name.
    pub fn pictured(&self) -> bool {
        self.media.is_some() && !self.file
    }

    /// The image a tile of it shows.
    pub fn picture(&self) -> Option<&String> {
        if self.video { self.poster.as_ref() } else { self.media.as_ref() }
    }
}

impl From<&motile_core::render::rows::Attached> for AttachedFile {
    fn from(attached: &motile_core::render::rows::Attached) -> Self {
        Self {
            name: attached.name.clone(),
            media: attached.media.clone(),
            video: attached.video,
            poster: attached.poster.clone(),
            file: attached.file,
            size: attached.size,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum UploadState {
    Uploading(f64),
    Ready,
    Failed(String),
}

/// A file in the composer: on its way to the server, or there and ready to be sent.
#[derive(Clone, PartialEq, Debug)]
pub struct Attachment {
    pub id: String,
    /// Where it is on this device. A file that came back from a queued message is only on its
    /// server.
    pub file: Option<PathBuf>,
    pub name: String,
    pub bytes: Option<u64>,
    pub video: bool,
    /// Shown as a tile with its picture, not by its name.
    pub pictured: bool,
    pub server_id: String,
    pub state: UploadState,
    /// Where it is on the server, once it is there.
    pub path: Option<String>,
    pub media: Option<String>,
    pub poster: Option<String>,
    /// What it was marked up from, to be marked up again.
    pub markup: Option<SavedMarkup>,
}

/// What a marked-up attachment keeps to be marked up again: the image before the marks, and them.
#[derive(Clone, PartialEq, Debug)]
pub struct SavedMarkup {
    pub original: PathBuf,
    pub name: String,
    pub marks: String,
    pub notes: Option<String>,
}

pub fn is_video(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    matches!(extension.as_str(), "mov" | "mp4" | "m4v" | "avi" | "mkv" | "webm" | "mpg" | "mpeg" | "3gp")
}

pub fn is_image(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tiff" | "tif" | "ico" | "svg"
    )
}

impl Attachment {
    pub fn from_file(file: PathBuf, server_id: &str) -> Self {
        let video = is_video(&file);
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
            bytes: std::fs::metadata(&file).ok().filter(|metadata| metadata.is_file()).map(|metadata| metadata.len()),
            video,
            pictured: video || is_image(&file),
            file: Some(file),
            server_id: server_id.to_string(),
            state: UploadState::Uploading(0.),
            path: None,
            media: None,
            poster: None,
            markup: None,
        }
    }

    pub fn from_server(path: &str, shown: Option<&AttachedFile>, server_id: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            file: None,
            name: motile_protocol::paths::file_name(path).to_string(),
            bytes: shown.map(|shown| shown.size).filter(|size| *size > 0),
            video: shown.is_some_and(|shown| shown.video),
            pictured: shown.is_some_and(AttachedFile::pictured),
            server_id: server_id.to_string(),
            state: UploadState::Ready,
            path: Some(path.to_string()),
            media: shown.and_then(|shown| shown.media.clone()),
            poster: shown.and_then(|shown| shown.poster.clone()),
            markup: None,
        }
    }

    pub fn attached(&self) -> AttachedFile {
        AttachedFile {
            name: self.name.clone(),
            media: self.media.clone(),
            video: self.media.is_some() && self.video,
            poster: self.poster.clone(),
            file: !self.pictured,
            size: self.bytes.unwrap_or(0),
        }
    }

    pub fn viewed(&self) -> Option<ViewedMedia> {
        if let Some(file) = &self.file {
            return Some(ViewedMedia {
                name: self.name.clone(),
                video: self.video,
                source: MediaSource::File(file.clone()),
                attachment: Some(self.id.clone()),
                opens_at: None,
                pixels: None,
                shown_in: None,
            });
        }
        self.media.as_ref().map(|media| ViewedMedia {
            name: self.name.clone(),
            video: self.video,
            source: MediaSource::Media(media.clone()),
            attachment: Some(self.id.clone()),
            opens_at: None,
            pixels: None,
            shown_in: None,
        })
    }
}

/// An image or a video the viewer shows: a file on this device, or one the core has or fetches.
#[derive(Clone, PartialEq, Debug)]
pub enum MediaSource {
    File(PathBuf),
    Media(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct ViewedMedia {
    pub name: String,
    pub video: bool,
    pub source: MediaSource,
    /// The composer's attachment it is, which marking it up replaces.
    pub attachment: Option<String>,
    /// The size in points it opens at, when not its picture's own: an SVG's, which is drawn far
    /// larger than it is shown so that zooming in stays sharp.
    pub opens_at: Option<(f32, f32)>,
    /// Its picture's size in pixels as the core knows it, which the viewer opens it at before its
    /// file is here.
    pub pixels: Option<(u32, u32)>,
    /// The row of the open thread it is shown in, for the viewer to offer Show in Chat.
    pub shown_in: Option<ShownIn>,
}

/// Where in the open thread an image or a video is shown: the row, and that row's item.
#[derive(Clone, PartialEq, Debug)]
pub struct ShownIn {
    pub item: String,
    pub row: String,
}

/// What the viewer has open: the images and videos of the composer, of one message or of a whole
/// thread as far as they are loaded, the oldest first, and which of all of them is shown.
#[derive(Clone, PartialEq, Debug)]
pub struct Viewing {
    pub items: Vec<ViewedMedia>,
    /// How many there are on either side of `items`, which aren't loaded yet.
    pub older: usize,
    pub newer: usize,
    pub index: usize,
    /// The thread it was opened from, and the list of its images and videos it goes through, once
    /// it does.
    pub thread_id: Option<String>,
    pub list: Option<Listed>,
}

/// A command to run on a server's machine, with its colours as the core's `[start, length, palette
/// index]` spans.
#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct InstallCommand {
    pub command: String,
    #[serde(default)]
    pub spans: Vec<u32>,
}

/// An update a server can't install itself, which the command installs on its machine.
#[derive(Clone, PartialEq, Debug)]
pub struct UpdateByHand {
    pub server_id: String,
    pub message: String,
    pub install: InstallCommand,
}

#[derive(Deserialize, Clone, Debug)]
pub struct EnrollToken {
    pub command: String,
    pub expires_at: f64,
    /// The command's colours, as the core's `[start, length, palette index]` spans.
    #[serde(default)]
    pub spans: Vec<u32>,
    /// The same command for a Windows server, in PowerShell.
    #[serde(default)]
    pub windows: Option<InstallCommand>,
}

impl EnrollToken {
    /// The command to run on a Windows server, or on a Mac or a Linux machine.
    pub fn install(&self, windows: bool) -> InstallCommand {
        match (&self.windows, windows) {
            (Some(command), true) => command.clone(),
            _ => InstallCommand { command: self.command.clone(), spans: self.spans.clone() },
        }
    }

    pub fn is_expired(&self, at: f64) -> bool {
        self.expires_at <= at
    }

    /// How long the command still works, as "14:59".
    pub fn time_left(&self, at: f64) -> String {
        let seconds = (self.expires_at - at).ceil().max(0.) as u64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// The folders of a server under the path typed in the panel.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct FolderListing {
    pub path: String,
    pub typed: String,
    pub parent: Option<String>,
    pub folders: Vec<ListedFolder>,
}

/// An image in a project's folder that can be its icon.
#[derive(Deserialize, Clone, Debug)]
pub struct ProjectImage {
    pub name: String,
    /// The folder it is in, inside the project's. Empty at its top.
    pub folder: String,
    pub path: String,
}

impl ProjectImage {
    /// Its path inside the project's folder.
    pub fn inside(&self) -> String {
        if self.folder.is_empty() { self.name.clone() } else { format!("{}/{}", self.folder, self.name) }
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct ListedFolder {
    pub name: String,
    pub path: String,
    /// What to type to look inside it.
    pub typed: String,
}

pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs_f64())
        .unwrap_or(0.)
}

/// The line under a server, with when it last synced unless it is syncing now.
pub fn sync_line(sync: &SyncView) -> String {
    let Some(synced_at) = sync.synced_at.filter(|_| sync.state != SyncState::Copying) else {
        return sync.text.clone();
    };
    let when = match ago(synced_at) {
        now if now == "now" => "just now".to_string(),
        ago => format!("{ago} ago"),
    };
    match sync.state {
        SyncState::Synced => format!("{} {when}", sync.text),
        _ => format!("{} · Synced {when}", sync.text),
    }
}

/// "now", "5m", "3h", "2d": how long ago, as short as a sidebar needs.
pub fn ago(timestamp: f64) -> String {
    let seconds = (now() - timestamp).max(0.);
    if seconds < 60. {
        return "now".into();
    }
    if seconds < 3600. {
        return format!("{}m", (seconds / 60.) as u64);
    }
    if seconds < 86400. {
        return format!("{}h", (seconds / 3600.) as u64);
    }
    format!("{}d", (seconds / 86400.) as u64)
}

/// "5m", "3h", "2d": how long until then, rounded up, as short as a sidebar needs.
pub fn left(timestamp: f64) -> String {
    let seconds = (timestamp - now()).max(0.);
    if seconds < 60. {
        return "now".into();
    }
    if seconds < 3600. {
        return format!("{}m", (seconds / 60.).ceil() as u64);
    }
    if seconds < 86400. {
        return format!("{}h", (seconds / 3600.).ceil() as u64);
    }
    format!("{}d", (seconds / 86400.).ceil() as u64)
}

/// "850ms", "12s", "3m 05s", "1h 02m".
pub fn duration(milliseconds: u64) -> String {
    if milliseconds < 1000 {
        return format!("{milliseconds}ms");
    }
    let seconds = milliseconds / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    minutes(seconds)
}

/// "3m 05s", "1h 02m": the second unit always takes two digits, so a timer doesn't jump.
fn minutes(seconds: u64) -> String {
    if seconds < 3600 {
        return format!("{}m {:02}s", seconds / 60, seconds % 60);
    }
    format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
}

/// A running timer: "5s", "12m 03s", "1h 03m".
pub fn elapsed(since: f64) -> String {
    let seconds = (now() - since).max(0.) as u64;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    minutes(seconds)
}

/// Whether `version` comes before `other`, comparing their numbers from the left.
pub fn is_older(version: &str, other: Option<&str>) -> bool {
    let Some(other) = other else { return false };
    if version.is_empty() || other.is_empty() {
        return false;
    }
    let numbers = |text: &str| text.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (ours, theirs) = (numbers(version), numbers(other));
    for index in 0..ours.len().max(theirs.len()) {
        let left = ours.get(index).copied().unwrap_or(0);
        let right = theirs.get(index).copied().unwrap_or(0);
        if left != right {
            return left < right;
        }
    }
    false
}

/// How what the user reads names the computer the client runs on.
pub const THIS_DEVICE: &str = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };

/// The file manager's command that shows a file where it is.
pub const REVEAL_IN_FOLDER: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(target_os = "windows") {
    "Show in Explorer"
} else {
    "Show in Folder"
};

/// The last part of a server's path, `x` of `/a/x` and of `C:\\a\\x`.
pub fn last_component(path: &str) -> String {
    let name = motile_protocol::paths::file_name(path);
    if name.is_empty() { path.to_string() } else { name.to_string() }
}

/// What a server's path says before its name: `C:\\a\\` of `C:\\a\\x`, `src/` of `src/x`.
pub fn path_folder(path: &str) -> String {
    let name = motile_protocol::paths::file_name(path);
    path.strip_suffix(name).unwrap_or_default().to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_working_line_counts_from_the_compaction_while_one_runs() {
        let turn = Activity { running: true, started_at: Some(10.), ..Activity::default() };
        assert_eq!(turn.working_since(), Some(10.));
        let compacting = Activity { compacting: true, compacting_since: Some(50.), ..turn.clone() };
        assert_eq!(compacting.working_since(), Some(50.));
        let on_an_old_server = Activity { compacting: true, ..turn };
        assert_eq!(on_an_old_server.working_since(), None, "the turn's time isn't the compaction's");
    }

    #[test]
    fn a_new_account_suggests_a_folder_from_its_name() {
        let mut account = new_account(Agent::Claude);
        account.name = "Work Stuff!".into();
        assert_eq!(account.suggested_folder(&[]), "~/.claude-work-stuff");
        let mut taken = new_account(Agent::Claude);
        taken.folder = "~/.claude-work-stuff".into();
        assert_eq!(account.suggested_folder(&[taken]), "~/.claude-work-stuff-2");
        account.name = "Été".into();
        assert_eq!(account.suggested_folder(&[]), "~/.claude-t");
        account.name = "  ".into();
        assert_eq!(account.suggested_folder(&[]), "");
        account.agent = Agent::Codex;
        account.folder = "~/.codex-work".into();
        assert_eq!(account.sign_in_command(), "CODEX_HOME=~/.codex-work codex login");
        assert_eq!(new_account(Agent::Claude).sign_in_command(), "claude auth login");
        let mut antigravity = new_account(Agent::Antigravity);
        assert_eq!(antigravity.sign_in_command(), "agy acp --login");
        antigravity.name = "Personal".into();
        assert_eq!(antigravity.suggested_folder(&[]), "~/.gemini-personal");
        antigravity.folder = "~/.gemini-personal".into();
        assert_eq!(antigravity.sign_in_command(), "agy acp --login --gemini-dir ~/.gemini-personal");
        let mut opencode = new_account(Agent::OpenCode);
        assert_eq!(opencode.sign_in_command(), "opencode auth login");
        opencode.name = "Personal".into();
        assert_eq!(opencode.suggested_folder(&[]), "~/.opencode-personal");
        opencode.folder = "~/.opencode-personal".into();
        assert_eq!(opencode.sign_in_command(), "XDG_DATA_HOME=~/.opencode-personal opencode auth login");
    }

    #[test]
    fn an_account_says_who_is_signed_in() {
        let mut account = new_account(Agent::Claude);
        assert_eq!(account.settings_description(), None);
        assert_eq!(account.sign_in_warning(), Some("Not signed in"));
        assert!(account.needs_sign_in());
        assert_eq!(account.sign_in_label(), Some("Sign In"));
        account.email = Some("a@b.c".into());
        account.plan = Some("Max".into());
        account.folder = "~/.claude-work".into();
        assert_eq!(account.settings_description().as_deref(), Some("a@b.c · Max · ~/.claude-work"));
        assert_eq!(account.sign_in_warning(), None);
        assert!(!account.needs_sign_in());
        assert_eq!(account.sign_in_label(), Some("Sign In Again"));
        account.gateway = true;
        assert_eq!(account.sign_in_label(), None);
    }

    #[test]
    fn an_account_whose_sign_in_stopped_working_asks_to_sign_in_again() {
        let mut account = AgentAccount { sign_in_again: true, ..new_account(Agent::Claude) };
        for email in [None, Some("a@b.c".to_string())] {
            account.email = email;
            assert!(account.needs_sign_in());
            assert_eq!(account.sign_in_warning(), Some("Sign in again"));
            assert_eq!(account.sign_in_label(), Some("Sign In Again"));
        }
    }

    #[test]
    fn opencode_works_without_signing_in_to_a_provider() {
        let mut account = new_account(Agent::OpenCode);
        assert_eq!(account.sign_in_warning(), None);
        assert_eq!(account.sign_in_label(), Some("Add a Provider"));
        account.email = Some("OpenAI, OpenRouter".into());
        assert_eq!(account.settings_description().as_deref(), Some("OpenAI, OpenRouter"));
        assert_eq!(account.sign_in_label(), Some("Add a Provider"));
    }

    fn release(version: Option<&str>, latest: Option<&str>, update: Option<AgentUpdate>) -> AgentRelease {
        AgentRelease {
            agent: Agent::Codex,
            version: version.map(String::from),
            latest: latest.map(String::from),
            update_command: Some("npm install -g @openai/codex@latest".into()),
            update,
        }
    }

    #[test]
    fn an_agent_says_its_version_and_what_updates_it() {
        let behind = release(Some("0.176.0"), Some("0.177.3"), None);
        assert_eq!(behind.settings_description(), "v0.176.0 · v0.177.3 is available");
        assert_eq!(behind.action_title(), Some("Update"));
        assert_eq!(behind.action_help().as_deref(), Some("Runs npm install -g @openai/codex@latest"));
        let by_hand = AgentRelease { update_command: None, ..behind.clone() };
        assert_eq!(
            by_hand.settings_description(),
            "v0.176.0 · v0.177.3 is available. Update it the way you installed it."
        );
        assert_eq!(by_hand.action_title(), None);
        let current = release(Some("0.177.3"), Some("0.177.3"), None);
        assert_eq!(current.settings_description(), "v0.177.3 · Up to date");
        assert_eq!(current.action_title(), None);
        assert_eq!(release(Some("0.177.3"), None, None).settings_description(), "v0.177.3");
        let updating = release(Some("0.176.0"), Some("0.177.3"), Some(AgentUpdate::Running));
        assert_eq!(updating.settings_description(), "Updating to v0.177.3");
        assert_eq!((updating.action_title(), updating.pending_title()), (Some("Update"), "Updating"));
        let missing = release(None, Some("0.177.3"), None);
        assert_eq!(missing.settings_description(), "Not installed");
        assert_eq!((missing.action_title(), missing.pending_title()), (Some("Install"), "Installing"));
        assert!(!missing.behind());
        let installing = release(None, None, Some(AgentUpdate::Running));
        assert_eq!(installing.settings_description(), "Installing");
        let failed = AgentUpdate::Failed { message: "EACCES".into() };
        let update_failed = release(Some("0.176.0"), Some("0.177.3"), Some(failed.clone()));
        assert_eq!(update_failed.failure(), Some("EACCES"));
        assert_eq!(update_failed.failure_warning(), Some("Update failed"));
        assert_eq!(update_failed.action_title(), Some("Try Again"));
        assert_eq!(release(None, None, Some(failed)).failure_warning(), Some("Install failed"));
    }

    #[test]
    fn a_server_updates_only_the_agents_it_can() {
        let claude = AgentRelease { agent: Agent::Claude, ..release(Some("2.1.200"), Some("2.1.284"), None) };
        let by_hand = AgentRelease { update_command: None, ..release(Some("0.176.0"), Some("0.177.3"), None) };
        let missing = AgentRelease { agent: Agent::Antigravity, ..release(None, Some("1.5.31"), None) };
        let server = Server { agent_releases: vec![claude, by_hand, missing], ..studio() };
        let behind: Vec<Agent> = server.agents_behind().iter().map(|release| release.agent).collect();
        assert_eq!(behind, vec![Agent::Claude]);
        assert_eq!(server.agents_behind_text(), "Update Claude Code to the newest version");
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_older("0.1.9", Some("0.1.12")));
        assert!(!is_older("0.1.12", Some("0.1.12")));
        assert!(!is_older("0.2", Some("0.1.12")));
        assert!(is_older("0.1", Some("0.1.1")));
        assert!(!is_older("", Some("0.1.1")));
        assert!(!is_older("0.1", None));
    }

    #[test]
    fn an_enroll_token_counts_down_to_its_expiry() {
        let token = EnrollToken { command: String::new(), expires_at: 1000., spans: Vec::new(), windows: None };
        assert_eq!(token.time_left(100.5), "15:00");
        assert_eq!(token.time_left(941.), "0:59");
        assert_eq!(token.time_left(1200.), "0:00");
        assert!(!token.is_expired(999.));
        assert!(token.is_expired(1000.));
    }

    fn model(id: &str, account: &str) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: id.into(),
            agent: Agent::Claude,
            account: account.into(),
            efforts: Vec::new(),
            default_effort: None,
            contexts: Vec::new(),
            provider: None,
        }
    }

    #[test]
    fn a_model_is_found_as_its_account_lists_it() {
        let offered = [model("opus", "work"), model("opus", "claude"), model("sonnet", "")];
        assert_eq!(Server::model(Some("opus"), Some("claude"), &offered), Some(&offered[1]));
        assert_eq!(Server::model(Some("opus"), Some("home"), &offered), Some(&offered[0]));
        assert_eq!(Server::model(Some("haiku"), Some("home"), &offered), Some(&offered[2]));
        assert_eq!(Server::model(None, None, &[]), None);
    }

    #[test]
    fn a_model_that_left_the_list_is_never_another_agents_of_the_same_id() {
        let antigravity = ModelInfo { agent: Agent::Antigravity, ..model("opus-5", "antigravity") };
        let offered = [antigravity, model("opus-6", "claude")];
        assert_eq!(Server::model(Some("opus-5"), Some("claude"), &offered), Some(&offered[1]));
        assert_eq!(Server::model(Some("opus-5"), Some("antigravity"), &offered), Some(&offered[0]));
    }

    #[test]
    fn a_thread_shows_the_model_it_runs_when_its_server_doesnt_list_it() {
        let server = Server {
            models: vec![model("opus-6", "claude")],
            short_model_names: HashMap::from([("opus-5".to_string(), "Opus 5".to_string())]),
            ..studio()
        };
        let running = |id, effort| server.running(id, "claude", Agent::Claude, effort).unwrap();
        assert_eq!(running(Some("opus-6"), None).id, "opus-6");
        let old = running(Some("opus-5"), Some("high"));
        assert_eq!((old.id.as_str(), server.short_name(&old)), ("opus-5", "Opus 5"));
        assert_eq!(old.efforts, ["high"]);
        assert_eq!(running(None, None).name, "Claude Code", "its agent picks, so no model is named");
        assert_eq!(server.running(Some("gpt"), "codex", Agent::Codex, None), None);
    }

    /// A connected server that hasn't said what it has.
    pub(crate) fn studio() -> Server {
        Server::from(studio_view())
    }

    fn studio_view() -> ServerView {
        ServerView {
            id: "key".into(),
            name: "studio".into(),
            short_name: "studio".into(),
            platform: "macos".into(),
            removed: false,
            deleting: false,
            sometimes_off: false,
            icon: "server".into(),
            detected_icon: "server".into(),
            machine: None,
            queued_update: None,
            state: State::Connected,
            error: None,
            path: None,
            rtt_ms: None,
            offline_since: None,
            info: None,
            short_model_names: HashMap::new(),
            roomier_accounts: HashMap::new(),
            account_limits: HashMap::new(),
            account_resets: HashMap::new(),
            next_accounts: HashMap::new(),
            accounts_by_room: Vec::new(),
            sync: None,
            computer_use: None,
            screen_setup: None,
            full_disk_access: None,
            access: Default::default(),
            copied_bots: Vec::new(),
            bot_takers: Vec::new(),
        }
    }

    #[test]
    fn a_server_reached_another_way_is_as_the_core_would_tell_it_anew() {
        let told = |path, rtt_ms| Server::from(ServerView { path, rtt_ms, ..studio_view() });
        let ways = [(Some(PathKind::Relay), Some(80)), (Some(PathKind::Direct), Some(12)), (None, None)];
        let mut server = studio();
        for (path, rtt_ms) in ways {
            server.reached_over(path, rtt_ms);
            assert_eq!(server, told(path, rtt_ms));
        }
    }

    #[test]
    fn an_accounts_models_are_in_a_section_for_each_provider() {
        let served = |id: &str, provider: &str| ModelInfo {
            agent: Agent::OpenCode,
            provider: Some(provider.into()),
            ..model(id, "")
        };
        let account = |agent, id: &str| AgentAccount { id: id.into(), name: id.into(), ..new_account(agent) };
        let sections = |accounts: Vec<AgentAccount>| {
            let server = Server { agent_accounts: accounts, ..studio() };
            let models = [
                model("opus", ""),
                served("gpt", "OpenAI"),
                served("pickle", "OpenCode Zen"),
                served("mini", "OpenAI"),
            ];
            let choices = crate::store::model_choices(&server, &models);
            let listed = choices.into_iter().map(|(title, name, _, models)| {
                let models: Vec<String> = models.into_iter().map(|model| model.id).collect();
                (title, name.unwrap_or_default(), models.join(" "))
            });
            listed.collect::<Vec<_>>()
        };
        let section = |title: &str, name: &str, models: &str| (title.to_string(), name.to_string(), models.to_string());
        let claude = account(Agent::Claude, "claude");
        let (first, second) = (account(Agent::OpenCode, "one"), account(Agent::OpenCode, "two"));
        assert_eq!(
            sections(vec![claude, first.clone()]),
            [
                section("Claude Code", "", "opus"),
                section("OpenAI", "", "gpt mini"),
                section("OpenCode Zen", "", "pickle"),
            ]
        );
        assert_eq!(
            sections(vec![first, second]),
            [
                section("OpenAI", "one", "gpt mini"),
                section("OpenCode Zen", "one", "pickle"),
                section("OpenAI", "two", "gpt mini"),
                section("OpenCode Zen", "two", "pickle"),
            ]
        );
    }

    #[test]
    fn a_new_thread_moves_to_the_roomier_account_that_runs_its_model() {
        let account = |id: &str| AgentAccount { id: id.into(), name: id.into(), ..new_account(Agent::Claude) };
        let roomier =
            HashMap::from([("claude".to_string(), HashMap::from([("opus".to_string(), "work".to_string())]))]);
        let server = Server {
            models: vec![model("opus", ""), model("sonnet", "")],
            agent_accounts: vec![account("claude"), account("work")],
            roomier_accounts: roomier,
            ..studio()
        };
        let found = |model, account| server.roomier_account(model, account).map(|(model, to)| (model.id.as_str(), to));
        assert_eq!(found(Some("opus"), Some("claude")), Some(("opus", "work")));
        assert_eq!(found(None, None), Some(("opus", "work")));
        assert_eq!(found(Some("opus"), Some("gone")), Some(("opus", "work")));
        assert_eq!(found(Some("sonnet"), Some("claude")), None);
        assert_eq!(found(Some("opus"), Some("work")), None);
    }

    #[test]
    fn a_draft_keeps_its_model_on_another_server_that_runs_it() {
        let account = |id: &str| AgentAccount { id: id.into(), name: id.into(), ..new_account(Agent::Claude) };
        let mini = Server {
            models: vec![model("opus", ""), model("sonnet", "")],
            agent_accounts: vec![account("claude"), account("work")],
            ..studio()
        };
        let book = Server {
            models: vec![model("haiku", ""), model("sonnet", "")],
            agent_accounts: vec![account("claude"), account("home")],
            ..studio()
        };
        let kept = |model, account, remembered| book.keeps(model, account, &mini, remembered);
        assert_eq!(kept(Some("sonnet"), Some("claude"), None), Some(("sonnet".into(), "claude".into())));
        assert_eq!(kept(Some("sonnet"), Some("work"), Some("home")), Some(("sonnet".into(), "home".into())));
        assert_eq!(kept(Some("sonnet"), Some("work"), None), Some(("sonnet".into(), "claude".into())));
        assert_eq!(kept(Some("opus"), Some("claude"), None), None);
        assert_eq!(kept(None, None, None), None);
        assert_eq!(mini.keeps(None, None, &book, None), None);
        assert_eq!(mini.keeps(Some("gone"), None, &book, None), None);
        assert_eq!(mini.keeps(Some("sonnet"), None, &book, None), Some(("sonnet".into(), "claude".into())));
    }

    #[test]
    fn a_model_runs_under_the_account_asked_for_only_where_the_account_lists_it() {
        let account = |id: &str| AgentAccount { id: id.into(), name: id.into(), ..new_account(Agent::Claude) };
        let server = Server {
            models: vec![model("opus", "work"), model("sonnet", "")],
            agent_accounts: vec![account("claude"), account("work")],
            ..studio()
        };
        let runs = |model, account| server.runs(model, account).map(|(model, to)| (model.id.as_str(), to.id.as_str()));
        assert_eq!(runs(Some("opus"), Some("work")), Some(("opus", "work")));
        assert_eq!(runs(Some("opus"), Some("claude")), Some(("opus", "work")));
        assert_eq!(runs(Some("sonnet"), Some("work")), Some(("sonnet", "work")));
        assert_eq!(runs(Some("sonnet"), Some("gone")), Some(("sonnet", "claude")));
        assert_eq!(runs(None, None), Some(("sonnet", "claude")));
        assert_eq!(Server { models: Vec::new(), ..server.clone() }.runs(None, None), None);
    }

    #[test]
    fn the_gateway_account_leaves_its_name_to_the_symbol() {
        let account = |id: &str| AgentAccount { id: id.into(), name: id.into(), ..new_account(Agent::Claude) };
        let gateway = AgentAccount { gateway: true, ..account("Gateway") };
        let pinned = AgentAccount { gateway: true, pin: Some("seat".into()), ..account("Seat") };
        let server = Server { agent_accounts: vec![account("work"), gateway, pinned], ..studio() };
        let opus = model("opus", "");
        assert_eq!(server.label(&opus, Some("work")), "opus · work");
        assert_eq!(server.label(&opus, Some("Gateway")), "opus");
        assert_eq!(server.label(&opus, Some("Seat")), "opus · Seat");
        assert!(!server.runs_through_gateway(Some("work"), Agent::Claude));
        assert!(server.runs_through_gateway(Some("Gateway"), Agent::Claude));
        assert!(server.runs_through_gateway(Some("Seat"), Agent::Claude));
        assert!(!server.runs_pinned(Some("work"), Agent::Claude));
        assert!(!server.runs_pinned(Some("Gateway"), Agent::Claude));
        assert!(server.runs_pinned(Some("Seat"), Agent::Claude));
    }

    #[test]
    fn a_folder_under_the_home_reads_from_tilde() {
        assert_eq!(shortened("/home/me/code/api", "/home/me"), "~/code/api");
        assert_eq!(shortened("/home/me", "/home/me"), "~");
        assert_eq!(shortened("/home/meg/api", "/home/me"), "/home/meg/api");
        assert_eq!(shortened("/srv/api", ""), "/srv/api");
    }

    #[test]
    fn new_projects_go_to_the_servers_projects_folder() {
        let home = "/home/me".to_string();
        let server =
            |folder: Option<&str>| Server { home: home.clone(), projects_folder: folder.map(String::from), ..studio() };
        assert_eq!(server(Some("/home/me/.motile/projects")).projects_folder_label(), "~/.motile/projects");
        assert_eq!(server(Some("/srv/motile/projects")).projects_folder_label(), "/srv/motile/projects");
        assert_eq!(server(None).projects_folder_label(), "~/projects");
    }

    #[test]
    fn durations_read_as_short_as_they_can() {
        assert_eq!(duration(850), "850ms");
        assert_eq!(duration(12_000), "12s");
        assert_eq!(duration(185_000), "3m 05s");
        assert_eq!(duration(750_000), "12m 30s");
        assert_eq!(duration(3_720_000), "1h 02m");
    }

    pub(crate) fn thread(id: &str, title: &str, cwd: &str) -> ThreadInfo {
        let thread = serde_json::json!({
            "id": id, "title": title, "project_id": "api", "cwd": cwd, "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null,
            "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 0,
        });
        ThreadInfo::from(ThreadView {
            thread: serde_json::from_value(thread).unwrap(),
            server_id: "studio".into(),
            unread: false,
            woke: false,
            section: Section::Active,
            deleting: false,
            children: None,
            moved: None,
            moving_to: None,
            read_only: false,
            out_of_reach: false,
            long: false,
            forks: false,
            merges_into: None,
            goal_shown: None,
            pick: None,
        })
    }

    #[test]
    fn a_project_seen_from_a_thread_takes_its_worktree_and_shares_the_list() {
        let git = |branch: &str, number: Option<u64>| {
            serde_json::json!({
                "branch": branch, "default": false, "remote": true, "upstream": true, "ahead": 0, "behind": 0,
                "ahead_of_default": 0, "changed": 0, "added": 0, "removed": 0, "pull_requests": true,
                "pull_request": number.map(|number| serde_json::json!({
                    "number": number, "title": "", "url": "", "draft": false,
                })),
            })
        };
        let control = |label: &str| Control {
            quick: motile_core::git::Quick { label: label.into(), ..Default::default() },
            menu: Vec::new(),
            warning: None,
        };
        let project = serde_json::json!({
            "id": "api", "path": "/api", "name": "api", "branch": "main", "git": git("main", None), "created_at": 1.0,
            "worktrees": [
                { "path": "/w/one", "branch": "one", "git": git("one", Some(1)) },
                { "path": "/w/two", "branch": "two", "git": git("two", Some(2)) },
            ],
        });
        let view = ProjectView {
            project: serde_json::from_value(project).unwrap(),
            key: "api".into(),
            icon_path: None,
            git_control: Some(control("Pull")),
            worktree_controls: HashMap::from([("/w/two".to_string(), control("Push"))]),
        };
        let project = Project::new(view, "studio");
        let kept = project.clone();
        let label = |project: &Project| project.git_control.as_ref().map(|control| control.quick.label.clone());

        let there = project.seen(&thread("a", "a", "/w/two"));
        assert_eq!((there.branch.as_deref(), label(&there).as_deref()), (Some("two"), Some("Push")));
        assert_eq!(there.git.as_ref().and_then(|git| git.branch.as_deref()), Some("two"));
        assert_eq!((there.worktree.as_ref(), there.checkout_id()), (Some(&project.worktrees[1]), "api:/w/two".into()));
        assert_eq!(project.pull_request(&thread("a", "a", "/w/two")).map(|found| found.number), Some(2));

        let here = project.seen(&thread("a", "a", "/api"));
        assert!(here == project && project == kept);
        assert_eq!(project.pull_request(&thread("a", "a", "/api")), None);
        assert!([&there, &here, &kept].iter().all(|copy| Rc::ptr_eq(&copy.worktrees, &project.worktrees)));
    }
}
