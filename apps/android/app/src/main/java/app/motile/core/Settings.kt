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
) {
    companion object {
        val all = listOf(
            SettingsEntry("account", "Account", SettingsSection.General, "signed in email sign out"),
            SettingsEntry("updates", "Updates", SettingsSection.General, "version check for updates release download install"),
            SettingsEntry("appearance", "Theme", SettingsSection.General, "appearance light dark system mode"),
            SettingsEntry("messages", "Sent while the agent works", SettingsSection.General, "messages queue steer interrupt"),
            SettingsEntry("working-shelf", "Working shelf", SettingsSection.General, "sidebar working threads shelf section running monitoring"),
            SettingsEntry("auto-archive", "Archive read threads", SettingsSection.General, "threads auto archive automatically read old quiet inactive days clean up sidebar"),
            SettingsEntry("snooze", "Snooze", SettingsSection.General, "threads remind later wake times hours morning tomorrow next week monday reset"),
            SettingsEntry("turn-changes", "Turn changes", SettingsSection.General, "transcript diff files changed edits end of turn hide"),
            SettingsEntry("storage", "Images and videos", SettingsSection.General, "storage cache clear media disk"),
            SettingsEntry("log", "Log", SettingsSection.General, "troubleshooting debug problem connecting logs file"),
            SettingsEntry("notifications", NotificationsText.title, SettingsSection.Notifications, "alerts sound banner permission system off"),
            SettingsEntry("toasts", NotificationsText.toastsTitle, SettingsSection.Notifications, "toast alerts banner inside"),
            SettingsEntry("alert-threads", NotificationsText.threads, SettingsSection.Notifications, "alerts finished failed approval question plan dialog usage limit"),
            SettingsEntry("alert-bots", NotificationsText.bots, SettingsSection.Notifications, "alerts replied routines group chats failed approval question dialog usage limit"),
            SettingsEntry("live-activities", NotificationsText.live, SettingsSection.Notifications, "live update notification shade working agents widget"),
            SettingsEntry("voice-target", "Transcribe With", SettingsSection.Voice, "dictation voice speech microphone where server cloud device phone"),
            SettingsEntry("voice-models", "Transcription", SettingsSection.Voice, "dictation whisper models download local model gpu cpu unload streaming"),
            SettingsEntry("voice-providers", "Cloud Providers", SettingsSection.Voice, "dictation openai grok openrouter elevenlabs api key transcription"),
            SettingsEntry("voice-language", "Language", SettingsSection.Voice, "dictation voice language translate english turkish"),
            SettingsEntry("voice-dictionary", "Dictionary", SettingsSection.Voice, "dictation words terms misspellings aliases project personal vocabulary"),
            SettingsEntry("voice-text", "Skip silence", SettingsSection.Voice, "dictation remove fillers um uh cleanup correction cue punctuation"),
            SettingsEntry("voice-shortcut", "Dictation Shortcut", SettingsSection.Voice, "dictation keys hold toggle push to talk ctrl shift d"),
            SettingsEntry("voice-microphones", "Microphone Priority", SettingsSection.Voice, "dictation microphone bluetooth wired headset built-in"),
            SettingsEntry("voice-tests", "Test microphone", SettingsSection.Voice, "dictation test model microphone loopback play back"),
            SettingsEntry("agent-accounts", "Providers", SettingsSection.Accounts, "agents versions updates install claude codex antigravity gemini opencode sign in accounts folder subscription plan api key router"),
            SettingsEntry("servers", "Servers", SettingsSection.Servers, "add remove unlink unlinked delete copies machine agents connected"),
            SettingsEntry("links", "Connect Servers", SettingsSection.Servers, "link linked servers canvas command commands agents other server move"),
            SettingsEntry("backup", "Backup", SettingsSection.Servers, "s3 bucket r2 b2 minio storage sync media restore"),
            SettingsEntry("relay", "Relay", SettingsSection.Servers, "iroh relay network connection nat direct"),
            SettingsEntry("auto-update", "Update Automatically", SettingsSection.Servers, "auto update upgrade new version release install"),
            SettingsEntry("continue-limits", "Continue After Usage Limits", SettingsSection.Servers, "rate limit reset resume quota wait"),
            SettingsEntry("continue-restarts", "Continue After Restarts", SettingsSection.Servers, "restart update crash resume interrupted"),
            SettingsEntry("pick-account", "Pick the Account for New Threads", SettingsSection.Servers, "provider limits usage accounts manage automatically switch quota rate room"),
            SettingsEntry("switch-accounts", "Switch Accounts at Usage Limits", SettingsSection.Servers, "provider limits usage accounts move continue quota rate room"),
            SettingsEntry("computer-use", "Computer Use", SettingsSection.Servers, "screen apps desktop click type screenshot accessibility cua"),
            SettingsEntry("answer-dialogs", "Answer System Dialogs", SettingsSection.Servers, "dialogs prompts popups alerts permission security keychain password firewall allow click through computer use"),
            SettingsEntry("auto-approve", "Dangerously Auto-Approve", SettingsSection.Servers, "approve approvals approval permission permissions allow ask prompts yolo bypass full access commands cd dangerous dangerously automatically"),
            SettingsEntry("gateway", "Gateway", SettingsSection.AgentGateway, "add remove replace enroll docker unbind image volume code connected"),
            SettingsEntry("gateway-accounts", "Accounts", SettingsSection.AgentGateway, "claude codex sign in priority accounts pool limits next"),
            SettingsEntry("gateway-log", "Log", SettingsSection.AgentGateway, "requests errors capture captured headers body"),
            SettingsEntry("mcp-servers", "MCP Servers", SettingsSection.McpGateway, "mcp tools connectors linear github notion sentry"),
            SettingsEntry("mcp-activity", "Activity", SettingsSection.McpGateway, "calls tools log errors"),
            SettingsEntry("projects", "Projects", SettingsSection.Projects, "add remove folder icon setup worktree script"),
            SettingsEntry("merged", "Archive the thread after merge or close", SettingsSection.PullRequests, "merge close finished archive"),
            SettingsEntry("worktrees", "Clean Up Worktree After Merge", SettingsSection.PullRequests, "merge pushed branch remove delete build files disk space"),
            SettingsEntry("pull", "Automatically pull", SettingsSection.PullRequests, "default branch main merge sync fetch fast-forward"),
            SettingsEntry("text-model", "Model", SettingsSection.TextGeneration, "titles branch names commit messages pull requests writer effort reasoning"),
            SettingsEntry("dictation-model", "Dictation Cleanup", SettingsSection.TextGeneration, "voice dictate clean up model effort reasoning"),
            SettingsEntry("branch-names", "Branch Names", SettingsSection.TextGeneration, "instructions prefix naming random suffix"),
            SettingsEntry("integration-linear", "Linear", SettingsSection.Integrations, "issues tracker tab connect"),
            SettingsEntry("integration-ricrac", "Ricrac", SettingsSection.Integrations, "issues tracker tab connect"),
            SettingsEntry("shortcuts", "Keybindings", SettingsSection.Keyboard, "keys keyboard shortcuts hotkeys commands record keybindings.json"),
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
