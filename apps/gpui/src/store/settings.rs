//! The settings open over the window: which section, the group a search picked and lit, and what
//! the settings change on the servers.

use std::time::Duration;

use gpui_kit::Context;
use motile_core::all_servers::AllServersView;
use motile_core::api::Command;
use motile_protocol::wire::{
    AccountSwitching, Agent, AgentAccount, Bucket, ContinueSettings, PrivacyPane, ProviderSignIn, PullRequestSettings,
    Request, SignInEnd, SignInProvider,
};
use serde::Deserialize;
use serde_json::Value;

use super::find::LIT_FOR;
use super::shortcuts::Shortcuts;
use super::{Reply, Store, preferences};
use crate::models::{Server, agent_name, signed_in_as};

/// A page of the settings, listed in the settings' sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum SettingsSection {
    #[default]
    General,
    Notifications,
    Voice,
    Accounts,
    Servers,
    Projects,
    PullRequests,
    TextGeneration,
    Integrations,
    AgentGateway,
    McpGateway,
    Keyboard,
}

impl SettingsSection {
    /// In the order they are reached for: what the client is, then what it works with, and the
    /// keys last.
    pub const ALL: [SettingsSection; 12] = [
        SettingsSection::General,
        SettingsSection::Notifications,
        SettingsSection::Accounts,
        SettingsSection::Servers,
        SettingsSection::AgentGateway,
        SettingsSection::McpGateway,
        SettingsSection::Projects,
        SettingsSection::PullRequests,
        SettingsSection::TextGeneration,
        SettingsSection::Voice,
        SettingsSection::Integrations,
        SettingsSection::Keyboard,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Notifications => "Notifications",
            SettingsSection::Voice => "Voice",
            SettingsSection::Keyboard => "Keybindings",
            SettingsSection::Servers => "Servers",
            SettingsSection::Accounts => "Providers",
            SettingsSection::Projects => "Projects",
            SettingsSection::TextGeneration => "Text Generation",
            SettingsSection::PullRequests => "Pull Requests",
            SettingsSection::Integrations => "Integrations",
            SettingsSection::AgentGateway => "Agent Gateway",
            SettingsSection::McpGateway => "MCP Gateway",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            SettingsSection::General => "sliders-horizontal",
            SettingsSection::Notifications => "bell",
            SettingsSection::Voice => "mic",
            SettingsSection::Keyboard => "keyboard",
            SettingsSection::Servers => "server",
            SettingsSection::Accounts => "bot",
            SettingsSection::Projects => "folder",
            SettingsSection::TextGeneration => "pencil-line",
            SettingsSection::PullRequests => "git-pull-request",
            SettingsSection::Integrations => "blocks",
            SettingsSection::AgentGateway => "waypoints",
            SettingsSection::McpGateway => "plug",
        }
    }
}

pub const RANDOM_BRANCH_SUFFIX_CAPTION: &str = "Adds 4 characters.";

/// What automatically pulling does, said under its switch.
pub const PULL_DEFAULT_BRANCH_CAPTION: &str =
    "Keeps each project's folder current while it is on its default branch with no changes or commits of its own.";

/// Said under a removed server's bots that a connected server can take over.
pub const RESTORED_BOTS_CAPTION: &str = "Their routines stay paused until you turn them on.";

/// Said under a removed server's bots while no connected server can take them over.
pub const NO_BOT_TAKERS_CAPTION: &str =
    "They can be restored once a server that backs up to your bucket has copied them.";

/// One group of settings, as the settings' search finds it. Its `id` is the group's on its page.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SettingsEntry {
    pub id: String,
    pub title: String,
    pub section: SettingsSection,
    /// Words the group is also found by, beyond its title and its section's.
    pub keywords: &'static str,
}

/// What each group does, in a few words.
const ABOUT: [(&str, &str); 50] = [
    ("account", "The account you're signed in with"),
    ("updates", "This app's version and newer ones"),
    ("appearance", "Light, dark or as the system is"),
    ("messages", "Queue a message or send it right away"),
    ("working-shelf", "Working threads on a shelf of their own"),
    ("auto-archive", "Once nothing has happened in them for a while"),
    ("snooze", "The times a snoozed thread comes back at"),
    ("turn-changes", "The files each turn changed, at its end"),
    ("storage", "How much space they take on this device"),
    ("log", "What the app did, to look into a problem"),
    ("notifications", "Whether Motile may show them"),
    ("toasts", "Alerts shown inside the app"),
    ("alert-threads", "What a thread alerts you about"),
    ("alert-bots", "What a bot alerts you about"),
    ("voice-target", "This device, a server or a cloud provider"),
    ("voice-models", "The models that write down what you say"),
    ("voice-providers", "API keys for transcribing in the cloud"),
    ("voice-recognition", "The language you speak"),
    ("voice-dictionary", "Words and names it should know"),
    ("voice-cleanup", "Punctuation, numbers and corrections"),
    ("voice-shortcut", "The keys that start dictating"),
    ("voice-microphones", "Which microphone is used first"),
    ("agent-accounts", "Sign in to Claude Code, Codex and the others"),
    ("servers", "Add, remove and set up your servers"),
    ("backup", "Your threads in an S3 bucket"),
    ("relay", "How devices connect when they can't directly"),
    ("auto-update", "New releases of Motile and of its providers"),
    ("continue-limits", "Threads go on once the limit resets"),
    ("continue-restarts", "Threads go on once the server is back"),
    ("pick-account", "The one with the most room left"),
    ("switch-accounts", "A thread goes on with another account"),
    ("computer-use", "Let agents use the apps on a server"),
    ("answer-dialogs", "Let agents answer the system's prompts"),
    ("auto-approve", "Agents with full access never wait for you"),
    ("gateway", "The machine that holds your sign-ins"),
    ("gateway-accounts", "The accounts your agents share"),
    ("gateway-log", "The requests that went through it"),
    ("mcp-servers", "The tools your agents can use"),
    ("mcp-activity", "The calls your agents made"),
    ("projects", "Their folders, icons and setup scripts"),
    ("merged", "Once its pull request is done"),
    ("worktrees", "Removes what a merged branch leaves behind"),
    ("pull", "Keeps projects current with their default branch"),
    ("text-model", "Writes titles, commit messages and pull requests"),
    ("dictation-model", "Tidies up what you dictate"),
    ("ask-model", "Reads your questions"),
    ("branch-names", "How new branches are named"),
    ("integration-linear", "Issues beside your threads"),
    ("integration-ricrac", "Issues beside your threads"),
    ("shortcuts", "Change any keyboard shortcut"),
];

/// The titles of the switches of the alerts the user wants.
pub const THREAD_ALERTS: &str = "Threads";
pub const BOT_ALERTS: &str = "Bots";

const ENTRIES: [(&str, &str, SettingsSection, &str); 50] = [
    ("account", "Account", SettingsSection::General, "signed in email sign out"),
    ("updates", "Updates", SettingsSection::General, "version check for updates release"),
    ("appearance", "Theme", SettingsSection::General, "appearance light dark system mode"),
    ("messages", "Sent while the agent works", SettingsSection::General, "messages queue steer interrupt"),
    (
        "working-shelf",
        "Working shelf",
        SettingsSection::General,
        "sidebar working threads shelf section running monitoring",
    ),
    (
        "auto-archive",
        "Archive read threads",
        SettingsSection::General,
        "threads auto archive automatically read old quiet inactive days clean up sidebar",
    ),
    (
        "snooze",
        "Snooze",
        SettingsSection::General,
        "threads remind later wake times hours morning tomorrow next week monday reset",
    ),
    ("turn-changes", "Turn changes", SettingsSection::General, "transcript diff files changed edits end of turn hide"),
    ("storage", "Images and videos", SettingsSection::General, "storage cache clear media disk"),
    ("log", "Log", SettingsSection::General, "troubleshooting debug problem connecting logs file"),
    ("notifications", "Notifications", SettingsSection::Notifications, "alerts sound banner permission system off"),
    ("toasts", "In-app notifications", SettingsSection::Notifications, "toast alerts banner inside"),
    (
        "alert-threads",
        THREAD_ALERTS,
        SettingsSection::Notifications,
        "alerts finished failed approval question plan dialog usage limit",
    ),
    (
        "alert-bots",
        BOT_ALERTS,
        SettingsSection::Notifications,
        "alerts replied routines group chats failed approval question dialog usage limit",
    ),
    (
        "voice-target",
        "Transcribe with",
        SettingsSection::Voice,
        "dictation speech to text where this computer server cloud provider audio",
    ),
    (
        "voice-models",
        "Transcription",
        SettingsSection::Voice,
        "whisper model download remove use existing file gpu cpu unload streaming",
    ),
    ("voice-providers", "Cloud Providers", SettingsSection::Voice, "openai grok openrouter elevenlabs api key cloud"),
    ("voice-recognition", "Recognition", SettingsSection::Voice, "language auto translate english"),
    ("voice-dictionary", "Dictionary", SettingsSection::Voice, "personal project words terms misspellings aliases"),
    (
        "voice-cleanup",
        "Cleanup",
        SettingsSection::Voice,
        "skip silence remove fillers um uh punctuation correction cue",
    ),
    ("voice-shortcut", "Dictation Shortcut", SettingsSection::Voice, "push to talk hold toggle auto keys"),
    ("voice-microphones", "Microphones", SettingsSection::Voice, "priority built-in wired bluetooth test record"),
    (
        "agent-accounts",
        "Providers",
        SettingsSection::Accounts,
        "agents versions updates install claude codex antigravity gemini opencode sign in accounts folder subscription plan api key router",
    ),
    (
        "servers",
        "Servers",
        SettingsSection::Servers,
        "add remove unlink unlinked delete copies machine agents connected",
    ),
    ("backup", "Backup", SettingsSection::Servers, "s3 bucket r2 b2 minio storage sync media restore"),
    ("relay", "Relay", SettingsSection::Servers, "iroh relay network connection nat direct"),
    (
        "auto-update",
        "Update Automatically",
        SettingsSection::Servers,
        "auto update upgrade new version release install",
    ),
    ("continue-limits", "Continue After Usage Limits", SettingsSection::Servers, "rate limit reset resume quota wait"),
    (
        "continue-restarts",
        "Continue After Restarts",
        SettingsSection::Servers,
        "restart update crash resume interrupted",
    ),
    (
        "pick-account",
        "Pick the Account for New Threads",
        SettingsSection::Servers,
        "provider limits usage accounts manage automatically switch quota rate room",
    ),
    (
        "switch-accounts",
        "Switch Accounts at Usage Limits",
        SettingsSection::Servers,
        "provider limits usage accounts move continue quota rate room",
    ),
    (
        "computer-use",
        "Computer Use",
        SettingsSection::Servers,
        "screen apps desktop click type screenshot accessibility cua",
    ),
    (
        "answer-dialogs",
        "Answer System Dialogs",
        SettingsSection::Servers,
        "dialogs prompts popups alerts permission security keychain password firewall allow click through computer use",
    ),
    (
        "auto-approve",
        "Dangerously Auto-Approve",
        SettingsSection::Servers,
        "approve approvals approval permission permissions allow ask prompts yolo bypass full access commands cd dangerous dangerously automatically",
    ),
    (
        "gateway",
        "Gateway",
        SettingsSection::AgentGateway,
        "add remove replace enroll docker unbind image version connected",
    ),
    (
        "gateway-accounts",
        "Accounts",
        SettingsSection::AgentGateway,
        "claude codex sign in accounts priority next limits pool rename turn off",
    ),
    (
        "gateway-log",
        "Log",
        SettingsSection::AgentGateway,
        "requests errors capture captured headers body latency tokens",
    ),
    (
        "mcp-servers",
        "MCP Servers",
        SettingsSection::McpGateway,
        "mcp tools connectors linear github notion sentry servers",
    ),
    ("mcp-activity", "Activity", SettingsSection::McpGateway, "calls tools log errors"),
    ("projects", "Projects", SettingsSection::Projects, "add remove folder icon setup worktree script"),
    (
        "merged",
        "Archive the Thread After Merge or Close",
        SettingsSection::PullRequests,
        "merge close finished archive",
    ),
    (
        "worktrees",
        "Clean Up Worktree After Merge",
        SettingsSection::PullRequests,
        "merge pushed branch remove delete build files disk space",
    ),
    ("pull", "Automatically Pull", SettingsSection::PullRequests, "default branch main merge sync fetch fast-forward"),
    (
        "text-model",
        "Model",
        SettingsSection::TextGeneration,
        "titles branch names commit messages pull requests writer effort reasoning",
    ),
    (
        "dictation-model",
        "Dictation Cleanup",
        SettingsSection::TextGeneration,
        "voice dictate clean up model effort reasoning",
    ),
    (
        "ask-model",
        "Ask AI",
        SettingsSection::TextGeneration,
        "command panel question search find model effort reasoning",
    ),
    ("branch-names", "Branch Names", SettingsSection::TextGeneration, "instructions prefix naming random suffix"),
    ("integration-linear", "Linear", SettingsSection::Integrations, "issues tracker tab connect"),
    ("integration-ricrac", "Ricrac", SettingsSection::Integrations, "issues tracker tab connect"),
    (
        "shortcuts",
        "Keybindings",
        SettingsSection::Keyboard,
        "keys keyboard shortcuts hotkeys commands record keybindings.json",
    ),
];

impl SettingsEntry {
    pub fn groups() -> impl Iterator<Item = SettingsEntry> {
        ENTRIES.iter().map(|(id, title, section, keywords)| SettingsEntry {
            id: id.to_string(),
            title: title.to_string(),
            section: *section,
            keywords,
        })
    }

    /// What the command panel says under its title.
    pub fn detail(&self) -> String {
        let section = self.section.title();
        match ABOUT.iter().find(|(id, _)| *id == self.id) {
            Some((_, about)) if section == self.title => about.to_string(),
            Some((_, about)) => format!("{section} · {about}"),
            None => section.to_string(),
        }
    }

    /// The group of that id, to open as a search would.
    pub fn group(id: &str) -> Option<SettingsEntry> {
        Self::groups().find(|entry| entry.id == id)
    }

    /// The groups every word of the query is found in, by title, section or keywords, and the
    /// shortcuts' commands it finds by name.
    pub fn matching(query: &str, shortcuts: &Shortcuts) -> Vec<SettingsEntry> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let groups = Self::groups();
        let commands = shortcuts.commands.iter().map(|command| SettingsEntry {
            id: format!("shortcut-{}", command.id),
            title: command.label.clone(),
            section: SettingsSection::Keyboard,
            keywords: "shortcut keys",
        });
        groups
            .chain(commands)
            .filter(|entry| {
                let text = format!("{} {} {}", entry.title, entry.section.title(), entry.keywords).to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect()
    }
}

/// A sign-in the server started: its id, the page to sign in on, the code to enter there for one
/// that has its own, and else what the page ends with that finishes it.
#[derive(Clone, PartialEq, Debug)]
pub struct SignInLink {
    pub id: String,
    pub url: String,
    pub device_code: Option<String>,
    pub ends_with: SignInEnd,
    /// What the provider has the user know before they sign in.
    pub notice: Option<String>,
}

impl SignInLink {
    /// Nothing is pasted here: the sign-in is over once the user is done on the page.
    pub fn finishes_by_itself(&self) -> bool {
        self.device_code.is_some() || self.ends_with == SignInEnd::Nothing
    }

    /// The page opens as soon as it is known, unless the user has something to read or copy first.
    pub fn opens_by_itself(&self) -> bool {
        self.device_code.is_none() && self.notice.is_none()
    }
}

/// The account a sign-in saved, by its id, and who signed in.
#[derive(Clone, PartialEq, Debug)]
pub struct SignedIn {
    pub account: String,
    pub who: String,
}

/// What starting a sign-in comes to: a page to go on on, or nothing more to do.
#[derive(Clone, PartialEq, Debug)]
pub enum SignInStarted {
    Link(SignInLink),
    Done(SignedIn),
}

fn sign_in_started(answer: &Value, agent: Agent) -> Result<SignInStarted, String> {
    if answer["type"] == "signed_in" {
        return Ok(SignInStarted::Done(signed_in(answer, agent)));
    }
    let Some(url) = answer["url"].as_str().filter(|url| !url.is_empty()) else {
        return Err(format!("{} didn't give a page to sign in on.", agent_name(agent)));
    };
    Ok(SignInStarted::Link(SignInLink {
        id: answer["id"].as_str().unwrap_or_default().to_string(),
        url: url.to_string(),
        device_code: answer["code"].as_str().map(str::to_string),
        ends_with: SignInEnd::deserialize(&answer["ends_with"]).unwrap_or_default(),
        notice: answer["notice"].as_str().map(str::to_string),
    }))
}

fn signed_in(answer: &Value, agent: Agent) -> SignedIn {
    let who = signed_in_as(answer["email"].as_str(), answer["plan"].as_str());
    SignedIn {
        account: answer["account"].as_str().unwrap_or_default().to_string(),
        who: who.unwrap_or_else(|| agent_name(agent).to_string()),
    }
}

fn providers_of(result: Reply) -> Result<Vec<SignInProvider>, String> {
    let answer = result.map_err(|error| error.message)?;
    Vec::deserialize(&answer["providers"]).map_err(|error| error.to_string())
}

/// An agent's account to sign in again, from the error of the thread whose agent it stopped.
#[derive(Clone, PartialEq, Debug)]
pub struct ThreadSignIn {
    pub thread_id: String,
    pub account_id: String,
}

#[derive(Default)]
pub struct SettingsState {
    /// The section open over the window, while the settings are.
    pub section: Option<SettingsSection>,
    /// The group of settings a search picked, until its page has scrolled to it.
    pub target: Option<String>,
    /// The group or row a search opened, lit to show what was found.
    pub lit: Option<SettingsLight>,
    /// Counts up with each light and whatever ends one, so that a light's timer ends only its own.
    lighting: u64,
    /// `settings.open` asks the sidebar's search field to take the keys, which it does once.
    pub search_focus_asked: bool,
}

/// What a search opened, lit for `LIT_FOR`, then fading out over `LIGHT_FADE`.
#[derive(Clone, PartialEq, Debug)]
pub struct SettingsLight {
    pub id: String,
    pub fading: bool,
    /// Which light it is, which its fade is keyed by.
    pub serial: u64,
}

/// How long a light of the settings takes to go out.
pub const LIGHT_FADE: Duration = Duration::from_millis(800);

impl Store {
    pub fn open_settings(&mut self, section: SettingsSection, target: Option<String>) {
        if !self.account.signed_in {
            return;
        }
        self.shows_usage = false;
        self.settings.section = Some(section);
        self.settings.target = target;
        self.unlight_settings();
    }

    /// Opens what the settings' search found, scrolled to and lit until it fades.
    pub fn open_settings_found(&mut self, entry: &SettingsEntry, cx: &mut Context<Self>) {
        self.open_settings_lit(entry.section, &entry.id, cx);
    }

    /// Opens the settings at the group or item `target`, scrolled to and lit until it fades.
    pub fn open_settings_lit(&mut self, section: SettingsSection, target: &str, cx: &mut Context<Self>) {
        self.open_settings(section, Some(target.to_string()));
        if self.settings.section != Some(section) {
            return;
        }
        self.settings.lighting += 1;
        let serial = self.settings.lighting;
        self.settings.lit = Some(SettingsLight { id: target.to_string(), fading: false, serial });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT_FOR).await;
            let fading = this.update(cx, |store, cx| store.step_settings_light(serial, true, cx));
            if !fading.unwrap_or(false) {
                return;
            }
            cx.background_executor().timer(LIGHT_FADE).await;
            let _ = this.update(cx, |store, cx| store.step_settings_light(serial, false, cx));
        })
        .detach();
    }

    /// Fades the light, or puts it out, if it is still the one lit.
    fn step_settings_light(&mut self, serial: u64, fading: bool, cx: &mut Context<Self>) -> bool {
        if self.settings.lighting != serial {
            return false;
        }
        if fading {
            self.settings.lit.iter_mut().for_each(|light| light.fading = true);
        } else {
            self.settings.lit = None;
        }
        cx.notify();
        true
    }

    fn unlight_settings(&mut self) {
        self.settings.lighting += 1;
        self.settings.lit = None;
    }

    pub fn close_settings(&mut self) {
        self.settings.section = None;
        self.settings.target = None;
        self.unlight_settings();
        self.settings.search_focus_asked = false;
        self.recording_shortcut = None;
    }

    /// Whether working threads have a shelf of their own, or stay among the active ones.
    pub fn working_shelf(&self) -> bool {
        self.preferences.bool_or(preferences::WORKING_SHELF, true)
    }

    pub fn set_working_shelf(&mut self, on: bool) {
        self.set_preference(preferences::WORKING_SHELF, on);
    }

    /// After how many days of quiet a thread the user read is archived, 0 never. The core archives them.
    pub fn auto_archive_days(&self) -> u32 {
        self.preferences.get(preferences::AUTO_ARCHIVE_DAYS).unwrap_or(7)
    }

    pub fn set_auto_archive_days(&mut self, days: u32) {
        self.set_preference(preferences::AUTO_ARCHIVE_DAYS, days);
    }

    /// Whether a finished turn ends with the files it changed, which the core sees to.
    pub fn shows_turn_changes(&self) -> bool {
        self.preferences.bool_or(preferences::TURN_CHANGES, true)
    }

    pub fn set_shows_turn_changes(&mut self, on: bool) {
        self.set_preference(preferences::TURN_CHANGES, on);
    }

    /// What the server does with pull requests by itself.
    pub fn set_pull_request_settings(&mut self, settings: PullRequestSettings, server: &Server) {
        let command = Command::SetPullRequestSettings { server_id: server.id.clone(), settings };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Takes the server to be off some of the time, or always on, for the whole account.
    pub fn set_sometimes_off(&mut self, sometimes_off: bool, server: &Server) {
        let command = Command::SetSometimesOff { server_id: server.id.clone(), sometimes_off };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Shows the server with `icon` on every device of the account; its machine's goes back to
    /// following what the machine says.
    pub fn set_server_icon(&mut self, icon: &str, server: &Server) {
        let command = Command::SetServerIcon { server_id: server.id.clone(), icon: Some(icon.to_string()) };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Has the server install each new release by itself, once no agent works there.
    pub fn set_auto_update(&mut self, enabled: bool, server: &Server) {
        let command = Command::SetAutoUpdate { server_id: server.id.clone(), enabled };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Lets the server's agents see and use the apps on its screen, from each agent's next start.
    pub fn set_computer_use(&mut self, enabled: bool, server: &Server) {
        let command = Command::SetComputerUse { server_id: server.id.clone(), enabled };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Lets the server's agents answer the system's dialogs themselves.
    pub fn set_answer_dialogs(&mut self, enabled: bool, server: &Server) {
        let command = Command::SetAnswerDialogs { server_id: server.id.clone(), enabled };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    pub fn set_auto_approve(&mut self, enabled: bool, server: &Server) {
        let command = Command::SetAutoApprove { server_id: server.id.clone(), enabled };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Has a Mac server open a page of System Settings → Privacy & Security, for whoever is at it.
    pub fn open_privacy_settings(&mut self, pane: PrivacyPane, server: &Server) {
        let command = Command::OpenPrivacySettings { server_id: server.id.clone(), pane };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// The settings every server of the account has on, those linked later too.
    pub fn set_all_servers(&mut self, settings: AllServersView) {
        let command = Command::SetAllServers {
            continue_after_limits: settings.continue_after_limits,
            continue_after_restarts: settings.continue_after_restarts,
            pick_account_for_new_threads: settings.pick_account_for_new_threads,
            switch_accounts_at_limits: settings.switch_accounts_at_limits,
            computer_use: settings.computer_use,
            answer_dialogs: settings.answer_dialogs,
            auto_approve: settings.auto_approve,
            auto_update: settings.auto_update,
        };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// What the server goes on with by itself: threads whose usage limit reset, and threads
    /// whose agents a restart cut off.
    pub fn set_continue_settings(&mut self, settings: ContinueSettings, server: &Server) {
        let command = Command::SetContinueSettings { server_id: server.id.clone(), settings };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Which account of its agent the server's threads take by themselves.
    pub fn set_account_switching(&mut self, settings: AccountSwitching, server: &Server) {
        let command = Command::SetAccountSwitching { server_id: server.id.clone(), settings };
        self.ask(command, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Has the first connected server check the bucket, then backs every server up to it; `None`
    /// stops. `done` hears why it couldn't, if it couldn't.
    pub fn set_backup(
        &mut self,
        bucket: Option<Bucket>,
        done: impl FnOnce(Option<String>, &mut gpui_kit::App) + 'static,
    ) {
        let turns_off = bucket.is_none();
        self.ask(Command::SetBackup { bucket }, move |store, result, cx| {
            let Err(error) = result else { return done(None, cx) };
            if turns_off {
                store.fail(error.clone());
            }
            done(Some(error.message), cx);
        });
    }

    /// Has every device of the account go back to Motile's relay.
    pub fn use_iroh_relays(&mut self) {
        self.ask(Command::SetRelay { url: None }, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Has every device of the account use this iroh relay; `None` goes back to Motile's.
    /// `done` hears why it couldn't, if it couldn't.
    pub fn set_relay(&mut self, url: Option<String>, done: impl FnOnce(Option<String>, &mut gpui_kit::App) + 'static) {
        self.ask(Command::SetRelay { url }, move |_, result, cx| done(result.err().map(|error| error.message), cx));
    }

    /// Adds or changes an account of an agent on the server. `done` hears whether it was kept.
    pub fn save_agent_account(
        &mut self,
        account: AgentAccount,
        server: &Server,
        done: impl FnOnce(bool, &mut gpui_kit::App) + 'static,
    ) {
        self.request_then(&server.id, Request::SaveAgentAccount { account }, move |store, result, cx| {
            let kept = result.is_ok();
            if let Err(error) = result {
                store.fail(error);
            }
            done(kept, cx);
        });
    }

    /// Removes an account. Its threads go on with the agent's default account.
    pub fn remove_agent_account(&mut self, account: &AgentAccount, server: &Server) {
        self.request(&server.id, Request::RemoveAgentAccount { id: account.id.clone() });
    }

    /// Makes an account its agent's default, the one new threads start with.
    pub fn make_agent_account_default(&mut self, account: &AgentAccount, server: &Server) {
        self.request(&server.id, Request::MakeAgentAccountDefault { id: account.id.clone() });
    }

    /// Has the server start signing an account in, to `provider` for an agent with several. `done`
    /// hears the sign-in, or why it couldn't start.
    pub fn start_agent_sign_in(
        &mut self,
        account: AgentAccount,
        provider: Option<ProviderSignIn>,
        server_id: &str,
        done: impl FnOnce(Result<SignInStarted, String>, &mut gpui_kit::App) + 'static,
    ) {
        let agent = account.agent;
        self.request_then(server_id, Request::StartSignIn { account, provider }, move |_, result, cx| {
            done(result.map_err(|error| error.message).and_then(|answer| sign_in_started(&answer, agent)), cx);
        });
    }

    /// Asks the server whom the account can sign in to.
    pub fn list_sign_in_providers(
        &mut self,
        account: AgentAccount,
        server_id: &str,
        done: impl FnOnce(Result<Vec<SignInProvider>, String>, &mut gpui_kit::App) + 'static,
    ) {
        self.request_then(server_id, Request::SignInProviders { account }, move |_, result, cx| {
            done(providers_of(result), cx)
        });
    }

    /// Has the server forget the account's sign-ins of the provider. `done` hears whom it can sign
    /// in to then.
    pub fn sign_out_of_provider(
        &mut self,
        account: AgentAccount,
        provider: String,
        server_id: &str,
        done: impl FnOnce(Result<Vec<SignInProvider>, String>, &mut gpui_kit::App) + 'static,
    ) {
        self.request_then(server_id, Request::SignOutOfProvider { account, provider }, move |_, result, cx| {
            done(providers_of(result), cx)
        });
    }

    /// Hands the server what the sign-in page ended with, or waits for a sign-in that finishes by
    /// itself, which saves `account` with it. `done` hears what it saved, or why not.
    pub fn finish_agent_sign_in(
        &mut self,
        server_id: &str,
        id: String,
        code: String,
        account: AgentAccount,
        done: impl FnOnce(Result<SignedIn, String>, &mut gpui_kit::App) + 'static,
    ) {
        let agent = account.agent;
        self.request_then(server_id, Request::FinishSignIn { id, code, account }, move |_, result, cx| {
            done(result.map_err(|error| error.message).map(|answer| signed_in(&answer, agent)), cx);
        });
    }

    /// Stops a sign-in that waits for its code.
    pub fn cancel_agent_sign_in(&mut self, server_id: &str, id: String) {
        self.send(Command::Request { server_id: server_id.to_string(), request: Request::CancelSignIn { id } });
    }

    /// Opens the sheet that signs the agent's account in again, for the thread whose error asked,
    /// or the gateway's page for the gateway's account.
    pub fn sign_in_again(&mut self, account_id: &str, thread_id: &str) {
        let server = self.threads.get(thread_id).and_then(|thread| self.server(Some(&thread.server_id)));
        let account = server.and_then(|server| server.agent_accounts.iter().find(|account| account.id == account_id));
        if account.is_some_and(|account| account.gateway) {
            return self.open_settings(SettingsSection::AgentGateway, None);
        }
        self.signing_in_thread =
            Some(ThreadSignIn { thread_id: thread_id.to_string(), account_id: account_id.to_string() });
    }
}

#[cfg(test)]
mod tests {
    use motile_core::keybindings::CommandInfo;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_started_sign_in_is_a_page_or_already_over() {
        let link = |answer: Value| match sign_in_started(&answer, Agent::OpenCode) {
            Ok(SignInStarted::Link(link)) => (link.device_code.clone(), link.ends_with, link.finishes_by_itself()),
            other => panic!("{other:?}"),
        };
        let page = |more: Value| {
            let mut answer = json!({"type": "sign_in_link", "id": "7", "url": "https://a.b"});
            answer.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            answer
        };
        assert_eq!(link(page(json!({}))), (None, SignInEnd::Code, false));
        assert_eq!(link(page(json!({"code": "AB-12"}))), (Some("AB-12".into()), SignInEnd::Code, true));
        assert_eq!(link(page(json!({"ends_with": "address"}))), (None, SignInEnd::Address, false));
        assert_eq!(link(page(json!({"ends_with": "nothing"}))), (None, SignInEnd::Nothing, true));
        let opens = |answer: Value| match sign_in_started(&answer, Agent::Antigravity) {
            Ok(SignInStarted::Link(link)) => link.opens_by_itself(),
            other => panic!("{other:?}"),
        };
        assert!(opens(page(json!({}))) && opens(page(json!({"ends_with": "address"}))));
        assert!(!opens(page(json!({"code": "AB-12"}))) && !opens(page(json!({"notice": "Read this"}))));
        let done = json!({"type": "signed_in", "account": "opencode", "email": "OpenAI, OpenRouter", "plan": null});
        let signed_in = SignedIn { account: "opencode".into(), who: "OpenAI, OpenRouter".into() };
        assert_eq!(sign_in_started(&done, Agent::OpenCode), Ok(SignInStarted::Done(signed_in)));
        assert_eq!(
            sign_in_started(&json!({"type": "sign_in_link", "id": "7"}), Agent::OpenCode),
            Err("OpenCode didn't give a page to sign in on.".into())
        );
    }

    #[test]
    fn a_search_finds_groups_and_commands_by_every_word() {
        let shortcuts = Shortcuts {
            commands: vec![CommandInfo { id: "chat.new".into(), label: "New thread".into() }],
            ..Default::default()
        };
        let ids = |query: &str| -> Vec<String> {
            SettingsEntry::matching(query, &shortcuts).into_iter().map(|entry| entry.id).collect()
        };
        assert_eq!(ids("THEME"), vec!["appearance"]);
        assert_eq!(ids("new thread"), vec!["pick-account", "shortcut-chat.new"]);
        assert_eq!(ids("continue restart"), vec!["continue-restarts"]);
        assert_eq!(ids("alert plan"), vec!["alert-threads"]);
        assert_eq!(ids("routines"), vec!["alert-bots"]);
        for query in ["providers", "agents", "accounts", "opencode"] {
            assert!(ids(query).contains(&"agent-accounts".to_string()), "{query}");
        }
        assert!(ids("  ").is_empty());
        assert!(ids("usage tokens cost").is_empty());
    }
}
