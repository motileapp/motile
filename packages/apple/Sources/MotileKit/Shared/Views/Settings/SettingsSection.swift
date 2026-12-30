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
    /// What it does, in a few words.
    var about: String?
    /// Only on a desktop, or only on a phone; nil on both.
    var desktop: Bool?

    /// Whether this client has the group.
    var shown: Bool {
        guard let desktop else { return true }
        return desktop == (Platform.name == "macos")
    }

    /// What the command panel says under its title.
    var detail: String { [section.title == title ? nil : section.title, about].compactMap { $0 }.joined(separator: " · ") }

    static let all: [SettingsEntry] = [
        SettingsEntry(id: "account", title: "Account", section: .general, keywords: "signed in email sign out", about: "The account you're signed in with"),
        SettingsEntry(id: "updates", title: Platform.name == "macos" ? "Updates" : "Version", section: .general, keywords: "version check for updates release", about: "This app's version and newer ones"),
        SettingsEntry(id: "appearance", title: "Theme", section: .general, keywords: "appearance light dark system mode", about: "Light, dark or as the system is"),
        SettingsEntry(id: "messages", title: "Sent while the agent works", section: .general, keywords: "messages queue steer interrupt", about: "Queue a message or send it right away"),
        SettingsEntry(id: "working-shelf", title: "Working shelf", section: .general, keywords: "sidebar working threads shelf section running monitoring", about: "Working threads on a shelf of their own"),
        SettingsEntry(id: "auto-archive", title: "Archive read threads", section: .general, keywords: "threads auto archive automatically read old quiet inactive days clean up sidebar", about: "Once nothing has happened in them for a while"),
        SettingsEntry(id: "snooze", title: "Snooze", section: .general, keywords: "threads remind later wake times hours morning tomorrow next week monday reset", about: "The times a snoozed thread comes back at"),
        SettingsEntry(id: "turn-changes", title: "Turn changes", section: .general, keywords: "transcript diff files changed edits end of turn hide", about: "The files each turn changed, at its end"),
        SettingsEntry(id: "storage", title: "Images and videos", section: .general, keywords: "storage cache clear media disk", about: "How much space they take on this device"),
        SettingsEntry(id: "log", title: "Log", section: .general, keywords: "troubleshooting debug problem connecting logs file", about: "What the app did, to look into a problem"),
        SettingsEntry(id: "notifications", title: "Notifications", section: .notifications, keywords: "alerts sound banner permission system off", about: "Whether Motile may show them"),
        SettingsEntry(id: "toasts", title: "In-app notifications", section: .notifications, keywords: "toast alerts banner inside", about: "Alerts shown inside the app"),
        SettingsEntry(id: "alert-threads", title: NotificationsText.threads, section: .notifications, keywords: "alerts finished failed approval question plan dialog usage limit", about: "What a thread alerts you about"),
        SettingsEntry(id: "alert-bots", title: NotificationsText.bots, section: .notifications, keywords: "alerts replied routines group chats failed approval question dialog usage limit", about: "What a bot alerts you about"),
        SettingsEntry(id: "live-activities", title: "Live Activities", section: .notifications, keywords: "lock screen dynamic island working agents widget", about: "Working agents on the lock screen", desktop: false),
        SettingsEntry(id: "voice-target", title: "Transcribe With", section: .voice, keywords: "dictation speech microphone voice whisper server cloud device", about: "This device, a server or a cloud provider"),
        SettingsEntry(id: "voice-models", title: "Local Models", section: .voice, keywords: "whisper download model gpu cpu streaming unload", about: "The models that write down what you say"),
        SettingsEntry(id: "voice-providers", title: "Cloud Providers", section: .voice, keywords: "openai grok openrouter elevenlabs api key", about: "API keys for transcribing in the cloud"),
        SettingsEntry(id: "voice-recognition", title: "Recognition", section: .voice, keywords: "language translate english skip silence fillers um uh", about: "The language you speak"),
        SettingsEntry(id: "voice-cleanup", title: "Transcript Cleanup", section: .voice, keywords: "punctuation numbers correction cue scratch that", about: "Punctuation, numbers and corrections"),
        SettingsEntry(id: "voice-dictionary", title: "Dictionary", section: .voice, keywords: "words terms aliases misspellings project personal", about: "Words and names it should know"),
        SettingsEntry(id: "voice-dictation", title: "Dictation", section: .voice, keywords: "shortcut hold toggle push to talk microphone priority bluetooth test", about: "The shortcut and the microphone"),
        SettingsEntry(id: "agent-accounts", title: "Providers", section: .accounts, keywords: "agents versions updates install claude codex antigravity gemini opencode sign in accounts folder subscription plan api key router", about: "Sign in to Claude Code, Codex and the others"),
        SettingsEntry(id: "servers", title: "Servers", section: .servers, keywords: "add remove unlink unlinked delete copies machine agents connected", about: "Add, remove and set up your servers"),
        SettingsEntry(id: "links", title: "Connect Servers", section: .servers, keywords: "link linked control command each other canvas connect agents another server move", about: "Which servers can use each other"),
        SettingsEntry(id: "backup", title: "Backup", section: .servers, keywords: "s3 bucket r2 b2 minio storage sync media restore", about: "Your threads in an S3 bucket"),
        SettingsEntry(id: "relay", title: "Relay", section: .servers, keywords: "iroh relay network connection nat direct", about: "How devices connect when they can't directly"),
        SettingsEntry(id: "auto-update", title: "Update Automatically", section: .servers, keywords: "auto update upgrade new version release install", about: "New releases of Motile and of its providers"),
        SettingsEntry(id: "continue-limits", title: "Continue After Usage Limits", section: .servers, keywords: "rate limit reset resume quota wait", about: "Threads go on once the limit resets"),
        SettingsEntry(id: "continue-restarts", title: "Continue After Restarts", section: .servers, keywords: "restart update crash resume interrupted", about: "Threads go on once the server is back"),
        SettingsEntry(id: "pick-account", title: "Pick the Account for New Threads", section: .servers, keywords: "provider limits usage accounts manage automatically switch quota rate room", about: "The one with the most room left"),
        SettingsEntry(id: "switch-accounts", title: "Switch Accounts at Usage Limits", section: .servers, keywords: "provider limits usage accounts move continue quota rate room", about: "A thread goes on with another account"),
        SettingsEntry(id: "computer-use", title: "Computer Use", section: .servers, keywords: "screen apps desktop click type screenshot accessibility cua", about: "Let agents use the apps on a server"),
        SettingsEntry(id: "answer-dialogs", title: "Answer System Dialogs", section: .servers, keywords: "dialogs prompts popups alerts permission security keychain password firewall allow click through computer use", about: "Let agents answer the system's prompts"),
        SettingsEntry(id: "auto-approve", title: "Dangerously Auto-Approve", section: .servers, keywords: "approve approvals approval permission permissions allow ask prompts yolo bypass full access commands cd dangerous dangerously automatically", about: "Agents with full access never wait for you"),
        SettingsEntry(id: "gateway", title: "Gateway", section: .agentGateway, keywords: "add remove replace enroll docker unbind image volume code connected", about: "The machine that holds your sign-ins"),
        SettingsEntry(id: "gateway-accounts", title: "Accounts", section: .agentGateway, keywords: "claude codex sign in priority accounts pool limits next", about: "The accounts your agents share"),
        SettingsEntry(id: "gateway-log", title: "Log", section: .agentGateway, keywords: "requests errors capture captured headers body", about: "The requests that went through it"),
        SettingsEntry(id: "mcp-servers", title: "MCP Servers", section: .mcpGateway, keywords: "mcp tools connectors linear github notion sentry", about: "The tools your agents can use"),
        SettingsEntry(id: "mcp-activity", title: "Activity", section: .mcpGateway, keywords: "calls tools log errors", about: "The calls your agents made"),
        SettingsEntry(id: "projects", title: "Projects", section: .projects, keywords: "add remove folder icon setup worktree script", about: "Their folders, icons and setup scripts"),
        SettingsEntry(id: "merged", title: "Archive the Thread After Merge or Close", section: .pullRequests, keywords: "merge close finished archive", about: "Once its pull request is done"),
        SettingsEntry(id: "worktrees", title: "Clean Up Worktree After Merge", section: .pullRequests, keywords: "merge pushed branch remove delete build files disk space", about: "Removes what a merged branch leaves behind"),
        SettingsEntry(id: "pull", title: "Automatically Pull", section: .pullRequests, keywords: "default branch main merge sync fetch fast-forward", about: "Keeps projects current with their default branch"),
        SettingsEntry(id: "text-model", title: "Model", section: .textGeneration, keywords: "titles branch names commit messages pull requests writer effort reasoning", about: "Writes titles, commit messages and pull requests"),
        SettingsEntry(id: "dictation-model", title: "Dictation Cleanup", section: .textGeneration, keywords: "voice dictate clean up model effort reasoning", about: "Tidies up what you dictate"),
        SettingsEntry(id: "ask-model", title: "Ask AI", section: .textGeneration, keywords: "command panel question search find model effort reasoning", about: "Reads your questions"),
        SettingsEntry(id: "branch-names", title: "Branch Names", section: .textGeneration, keywords: "instructions prefix naming random suffix", about: "How new branches are named"),
        SettingsEntry(id: "integration-linear", title: "Linear", section: .integrations, keywords: "issues tracker tab connect", about: "Issues beside your threads"),
        SettingsEntry(id: "integration-ricrac", title: "Ricrac", section: .integrations, keywords: "issues tracker tab connect", about: "Issues beside your threads"),
        SettingsEntry(id: "shortcuts", title: "Keybindings", section: .keyboard, keywords: "keys keyboard shortcuts hotkeys commands record keybindings.json", about: "Change any keyboard shortcut"),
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
