package app.motile.core

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.platform.Platform
import app.motile.platform.Symbol

/** A page of the settings, listed in the settings' sidebar. */
enum class SettingsSection(val raw: String) {
    // In the order they are reached for: what the client is, then what it works with, and the keys last.
    General("general"), Notifications("notifications"), Accounts("accounts"), Servers("servers"), AgentGateway("agentGateway"), McpGateway("mcpGateway"), Projects("projects"),
    PullRequests("pullRequests"), TextGeneration("textGeneration"), Voice("voice"), Integrations("integrations"), Keyboard("keyboard");

    val title: String
        get() = when (this) {
            General -> "General"
            Notifications -> "Notifications"
            Voice -> "Voice"
            Keyboard -> "Keybindings"
            Servers -> "Servers"
            Accounts -> "Providers"
            AgentGateway -> "Agent Gateway"
            McpGateway -> "MCP Gateway"
            Projects -> "Projects"
            TextGeneration -> "Text Generation"
            PullRequests -> "Pull Requests"
            Integrations -> "Integrations"
        }

    val symbol: Symbol
        get() = when (this) {
            General -> Symbol.SlidersHorizontal
            Notifications -> Symbol.Bell
            Voice -> Symbol.Mic
            Keyboard -> Symbol.Keyboard
            Servers -> Symbol.Server
            Accounts -> Symbol.Bot
            AgentGateway -> Symbol.Waypoints
            McpGateway -> Symbol.Plug
            Projects -> Symbol.Folder
            TextGeneration -> Symbol.PencilLine
            PullRequests -> Symbol.GitPullRequest
            Integrations -> Symbol.Blocks
        }

    companion object {
        /** The sections this client has: the keyboard's only where there is one to set, as on iOS. */
        val shown: List<SettingsSection> = entries.filter { it != Keyboard }
    }
}

const val workingShelfDescription = "Show working threads on their own shelf."
const val turnChangesDescription = "Show the files each turn changed at its end."

/** The choices of how long a read thread stays quiet before it is archived, in days; 0 never. */
val autoArchiveChoices = listOf(0, 1, 3, 7, 14, 30)
const val autoArchiveDescription = "Archive the threads you've read once nothing has happened in them for this long."

fun autoArchiveLabel(days: Int): String = when (days) {
    0 -> "Never"
    1 -> "After 1 Day"
    else -> "After $days Days"
}

/** What the log is, said beside the way to it. */
val logDescription get() = "What Motile did on this ${Platform.device}, such as connecting to your servers. It helps look into a problem."

const val randomBranchSuffixCaption = "Adds 4 characters."

/** What automatically pulling does, said under its switch. */
const val pullDefaultBranchCaption = "Keeps each project's folder current while it is on its default branch with no changes or commits of its own."

/** One group of settings, as the settings' search finds it. Its `id` is the group's on its page. */
data class SettingsEntry(
    val id: String,
    val title: String,
    val section: SettingsSection,
    /** Words the group is also found by, beyond its title and its section's. */
    val keywords: String,
    /** What it does, in a few words. */
    val about: String? = null,
) {
    /** What the command panel says under its title. */
    val detail: String get() = listOfNotNull(section.title.takeIf { it != title }, about).joinToString(" · ")

    companion object {
        val all = listOf(
            SettingsEntry("account", "Account", SettingsSection.General, "signed in email sign out", about = "The account you're signed in with"),
            SettingsEntry("updates", "Updates", SettingsSection.General, "version check for updates release download install", about = "This app's version and newer ones"),
            SettingsEntry("appearance", "Theme", SettingsSection.General, "appearance light dark system mode", about = "Light, dark or as the system is"),
            SettingsEntry("messages", "Sent while the agent works", SettingsSection.General, "messages queue steer interrupt", about = "Queue a message or send it right away"),
            SettingsEntry("working-shelf", "Working shelf", SettingsSection.General, "sidebar working threads shelf section running monitoring", about = "Working threads on a shelf of their own"),
            SettingsEntry("auto-archive", "Archive read threads", SettingsSection.General, "threads auto archive automatically read old quiet inactive days clean up sidebar", about = "Once nothing has happened in them for a while"),
            SettingsEntry("snooze", "Snooze", SettingsSection.General, "threads remind later wake times hours morning tomorrow next week monday reset", about = "The times a snoozed thread comes back at"),
            SettingsEntry("turn-changes", "Turn changes", SettingsSection.General, "transcript diff files changed edits end of turn hide", about = "The files each turn changed, at its end"),
            SettingsEntry("storage", "Images and videos", SettingsSection.General, "storage cache clear media disk", about = "How much space they take on this device"),
            SettingsEntry("log", "Log", SettingsSection.General, "troubleshooting debug problem connecting logs file", about = "What the app did, to look into a problem"),
            SettingsEntry("notifications", NotificationsText.title, SettingsSection.Notifications, "alerts sound banner permission system off", about = "Whether Motile may show them"),
            SettingsEntry("toasts", NotificationsText.toastsTitle, SettingsSection.Notifications, "toast alerts banner inside", about = "Alerts shown inside the app"),
            SettingsEntry("alert-threads", NotificationsText.threads, SettingsSection.Notifications, "alerts finished failed approval question plan dialog usage limit", about = "What a thread alerts you about"),
            SettingsEntry("alert-bots", NotificationsText.bots, SettingsSection.Notifications, "alerts replied routines group chats failed approval question dialog usage limit", about = "What a bot alerts you about"),
            SettingsEntry("live-activities", NotificationsText.live, SettingsSection.Notifications, "live update notification shade working agents widget", about = "Working agents in the notification shade"),
            SettingsEntry("voice-target", "Transcribe With", SettingsSection.Voice, "dictation voice speech microphone where server cloud device phone", about = "This device, a server or a cloud provider"),
            SettingsEntry("voice-models", "Transcription", SettingsSection.Voice, "dictation whisper models download local model gpu cpu unload streaming", about = "The models that write down what you say"),
            SettingsEntry("voice-providers", "Cloud Providers", SettingsSection.Voice, "dictation openai grok openrouter elevenlabs api key transcription", about = "API keys for transcribing in the cloud"),
            SettingsEntry("voice-language", "Language", SettingsSection.Voice, "dictation voice language translate english turkish", about = "The language you speak"),
            SettingsEntry("voice-dictionary", "Dictionary", SettingsSection.Voice, "dictation words terms misspellings aliases project personal vocabulary", about = "Words and names it should know"),
            SettingsEntry("voice-text", "Skip silence", SettingsSection.Voice, "dictation remove fillers um uh cleanup correction cue punctuation", about = "Leaves pauses and fillers out"),
            SettingsEntry("voice-shortcut", "Dictation Shortcut", SettingsSection.Voice, "dictation keys hold toggle push to talk ctrl shift d", about = "The keys that start dictating"),
            SettingsEntry("voice-microphones", "Microphone Priority", SettingsSection.Voice, "dictation microphone bluetooth wired headset built-in", about = "Which microphone is used first"),
            SettingsEntry("voice-tests", "Test microphone", SettingsSection.Voice, "dictation test model microphone loopback play back", about = "Record something and play it back"),
            SettingsEntry("agent-accounts", "Providers", SettingsSection.Accounts, "agents versions updates install claude codex antigravity gemini opencode sign in accounts folder subscription plan api key router", about = "Sign in to Claude Code, Codex and the others"),
            SettingsEntry("servers", "Servers", SettingsSection.Servers, "add remove unlink unlinked delete copies machine agents connected", about = "Add, remove and set up your servers"),
            SettingsEntry("links", "Connect Servers", SettingsSection.Servers, "link linked servers canvas command commands agents other server move", about = "Which servers can use each other"),
            SettingsEntry("backup", "Backup", SettingsSection.Servers, "s3 bucket r2 b2 minio storage sync media restore", about = "Your threads in an S3 bucket"),
            SettingsEntry("relay", "Relay", SettingsSection.Servers, "iroh relay network connection nat direct", about = "How devices connect when they can't directly"),
            SettingsEntry("auto-update", "Update Automatically", SettingsSection.Servers, "auto update upgrade new version release install", about = "New releases of Motile and of its providers"),
            SettingsEntry("continue-limits", "Continue After Usage Limits", SettingsSection.Servers, "rate limit reset resume quota wait", about = "Threads go on once the limit resets"),
            SettingsEntry("continue-restarts", "Continue After Restarts", SettingsSection.Servers, "restart update crash resume interrupted", about = "Threads go on once the server is back"),
            SettingsEntry("pick-account", "Pick the Account for New Threads", SettingsSection.Servers, "provider limits usage accounts manage automatically switch quota rate room", about = "The one with the most room left"),
            SettingsEntry("switch-accounts", "Switch Accounts at Usage Limits", SettingsSection.Servers, "provider limits usage accounts move continue quota rate room", about = "A thread goes on with another account"),
            SettingsEntry("computer-use", "Computer Use", SettingsSection.Servers, "screen apps desktop click type screenshot accessibility cua", about = "Let agents use the apps on a server"),
            SettingsEntry("answer-dialogs", "Answer System Dialogs", SettingsSection.Servers, "dialogs prompts popups alerts permission security keychain password firewall allow click through computer use", about = "Let agents answer the system's prompts"),
            SettingsEntry("auto-approve", "Dangerously Auto-Approve", SettingsSection.Servers, "approve approvals approval permission permissions allow ask prompts yolo bypass full access commands cd dangerous dangerously automatically", about = "Agents with full access never wait for you"),
            SettingsEntry("gateway", "Gateway", SettingsSection.AgentGateway, "add remove replace enroll docker unbind image volume code connected", about = "The machine that holds your sign-ins"),
            SettingsEntry("gateway-accounts", "Accounts", SettingsSection.AgentGateway, "claude codex sign in priority accounts pool limits next", about = "The accounts your agents share"),
            SettingsEntry("gateway-log", "Log", SettingsSection.AgentGateway, "requests errors capture captured headers body", about = "The requests that went through it"),
            SettingsEntry("mcp-servers", "MCP Servers", SettingsSection.McpGateway, "mcp tools connectors linear github notion sentry", about = "The tools your agents can use"),
            SettingsEntry("mcp-activity", "Activity", SettingsSection.McpGateway, "calls tools log errors", about = "The calls your agents made"),
            SettingsEntry("projects", "Projects", SettingsSection.Projects, "add remove folder icon setup worktree script", about = "Their folders, icons and setup scripts"),
            SettingsEntry("merged", "Archive the thread after merge or close", SettingsSection.PullRequests, "merge close finished archive", about = "Once its pull request is done"),
            SettingsEntry("worktrees", "Clean Up Worktree After Merge", SettingsSection.PullRequests, "merge pushed branch remove delete build files disk space", about = "Removes what a merged branch leaves behind"),
            SettingsEntry("pull", "Automatically pull", SettingsSection.PullRequests, "default branch main merge sync fetch fast-forward", about = "Keeps projects current with their default branch"),
            SettingsEntry("text-model", "Model", SettingsSection.TextGeneration, "titles branch names commit messages pull requests writer effort reasoning", about = "Writes titles, commit messages and pull requests"),
            SettingsEntry("dictation-model", "Dictation Cleanup", SettingsSection.TextGeneration, "voice dictate clean up model effort reasoning", about = "Tidies up what you dictate"),
            SettingsEntry("ask-model", "Ask AI", SettingsSection.TextGeneration, "command panel question search find model effort reasoning", about = "Reads your questions"),
            SettingsEntry("branch-names", "Branch Names", SettingsSection.TextGeneration, "instructions prefix naming random suffix", about = "How new branches are named"),
            SettingsEntry("integration-linear", "Linear", SettingsSection.Integrations, "issues tracker tab connect", about = "Issues beside your threads"),
            SettingsEntry("integration-ricrac", "Ricrac", SettingsSection.Integrations, "issues tracker tab connect", about = "Issues beside your threads"),
            SettingsEntry("shortcuts", "Keybindings", SettingsSection.Keyboard, "keys keyboard shortcuts hotkeys commands record keybindings.json", about = "Change any keyboard shortcut"),
        )

        /** The groups every word of the query is found in, by title, section or keywords, and the shortcuts' commands it finds by name. */
        fun matching(query: String, shortcuts: Shortcuts = Shortcuts()): List<SettingsEntry> {
            val words = query.split(Regex("\\s+")).filter { it.isNotEmpty() }
            if (words.isEmpty()) return emptyList()
            val commands = if (SettingsSection.Keyboard in SettingsSection.shown) {
                shortcuts.commands.map { SettingsEntry("shortcut-${it.first}", it.second, SettingsSection.Keyboard, "shortcut keys") }
            } else emptyList()
            return (all + commands).filter { entry ->
                val text = "${entry.title} ${entry.section.title} ${entry.keywords}"
                entry.section in SettingsSection.shown && words.all { text.contains(it, ignoreCase = true) }
            }
        }
    }
}

/** The group or row of settings a search opened, lit for as long as find's marks are. A newer light outlasts the timers of those before it. */
class SettingsLight {
    var id by mutableStateOf<String?>(null)
        private set
    private var lights = 0
    private val fades = Handler(Looper.getMainLooper())

    fun light(id: String) {
        this.id = id
        val light = ++lights
        fades.postDelayed({ if (lights == light) this.id = null }, LIT_FOR)
    }

    fun clear() {
        lights++
        id = null
    }
}
