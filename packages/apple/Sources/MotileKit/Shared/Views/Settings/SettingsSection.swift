import Foundation

/// A page of the settings, listed in the settings' sidebar.
enum SettingsSection: String, CaseIterable, Identifiable, Hashable {
    /// In the order they are reached for: what the client is, then what it works with, and the
    /// keys last.
    case general, notifications, accounts, servers, agentGateway, mcpGateway, projects, pullRequests, textGeneration, voice, integrations, keyboard

    var id: String { rawValue }

    /// The sections this client has: the keyboard's only where there is one to set.
    static var shown: [SettingsSection] {
        Platform.name == "macos" ? allCases : allCases.filter { $0 != .keyboard }
    }

    var title: String {
        switch self {
        case .general: "General"
        case .notifications: "Notifications"
        case .voice: "Voice"
        case .keyboard: "Keybindings"
        case .servers: "Servers"
        case .agentGateway: "Agent Gateway"
        case .mcpGateway: "MCP Gateway"
        case .accounts: "Providers"
        case .projects: "Projects"
        case .textGeneration: "Text Generation"
        case .pullRequests: "Pull Requests"
        case .integrations: "Integrations"
        }
    }

    var symbol: Symbol {
        switch self {
        case .general: .slidersHorizontal
        case .notifications: .bell
        case .voice: .mic
        case .keyboard: .keyboard
        case .servers: .server
        case .agentGateway: .waypoints
        case .mcpGateway: .plug
        case .accounts: .bot
        case .projects: .folder
        case .textGeneration: .pencilLine
        case .pullRequests: .gitPullRequest
        case .integrations: .blocks
        }
    }
}

let workingShelfDescription = "Show working threads on their own shelf."
let turnChangesDescription = "Show the files each turn changed at its end."

/// The choices of how long a read thread stays quiet before it is archived, in days; 0 never.
let autoArchiveChoices = [0, 1, 3, 7, 14, 30]
let autoArchiveDescription = "Archive the threads you've read once nothing has happened in them for this long."

func autoArchiveLabel(_ days: Int) -> String {
    guard days > 0 else { return "Never" }
    return days == 1 ? "After 1 Day" : "After \(days) Days"
}

/// What the log is, said beside the way to it.
let logDescription = "What Motile did on this \(Platform.device), such as connecting to your servers. It helps look into a problem."

let randomBranchSuffixCaption = "Adds 4 characters."

/// What automatically pulling does, said under its switch.
let pullDefaultBranchCaption = "Keeps each project's folder current while it is on its default branch with no changes or commits of its own."

/// One group of settings, as the settings' search finds it. Its `id` is the group's on its page.
struct SettingsEntry: Identifiable, Hashable {
    let id: String
    let title: String
    let section: SettingsSection
    /// Words the group is also found by, beyond its title and its section's.
    let keywords: String
    /// Only on a desktop, or only on a phone; nil on both.
    var desktop: Bool?

    /// Whether this client has the group.
    var shown: Bool {
        guard let desktop else { return true }
        return desktop == (Platform.name == "macos")
    }

    static let all: [SettingsEntry] = [
        SettingsEntry(id: "account", title: "Account", section: .general, keywords: "signed in email sign out"),
        SettingsEntry(id: "updates", title: Platform.name == "macos" ? "Updates" : "Version", section: .general, keywords: "version check for updates release"),
        SettingsEntry(id: "appearance", title: "Theme", section: .general, keywords: "appearance light dark system mode"),
        SettingsEntry(id: "messages", title: "Sent while the agent works", section: .general, keywords: "messages queue steer interrupt"),
        SettingsEntry(id: "working-shelf", title: "Working shelf", section: .general, keywords: "sidebar working threads shelf section running monitoring"),
        SettingsEntry(id: "auto-archive", title: "Archive read threads", section: .general, keywords: "threads auto archive automatically read old quiet inactive days clean up sidebar"),
        SettingsEntry(id: "snooze", title: "Snooze", section: .general, keywords: "threads remind later wake times hours morning tomorrow next week monday reset"),
        SettingsEntry(id: "turn-changes", title: "Turn changes", section: .general, keywords: "transcript diff files changed edits end of turn hide"),
        SettingsEntry(id: "storage", title: "Images and videos", section: .general, keywords: "storage cache clear media disk"),
        SettingsEntry(id: "log", title: "Log", section: .general, keywords: "troubleshooting debug problem connecting logs file"),
        SettingsEntry(id: "notifications", title: "Notifications", section: .notifications, keywords: "alerts sound banner permission system off"),
        SettingsEntry(id: "toasts", title: "In-app notifications", section: .notifications, keywords: "toast alerts banner inside"),
        SettingsEntry(id: "alert-threads", title: NotificationsText.threads, section: .notifications, keywords: "alerts finished failed approval question plan dialog usage limit"),
        SettingsEntry(id: "alert-bots", title: NotificationsText.bots, section: .notifications, keywords: "alerts replied routines group chats failed approval question dialog usage limit"),
        SettingsEntry(id: "live-activities", title: "Live Activities", section: .notifications, keywords: "lock screen dynamic island working agents widget", desktop: false),
        SettingsEntry(id: "voice-target", title: "Transcribe With", section: .voice, keywords: "dictation speech microphone voice whisper server cloud device"),
        SettingsEntry(id: "voice-models", title: "Local Models", section: .voice, keywords: "whisper download model gpu cpu streaming unload"),
        SettingsEntry(id: "voice-providers", title: "Cloud Providers", section: .voice, keywords: "openai grok openrouter elevenlabs api key"),
        SettingsEntry(id: "voice-recognition", title: "Recognition", section: .voice, keywords: "language translate english skip silence fillers um uh"),
        SettingsEntry(id: "voice-cleanup", title: "Transcript Cleanup", section: .voice, keywords: "punctuation numbers correction cue scratch that"),
        SettingsEntry(id: "voice-dictionary", title: "Dictionary", section: .voice, keywords: "words terms aliases misspellings project personal"),
        SettingsEntry(id: "voice-dictation", title: "Dictation", section: .voice, keywords: "shortcut hold toggle push to talk microphone priority bluetooth test"),
        SettingsEntry(id: "agent-accounts", title: "Providers", section: .accounts, keywords: "agents versions updates install claude codex antigravity gemini opencode sign in accounts folder subscription plan api key router"),
        SettingsEntry(id: "servers", title: "Servers", section: .servers, keywords: "add remove unlink unlinked delete copies machine agents connected"),
        SettingsEntry(id: "links", title: "Connect Servers", section: .servers, keywords: "link linked control command each other canvas connect agents another server move"),
        SettingsEntry(id: "backup", title: "Backup", section: .servers, keywords: "s3 bucket r2 b2 minio storage sync media restore"),
        SettingsEntry(id: "relay", title: "Relay", section: .servers, keywords: "iroh relay network connection nat direct"),
        SettingsEntry(id: "auto-update", title: "Update Automatically", section: .servers, keywords: "auto update upgrade new version release install"),
        SettingsEntry(id: "continue-limits", title: "Continue After Usage Limits", section: .servers, keywords: "rate limit reset resume quota wait"),
        SettingsEntry(id: "continue-restarts", title: "Continue After Restarts", section: .servers, keywords: "restart update crash resume interrupted"),
        SettingsEntry(id: "pick-account", title: "Pick the Account for New Threads", section: .servers, keywords: "provider limits usage accounts manage automatically switch quota rate room"),
        SettingsEntry(id: "switch-accounts", title: "Switch Accounts at Usage Limits", section: .servers, keywords: "provider limits usage accounts move continue quota rate room"),
        SettingsEntry(id: "computer-use", title: "Computer Use", section: .servers, keywords: "screen apps desktop click type screenshot accessibility cua"),
        SettingsEntry(id: "answer-dialogs", title: "Answer System Dialogs", section: .servers, keywords: "dialogs prompts popups alerts permission security keychain password firewall allow click through computer use"),
        SettingsEntry(id: "auto-approve", title: "Dangerously Auto-Approve", section: .servers, keywords: "approve approvals approval permission permissions allow ask prompts yolo bypass full access commands cd dangerous dangerously automatically"),
        SettingsEntry(id: "gateway", title: "Gateway", section: .agentGateway, keywords: "add remove replace enroll docker unbind image volume code connected"),
        SettingsEntry(id: "gateway-accounts", title: "Accounts", section: .agentGateway, keywords: "claude codex sign in priority accounts pool limits next"),
        SettingsEntry(id: "gateway-log", title: "Log", section: .agentGateway, keywords: "requests errors capture captured headers body"),
        SettingsEntry(id: "mcp-servers", title: "MCP Servers", section: .mcpGateway, keywords: "mcp tools connectors linear github notion sentry"),
        SettingsEntry(id: "mcp-activity", title: "Activity", section: .mcpGateway, keywords: "calls tools log errors"),
        SettingsEntry(id: "projects", title: "Projects", section: .projects, keywords: "add remove folder icon setup worktree script"),
        SettingsEntry(id: "merged", title: "Archive the Thread After Merge or Close", section: .pullRequests, keywords: "merge close finished archive"),
        SettingsEntry(id: "worktrees", title: "Clean Up Worktree After Merge", section: .pullRequests, keywords: "merge pushed branch remove delete build files disk space"),
        SettingsEntry(id: "pull", title: "Automatically Pull", section: .pullRequests, keywords: "default branch main merge sync fetch fast-forward"),
        SettingsEntry(id: "text-model", title: "Model", section: .textGeneration, keywords: "titles branch names commit messages pull requests writer effort reasoning"),
        SettingsEntry(id: "dictation-model", title: "Dictation Cleanup", section: .textGeneration, keywords: "voice dictate clean up model effort reasoning"),
        SettingsEntry(id: "branch-names", title: "Branch Names", section: .textGeneration, keywords: "instructions prefix naming random suffix"),
        SettingsEntry(id: "integration-linear", title: "Linear", section: .integrations, keywords: "issues tracker tab connect"),
        SettingsEntry(id: "integration-ricrac", title: "Ricrac", section: .integrations, keywords: "issues tracker tab connect"),
        SettingsEntry(id: "shortcuts", title: "Keybindings", section: .keyboard, keywords: "keys keyboard shortcuts hotkeys commands record keybindings.json"),
    ]

    /// The groups every word of the query is found in, by title, section or keywords, and the
    /// shortcuts' commands it finds by name.
    static func matching(_ query: String, shortcuts: Shortcuts = Shortcuts()) -> [SettingsEntry] {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return [] }
        let commands = SettingsSection.shown.contains(.keyboard)
            ? shortcuts.commands.map { SettingsEntry(id: "shortcut-\($0.id)", title: $0.label, section: .keyboard, keywords: "shortcut keys") }
            : []
        return (all + commands).filter { entry in
            let text = "\(entry.title) \(entry.section.title) \(entry.keywords)"
            return entry.shown && SettingsSection.shown.contains(entry.section) && words.allSatisfy { text.localizedCaseInsensitiveContains($0) }
        }
    }
}
