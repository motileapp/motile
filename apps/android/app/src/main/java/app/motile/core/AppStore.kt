package app.motile.core

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.BuildConfig
import app.motile.composer.SkillChip
import app.motile.notifications.AlertNotifications
import app.motile.notifications.KeptWork
import app.motile.notifications.Pushes
import app.motile.panel.BotMemory
import app.motile.panel.CodeFind
import app.motile.panel.PanelDetail
import app.motile.panel.PanelTab
import app.motile.panel.PanelTarget
import app.motile.panel.RightPanel
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.sidebar.shortenedFolder
import app.motile.transcript.RowModel
import app.motile.transcript.openui.ExpandedPage
import app.motile.ui.menuSymbol
import java.io.File
import java.util.TimeZone
import java.util.UUID
import kotlin.concurrent.thread
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement

sealed interface Selection {
    val id: String

    data class Draft(override val id: String) : Selection
    data class Thread(override val id: String) : Selection
}

/** A thread that hasn't been sent yet: where it will start and with what. Its text is in `drafts`. */
data class ThreadDraft(
    val id: String = UUID.randomUUID().toString(),
    val projectID: String? = null,
    val model: String? = null,
    /** The id of the account of the model's agent the thread starts with. */
    val agentAccount: String? = null,
    val effort: String? = null,
    val access: Access = Access.Full,
    /** The thread starts in a new worktree, on a branch that starts from `base`. */
    val worktree: Boolean? = null,
    val base: String? = null,
    /** The thread of a removed server the new one goes on from. */
    val from: ContinuedThread? = null,
) {
    val json: Map<String, Any?>
        get() = mapOf(
            "id" to id, "projectID" to projectID, "model" to model, "agentAccount" to agentAccount, "effort" to effort,
            "access" to access.raw, "worktree" to worktree, "base" to base, "from" to from?.json,
        )

    companion object {
        fun of(json: JSON) = ThreadDraft(
            id = json.string("id"),
            projectID = json.optionalString("projectID"),
            model = json.optionalString("model"),
            agentAccount = json.optionalString("agentAccount"),
            effort = json.optionalString("effort"),
            access = Access.of(json.optionalString("access")) ?: Access.Full,
            worktree = json.optionalBool("worktree"),
            base = json.optionalString("base"),
            from = json.obj("from")?.let(ContinuedThread::of),
        )
    }
}

/** A thread of a server removed from the account, which a new thread goes on from on another server, with all that happened in it. */
data class ContinuedThread(val origin: String, val threadID: String, val title: String) {
    val json: Map<String, Any?> get() = mapOf("origin" to origin, "threadID" to threadID, "title" to title)

    companion object {
        fun of(json: JSON) = ContinuedThread(json.string("origin"), json.string("threadID"), json.string("title"))
    }
}

/** A draft as the sidebar lists it. */
data class ListedDraft(
    val draft: ThreadDraft,
    val preview: String,
    /** Its first message is on its way to the server. */
    val sending: Boolean = false,
) {
    val id: String get() = draft.id
}

/** The first message of a draft, from when it is sent until the client has the thread it started, which takes the draft's id. The core's outbox keeps it across restarts and sends it again until its server has it. */
data class SendingDraft(
    val text: String,
    val attachments: List<AttachedFile>,
    val paths: List<String>,
    val serverID: String,
    val startedAt: Double,
) {
    val preview: String get() = AppStore.preview(text, attachments.map { it.name }) ?: ""
    val activity: Activity get() = Activity.starting.copy(startedAt = startedAt)

    companion object {
        fun of(message: OutgoingMessage) = SendingDraft(message.text, message.attachments, message.paths, message.serverID, message.sentAt)

        /** What a client from before the outbox kept of it. */
        fun ofSaved(json: JSON): SendingDraft {
            val command = json.obj("command") ?: EmptyJSON
            return SendingDraft(
                json.string("text"), json.objects("attachments").map(::AttachedFile), command.strings("attachments"),
                command.string("server_id"), json.double("startedAt"),
            )
        }
    }
}

/** Where the command panel opens. */
sealed interface PanelPage {
    /** Everything that can be done from here. */
    data object Commands : PanelPage
    /** A question about the threads and the app, asked at once unless it is empty. */
    data class Ask(val question: String) : PanelPage
    /** The projects, to start a thread in one. */
    data object Projects : PanelPage
    /** The projects, to choose the one the open draft works in. */
    data object DraftProject : PanelPage
    /** The threads, to open one. */
    data object Threads : PanelPage
    /** The servers, to add a project on one. */
    data object Servers : PanelPage
    /** A bot named as typed, on each server it can be made on. */
    data object NewBot : PanelPage
    /** The ways to add a project on the server. */
    data class Sources(val serverID: String) : PanelPage
    data class NewProject(val serverID: String) : PanelPage
    /** The repositories of the server's GitHub login, to clone one. */
    data class GitHub(val serverID: String) : PanelPage
    /** What GitHub needs on the server before its repositories can be listed. */
    data class GitHubSetup(val serverID: String) : PanelPage
    /** The server's folders, to add one. */
    data class Folder(val serverID: String) : PanelPage
    /** The folders and images of the project's server, to make one its icon. */
    data class Icon(val projectID: String) : PanelPage
    /** The files of the open thread's folder, to open one. */
    data object Files : PanelPage
    /** The lines of the open thread's folder's files that have what is typed. */
    data object Contents : PanelPage
    /** System, light or dark. */
    data object Appearance : PanelPage
    /** A time to write, or one of those it suggests, to snooze threads until. */
    data class Snooze(val snooze: CustomSnooze) : PanelPage
    /** The calendar, to snooze threads until a day of it. */
    data class SnoozeDate(val snooze: CustomSnooze) : PanelPage
}

/** A project that a server is making or cloning. */
data class AddingProject(val serverID: String, val name: String)

/** What the images and videos fetched from the servers take on this device, and what they may take. */
data class MediaStorage(val used: Long, val limit: Long)

data class UndoNotice(val kind: Kind, val threadIDs: List<String>, val text: String) {
    sealed interface Kind {
        data class Archive(val wasOpen: Boolean) : Kind
        data object Snooze : Kind
        /** Bots or group chats put to rest, by their chats. */
        data object Rest : Kind
        /** The draft, where it was among the drafts, and whether it was open. */
        data class Discard(val draft: ThreadDraft, val index: Int, val wasOpen: Boolean) : Kind
        /** Its threads are only deleted on their servers once the offer goes. */
        data class Delete(val wasOpen: Boolean) : Kind
        /** The bot is only deleted on its server once the offer goes. */
        data class DeleteBot(val id: String, val wasOpen: Boolean) : Kind
        /** The group chat is only deleted on its server once the offer goes. */
        data class DeleteGroup(val id: String, val wasOpen: Boolean) : Kind
    }
}

/** The threads a custom snooze is being set for. */
data class CustomSnooze(val threadIDs: List<String>, val fromSidebar: Boolean)

/** An agent's account to sign in again, from the error of the thread whose agent it stopped. */
data class ThreadSignIn(val threadID: String, val accountID: String)

/** An update a server can't install itself, which the command installs on its machine. */
data class UpdateByHand(val serverID: String, val message: String, val install: InstallCommand)

/** How many changed threads are moved in their lists; for more, sorting the lists again is faster. */
private const val PLACED_ONE_BY_ONE = 4

/**
 * Everything the views show. It mirrors the core: commands go to it, and its events change the
 * state here. All of it is used on the main thread.
 */
class AppStore(private val context: Context) {
    // Account
    var account by mutableStateOf(Account())
        private set
    /** Whether the core has sent what it remembers from last time. Until then nothing is drawn. */
    var ready by mutableStateOf(false)
        private set
    var signingIn by mutableStateOf(false)
        private set
    var signInError by mutableStateOf<String?>(null)
    var enrollToken by mutableStateOf<EnrollToken?>(null)
        private set
    var enrollTokenPending by mutableStateOf(false)
        private set
    var showsAddServer by mutableStateOf(false)
    /** The section of the settings open over the client, while they are. */
    private var settingsState by mutableStateOf<SettingsSection?>(null)
    var settings: SettingsSection?
        get() = settingsState
        set(value) {
            settingsState = value
            pageChanged()
        }
    /** What the agents spent and what is left of their plans is open over the client. */
    private var showsUsageState by mutableStateOf(false)
    var showsUsage: Boolean
        get() = showsUsageState
        set(value) {
            showsUsageState = value
            pageChanged()
        }
    /** What the usage shows, kept while it is closed so that it opens with what was last read. */
    var usage by mutableStateOf(UsageModel())
        private set
    /** The group of settings a search picked, until its page has scrolled to it. */
    var settingsTarget by mutableStateOf<String?>(null)
    /** What is typed in the settings' search. */
    var settingsQuery by mutableStateOf("")
    /** What the settings' search opened, lit for a while. */
    val settingsLight = SettingsLight()
    /** The settings' search field is to take the keys once the settings show, if a keyboard with keys is attached. */
    var settingsSearchFocusAsked by mutableStateOf(false)
    /** A step of `do.sh`'s for the MCP Gateway page, which it takes as a finger would. */
    var mcpStep by mutableStateOf<String?>(null)
    /** The thread whose sidebar row `do.sh` has slid aside, to show what its swipe offers. */
    var swipeStep by mutableStateOf<String?>(null)
    /** The sidebar's part `do.sh` has opened ("working", "snoozed" or "archived"), or closed, with a "-" before it. */
    var expandStep by mutableStateOf<String?>(null)
    /** The thread's settings are open over the client, where they aren't around the composer. */
    var showsThreadSettings by mutableStateOf(false)
    var modelPickerJump by mutableStateOf<Int?>(null)
    var modelPickerProviderStep by mutableStateOf<Int?>(null)
    /** Files are being dragged over the thread. */
    var dropTargeted by mutableStateOf(false)
    /** Files are being dragged over the composer's text, which takes drops itself. */
    var composerDropTargeted by mutableStateOf(false)
    /** The branch picker is open. Its branches are `null` until your server has listed them. */
    var showsBranches by mutableStateOf(false)
    var listedBranches by mutableStateOf<Result<List<Branch>>?>(null)
        private set
    private var branchesProjectID: String? = null
    /** Each project's branches as last listed, which the picker opens on while it lists them again. */
    private val knownBranches = HashMap<String, List<Branch>>()
    /** The project whose changes the commit sheet is open on, with the files it was opened with. */
    var committingProject by mutableStateOf<Project?>(null)
    /** The account the sign-in sheet signs in again, for the thread whose error asked. */
    var signingInThread by mutableStateOf<ThreadSignIn?>(null)
    /** The update of a server that can't install it itself, shown with the command that does. */
    var updatingByHand by mutableStateOf<UpdateByHand?>(null)
    var gitFiles by mutableStateOf(emptyList<ChangedFile>())
        private set
    /** An action that pushes from the default branch, until the user says where it should happen. */
    var pendingGit by mutableStateOf<PendingGit?>(null)
    /** The stage a git action is at, by the checkout it runs in. */
    var gitStages by mutableStateOf(mapOf<String, GitStage>())
        private set
    /** The projects whose folders their servers are making git repositories. */
    var initializingGit by mutableStateOf(setOf<String>())
        private set
    /** The `draftWorktreeKey`s whose base is being pulled. */
    var pullingBases by mutableStateOf(setOf<String>())
        private set
    private var shownToast by mutableStateOf<Toast?>(null)
    private var shownNotice by mutableStateOf<Notice?>(null)
    private var shownCount = 0L
    /** Which showing of the toast and of the notice this is, new each time another comes, so a swipe dismisses only the one it threw. */
    var toastSerial by mutableLongStateOf(0L)
        private set
    var noticeSerial by mutableLongStateOf(0L)
        private set
    /** Gone, by any way, it takes its countdown with it. */
    var toast: Toast?
        get() = shownToast
        private set(value) {
            if (value == null) toastCountdown.cancel() else if (value != shownToast) toastSerial = ++shownCount
            shownToast = value
        }
    var notice: Notice?
        get() = shownNotice
        private set(value) {
            if (value == null) noticeCountdown.cancel() else noticeSerial = ++shownCount
            shownNotice = value
        }
    /** The row Show in Chat looks for, which the thread shows it looks for once that takes a moment. */
    var finding by mutableStateOf<Finding?>(null)
    /** The servers whose toast the user closed while they can't be reached, until they are back. */
    private val dismissedOutages = mutableSetOf<String>()
    /** What a new worktree starts at, like `origin/main`, by `draftWorktreeKey`. */
    var worktreeStarts by mutableStateOf(mapOf<String, String>())
        private set
    var panel by mutableStateOf<PanelPage?>(null)
        private set
    /** What a server refused while the panel was adding a project. */
    var panelNotice by mutableStateOf<String?>(null)
    /** Whether GitHub can be used on each server, as last heard. */
    var github by mutableStateOf(mapOf<String, GitHubState>())
        private set
    /** The GitHub repositories each server last listed, and why one couldn't. */
    var repos by mutableStateOf(mapOf<String, List<Repo>>())
        private set
    var repoErrors by mutableStateOf(mapOf<String, String>())
        private set
    /** The servers that are listing their repositories now. */
    var listingRepos by mutableStateOf(setOf<String>())
        private set
    /** The accounts a limit reset is being used of, by their resets' target. */
    var usingResets by mutableStateOf(setOf<LimitResets.Target>())
        private set
    private val reposListed = HashMap<String, Double>()
    var addingProject by mutableStateOf<AddingProject?>(null)
        private set
    /** The folder a new project would have had, which the panel offers to open, add or go around. */
    var projectTaken by mutableStateOf<ProjectTaken?>(null)
    /** Counts up when a project has been made or cloned. */
    var projectsAdded by mutableIntStateOf(0)
        private set
    /** The project just made or cloned, and what to do with it once the server has told about it. */
    private var awaitedProject: Pair<String, (Project) -> Unit>? = null
    /** The folder just added as a project, which the next thread starts in once the server has told about it. */
    private var awaitedFolder: Pair<String, String>? = null
    /** Counts up when the composer should take the keyboard back. */
    var composerFocus by mutableIntStateOf(0)
        private set
    /** Counts up when the composer should take the keyboard and show the screen's, as a press on it does. */
    var composerPress by mutableIntStateOf(0)
        private set

    fun focusComposer() {
        composerPress += 1
    }

    /**
     * Gives the composer back the keyboard the panel had, unless the panel stays over it: keys then go nowhere rather
     * than to a composer out of sight.
     */
    fun focusComposerBesidePanel() {
        if (rightPanel.isOpen && (Platform.panelCoversThread || rightPanel.isMaximized)) return
        focusComposer()
    }

    /** Has the composer that answers the tool call take the keyboard: the shown side chat's, or the thread's. */
    fun focusComposer(answering: Approval) {
        if (sideChats.owns(answering)) sideChats.focus() else focusComposer()
    }

    fun focusComposer(scope: ComposerScope) {
        if (scope is ComposerScope.SideChat) sideChats.focus(scope.threadID) else focusComposer()
    }

    /** The composer whose thread the thread's settings sheet changes. */
    var threadSettingsScope by mutableStateOf<ComposerScope>(ComposerScope.Main)
        private set

    fun openThreadSettings(scope: ComposerScope = ComposerScope.Main) {
        threadSettingsScope = scope
        showsThreadSettings = true
    }
    /** The composer the skill menu was last asked for, the only one that shows it. */
    var skillMenuScope by mutableStateOf<ComposerScope>(ComposerScope.Main)
    /** The skills that fit the word being typed in the composer, and the one lit. */
    var skillMenu by mutableStateOf<SkillMenu?>(null)
    var skillHighlight by mutableIntStateOf(0)
    /** The skill the composer's text puts in place of the word typed, once. */
    var skillPick by mutableStateOf<SkillPick?>(null)
    var skillMenusAsked = 0
    /** The menu of the word last typed is asked for and hasn't come. */
    var skillMenuAsking = false
    /** What a Return or Tab pressed before the menu came does once it has, with no skill to pick. */
    var skillPickWaiting: (() -> Unit)? = null
    /** The word whose menu was put away, which stays away until another is typed. */
    var skillMenuDismissed: String? = null
    /** The text before the cursor the menu was last asked for, while it may be open. */
    var skillMenuTyped: String? = null
    /** Who answers what the open group chat's composer holds, when a skill it names changes that. */
    var composerAnswering by mutableStateOf<GroupAnswering?>(null)
    /** Counts up when a thread or a draft is brought to the front, which puts away a sidebar that lies over it. */
    var threadsShown by mutableIntStateOf(0)
        private set

    // Notifications
    /** This device's notification settings, as the core keeps them. */
    var notificationSettings by mutableStateOf(Pushes.settings)
        private set
    /** The push token the core was given, this launch. */
    private var pushSent: String? = null
    /** The first launch signed in asks the system to let the client notify, unless a script signs it in. */
    var asksForNotifications = false
        private set

    // What the servers hold
    /** The account's servers, which threads start and go on on. */
    var servers by mutableStateOf(emptyList<Server>())
        private set
    /** The servers removed from the account, whose threads stay to read from the copies. */
    var removedServers by mutableStateOf(emptyList<Server>())
        private set
    /** The server each removed server's bots are being restored to, by the removed server's id. */
    var restoringBots by mutableStateOf(emptyMap<String, String>())
        private set
    /** Each server's last round trip in milliseconds, apart from `servers`: it changes every few seconds, and only the servers' lines show it. */
    var roundTrips by mutableStateOf(emptyMap<String, Int>())
        private set
    /** The account's S3 bucket, which every server backs up to and syncs through. */
    var backup by mutableStateOf(Backup())
    /** The settings every server has on, those linked later too. */
    var allServers by mutableStateOf(AllServers())
        private set
    /** Which servers' agents command which, where the servers sit on the links canvas, and what is done over each link. */
    var serverLinks by mutableStateOf(ServerLinks())
        private set
    /** The accounts whose sign-in stopped working, on the servers and the gateway. */
    var signIns by mutableStateOf(listOf<NeededSignIn>())
        private set
    /** The thread whose sheet that moves it to another server is open, and the server picked in it. */
    var movingThread by mutableStateOf<MoveChoice?>(null)
    /** The thread a move went on as, opened once the client has it. */
    private var awaitedMove: String? = null
    /** The approvals with a card whose answer waits for the auth server and the servers, by their ids. */
    var answeringCards by mutableStateOf(setOf<String>())
        private set
    private val serverUpdates = mutableStateMapOf<String, ServerUpdate>()
    /** What each server's machine does, as its sheet last showed it. */
    val serverStats = mutableStateMapOf<String, ServerStats.Shown>()
    private var statsPlaceholders by mutableStateOf<ServerStats.Placeholders?>(null)
    /** The server whose sheet of what its machine does is open. */
    var statsServerID by mutableStateOf<String?>(null)
    /** The server group whose sheet a chip opened, by the mention that named it. */
    var chipServerGroup by mutableStateOf<ServerMention?>(null)
    /** The model whose sheet is open. */
    var mentionedModel by mutableStateOf<MentionedModel?>(null)
    /** The servers whose sheet is open. */
    private val watchedStats = mutableSetOf<String>()
    /** Every server's projects as the core sent them, the removed servers' too. */
    private var everyProject = emptyList<Project>()
    /** The folders the user added on the account's servers. "No project" of each server is in `noProjects`. */
    var projects by mutableStateOf(emptyList<Project>())
        private set
    /** The project of each of the account's servers that threads start in without one. */
    var noProjects by mutableStateOf(emptyList<Project>())
        private set
    /** The projects of the account's servers and their "No project"s, by the key their copies share. */
    private val projectsByKey by derivedStateOf { (projects + noProjects).groupBy { it.key } }
    /** The projects of the removed servers, which their threads are listed under. */
    var removedProjects by mutableStateOf(emptyList<Project>())
        private set
    val projectsByID: Map<String, Project>
        get() = (projects + noProjects + removedProjects).reversed().associateBy { it.id }
    /** The threads the sidebar lists, by id. */
    var threads by mutableStateOf(mapOf<String, ThreadInfo>())
        private set
    /** The threads agents started, kept apart: they change many times a second while their agents work, and a view that looks up a listed thread doesn't hear of them. */
    var startedThreads by mutableStateOf(mapOf<String, ThreadInfo>())
        private set

    /** Every server's bots, by id. */
    var bots by mutableStateOf(mapOf<String, BotInfo>())
        internal set
    /** The bot of each bot's chat, by the chat's id. */
    internal var botIDsByChat: Map<String, String> = emptyMap()
    /** The bots as the sidebar lists them: the awake ones among the active threads, the ones that work among the working ones, and the sleeping ones on a shelf of their own. */
    var activeBots by mutableStateOf(emptyList<BotInfo>())
        internal set
    var workingBots by mutableStateOf(emptyList<BotInfo>())
        internal set
    var sleepingBots by mutableStateOf(emptyList<BotInfo>())
        internal set
    /** The open bot, kept apart from `bots` so that what shows it changes with it alone. */
    var selectedBot by mutableStateOf<BotInfo?>(null)
        private set
    /** The faces the New Bot sheet offers, once the core has drawn them. */
    var botFaces by mutableStateOf(mapOf<BotShape, FaceDrawing>())
    /** The bot being made, in the New Bot sheet. */
    var newBot by mutableStateOf<NewBot?>(null)
    /** The bot whose settings are open. */
    var editingBotID by mutableStateOf<String?>(null)
    /** The bot whose routine form is open. */
    var routineBotID by mutableStateOf<String?>(null)
    /** The routine that form changes; none when it makes a new one. */
    var editingRoutineID by mutableStateOf<String?>(null)
    /** The bot that waits for the user to say it may be deleted. */
    var deletingBot by mutableStateOf<BotInfo?>(null)
    /** The bot's page that is open, over its chat. */
    var openPage by mutableStateOf<OpenPage?>(null)
    /** The page each bot's chat was left on, by bot, which it opens on again. */
    internal val leftPages = mutableMapOf<String, String>()
    /** Every server's group chats, by id, listed beside the bots. */
    var groups by mutableStateOf(mapOf<String, GroupInfo>())
        internal set
    internal var groupIDsByChat: Map<String, String> = emptyMap()
    var activeGroups by mutableStateOf(emptyList<GroupInfo>())
        internal set
    var workingGroups by mutableStateOf(emptyList<GroupInfo>())
        internal set
    var sleepingGroups by mutableStateOf(emptyList<GroupInfo>())
        internal set
    /** The open group chat. */
    var selectedGroup by mutableStateOf<GroupInfo?>(null)
        private set
    /** The group chat being made, in the New Group Chat sheet. */
    var newGroup by mutableStateOf<NewGroup?>(null)
    /** The group chat whose settings are open. */
    var editingGroupID by mutableStateOf<String?>(null)
    /** The group chat that waits for the user to say it may be deleted. */
    var deletingGroup by mutableStateOf<GroupInfo?>(null)
    /** The bot a chip that @mentions it shows, in a sheet of its own. */
    var chipBotID by mutableStateOf<String?>(null)

    /** The thread whose details its menu's Details opened. */
    var detailsThreadID by mutableStateOf<String?>(null)

    /** The group chat whose details its menu's Details opened. */
    var detailsGroupID by mutableStateOf<String?>(null)

    /** A thread by its id, a listed one, one an agent started, a bot's chat or a group chat's. */
    fun anyThread(id: String): ThreadInfo? =
        threads[id] ?: startedThreads[id] ?: botIDsByChat[id]?.let { bots[it]?.chat } ?: groupIDsByChat[id]?.let { groups[it]?.chat }

    /** The agents the thread's agent has started: the open thread's as they come, another's as it showed them last, and the open one's too until they come again. `agents` is read first, as the only one observed, so that a list shown for another thread is drawn again once it opens. */
    fun agentsOf(threadID: String): List<AgentInfo> {
        val current = agents
        return if (threadID == transcript.threadID && current.isNotEmpty()) current else lastAgents[threadID] ?: emptyList()
    }

    private val everyThread: Map<String, ThreadInfo> get() = startedThreads + threads
    /** The threads as the sidebar lists them, kept in order as they change so that it never sorts them. */
    var activeThreads by mutableStateOf(emptyList<ThreadInfo>())
        private set
    var workingThreads by mutableStateOf(emptyList<ThreadInfo>())
        private set
    var snoozedThreads by mutableStateOf(emptyList<ThreadInfo>())
        private set
    var archivedThreads by mutableStateOf(emptyList<ThreadInfo>())
        private set
    /** The threads the sidebar lists above its shelves, in its order. */
    val listedThreads: List<ThreadInfo> get() = activeThreads + workingThreads
    val allThreads: List<ThreadInfo> get() = activeThreads + workingThreads + snoozedThreads + archivedThreads

    // The open thread
    /** The open thread and the one whose agent started it, kept apart from `threads` so that what shows them changes with them alone, not with every thread. */
    var selectedThread by mutableStateOf<ThreadInfo?>(null)
        private set
    var parentThread by mutableStateOf<ThreadInfo?>(null)
        private set

    /** Always a draft or a thread; `loadPreferences` opens the first draft. */
    private var selectionState by mutableStateOf<Selection>(Selection.Draft(""))
    var selection: Selection
        get() = selectionState
        private set(value) {
            if (value != selectionState) dictation.left(ComposerScope.Main)
            selectionState = value
            keepSelection()
            showSelectedThread()
            pageChanged()
        }
    var activity by mutableStateOf(Activity())
        private set
    /** How far the questions of each tool call that asks some are answered, by its id. */
    var questionAnswers by mutableStateOf<Map<String, QuestionAnswers>>(emptyMap())
    var transcriptIsEmpty by mutableStateOf(true)
        private set
    /** The open thread's rows take long to come, and nothing is shown in their place. */
    var transcriptIsLoading by mutableStateOf(false)
        private set
    /** The agents the open thread's agent has started, in the order it started them. */
    var agents by mutableStateOf(emptyList<AgentInfo>())
        private set
    /** The images and videos of the threads open, as far as their Media tabs have them loaded. */
    var threadMedia by mutableStateOf(mapOf<String, ThreadMedia>())
    /** The highlights of the threads open, once their Highlights tabs asked for them. */
    var threadHighlights by mutableStateOf(mapOf<String, ThreadHighlights>())
    /** The agents each thread showed last, for the list of a thread that isn't open or whose agents haven't come again yet. */
    private val lastAgents = mutableMapOf<String, List<AgentInfo>>()
    /** The drafts whose first message is on its way, until the client has the thread it started. */
    var sendingDrafts by mutableStateOf(mapOf<String, SendingDraft>())
        private set
    /** The messages on their way to their servers, as the core's outbox keeps them. */
    var outbox by mutableStateOf(emptyList<OutgoingMessage>())
        private set
    /** The agent shown at work since a message was sent to it, until its server says how it is. */
    private var startedBySending: Activity? = null

    /** The threads whose message was begun while a turn ran, which sending it doesn't leave. */
    internal var followUps = emptySet<String>()
        private set
    /** The errors of the outbox's messages already shown, by message and error. */
    private val alertedOutbox = mutableSetOf<String>()
    /** The threads drafts started under another id than theirs, with their drafts. */
    private val awaitedThreads = mutableMapOf<String, String>()
    var errorMessage by mutableStateOf<String?>(null)

    /** The stop that waits for the user to say it may end the agents a thread started. */
    var stopping by mutableStateOf<StopQuestion?>(null)

    /** The goal that waits for the user to say it may be cleared. */
    var clearingGoal by mutableStateOf<ClearGoalQuestion?>(null)

    /** The command a program asks to run, which waits for the user to allow it. */
    var uiConfirm by mutableStateOf<UiConfirm?>(null)

    /** What deleting a thread takes with it. */
    fun deletionNote(thread: ThreadInfo?): String {
        val inWorktree = thread?.let { project(it.projectID)?.seen(it)?.worktree != null } ?: false
        return if (inWorktree) "Its worktree and the uncommitted changes there are deleted too. Its branch stays."
        else "The files the agent changed stay as they are."
    }

    fun alert(error: CoreError) {
        errorMessage = error.message
    }

    fun alert(result: Result<*>) {
        result.coreError?.let(::alert)
    }

    /** The error's first sentence as the alert's title, and the rest below it. */
    val errorAlert: Pair<String, String>
        get() {
            val message = errorMessage ?: ""
            val sentences = message.split(". ", limit = 2)
            val first = sentences.firstOrNull()
            if (first == null || first.length > 60 || first.contains('\n')) return "Something went wrong" to message
            val title = first.removeSuffix(".")
            return title to (if (sentences.size > 1) sentences[1] else "")
        }

    var threadDrafts by mutableStateOf(emptyList<ThreadDraft>())
        private set
    /** What the open draft said when it was opened, if it said anything. Its row in the sidebar shows this, so the sidebar doesn't change while the draft is being written. */
    private var openedDraftPreviewState by mutableStateOf<String?>(null)
    private var openedDraftPreview: String?
        get() = openedDraftPreviewState
        set(value) {
            openedDraftPreviewState = value
            Preferences.set("openedDraftPreview", value)
        }
    var undo by mutableStateOf<UndoNotice?>(null)
        private set
    /** The thread the sidebar brings into sight, opening its shelf if it is on one: the one its pull request's end last archived, the one opened from the search, or the one just started. It stays until another is opened. */
    var revealedThreadID by mutableStateOf<String?>(null)
    /** The row the keys last opened, which the sidebar keeps in sight until another is opened. */
    var steppedTo by mutableStateOf<Selection?>(null)
    /** Unknown until Settings asks for it. */
    var mediaStorage by mutableStateOf<MediaStorage?>(null)
        private set
    /** The core's log, `client.log` in the data folder. */
    var logFile: File? = null
        private set
    private var drafts by mutableStateOf(mapOf<String, String>())
    /** A draft's text with its chips, read before it was written, so that the composer shows them at once. */
    var chippedDraft: Pair<String, List<SkillSpan>>? = null
    /** The main composer's text and the chips it shows, which the message sent from it shows at once. */
    var shownChips: Pair<String, List<SkillSpan>>? = null
    private var attachmentsByKey by mutableStateOf(mapOf<String, List<Attachment>>())
    /** The attachments whose marks their composers are yet to put in. */
    private var addedMarks by mutableStateOf(emptySet<String>())
    /** The images and videos the viewer has open over the window. */
    var viewing by mutableStateOf<Viewing?>(null)
        private set
    /** The viewer goes on among all of the thread's images and videos once the core says where the one it opened is among them. */
    /** Those of the thread around the one the viewer shows, when it was opened from the thread. */
    private var viewerMedia: ThreadMedia? = null
    /** An HtmlView's page open over the window. */
    var expandedPage by mutableStateOf<ExpandedPage?>(null)
        private set
    /** How much of each image, video or file an agent sent has arrived, by its media id. */
    val mediaProgress = mutableStateMapOf<String, Double>()

    /** Counts up when the folder the open thread works in may have changed: a turn ended there, or git did something. */
    var workspaceVersion by mutableIntStateOf(0)
        private set
    /** The keyboard shortcuts, as the core read them from `keybindings.json` and the defaults. */
    var shortcuts by mutableStateOf(Shortcuts())
        private set

    /** Shows the commands' keys only while a keyboard is connected to press them. */
    fun keyboardConnected(connected: Boolean) {
        shortcuts = shortcuts.copy(shown = connected)
    }
    /** The keys that open the sidebar's first threads are held, so their rows show them. */
    var showsJumpHints by mutableStateOf(false)
    /** What the sidebar's threads are searched for. Their messages are searched on the servers. */
    private var threadSearchState by mutableStateOf("")
    var threadSearch: String
        get() = threadSearchState
        set(value) {
            if (value == threadSearchState) return
            threadSearchState = value
            core.send("search_threads", json("query" to value))
        }
    var messageSearch by mutableStateOf(MessageSearch())
        private set
    /** The open command panel, told what the core ranks for it. */
    var panelRanked: ((PanelRanking) -> Unit)? = null
    /** The same panel, told what came for the question asked in it. */
    var panelAnswered: ((PanelAnswer) -> Unit)? = null

    val updater = AppUpdater()
    val rightPanel = RightPanel()
    /** Each bot's memory tab as it was left. */
    val botMemories = mutableMapOf<String, BotMemory>()
    /** The servers' screens the views show. */
    val screen = ScreenModel()
    val terminals = TerminalModel()
    val dictation = DictationModel()
    /** The pages behind and ahead of this one, for Go Back and Go Forward. */
    val history = PageHistory()
    val linear = Linear()
    val ricrac = Ricrac()
    val gateway = Gateway()
    val core = CoreBridge()
    val preferences = AccountPreferences(core) { alert(it) }
    val transcript = TranscriptModel()
    val find = FindState()
    /** The code view whose code or find card has the keys, which a keyboard's find shortcut finds in instead of the thread. */
    var codeFindWithKeys: CodeFind? = null
    /** Asks the sidebar's search field to take the keys with what it has selected. */
    var searchFocusRequests by mutableIntStateOf(0)
    /** What the agent did that the right panel shows. */
    val agentTranscript = TranscriptModel()
    val sideChats = SideChats()
    val forks = Forks(this)
    private var signInSession: SignInSession? = null
    private val lifecycle = Lifecycle()
    val engagement = Engagement()
    private val main = Handler(Looper.getMainLooper())
    private val toastCountdown = Countdown(main)
    private val noticeCountdown = Countdown(main)
    /** What holds the toasts up: a finger dragging one. */
    private val toastHolds = mutableSetOf<String>()
    private var undoTimer: Runnable? = null
    private var undoHeld = false
    /** Something was typed since the offer to undo came, so Ctrl+Z is the text's again. */
    private var typedSinceUndo = false
    private var undoEndsAt = Long.MAX_VALUE
    /** The servers of the threads deleted here that their servers haven't deleted yet: hidden while the offer to undo it lasts, and until their servers are connected after it. */
    private var deletions: Map<String, String> = emptyMap()
        set(value) {
            field = value
            Preferences.set("deletions", value)
        }
    /** The deleted threads as their servers last had them, to bring back on undo. */
    private val deletedThreads = mutableMapOf<String, ThreadInfo>()
    /** The servers of the bots and the group chats deleted here, hidden as the threads are. */
    internal var botDeletions: Map<String, String> = emptyMap()
        set(value) {
            field = value
            Preferences.set("botDeletions", value)
        }
    internal var groupDeletions: Map<String, String> = emptyMap()
        set(value) {
            field = value
            Preferences.set("groupDeletions", value)
        }
    /** The deleted bots and group chats as their servers last had them, to bring back on undo. */
    internal val deletedBots = mutableMapOf<String, BotInfo>()
    internal val deletedGroups = mutableMapOf<String, GroupInfo>()
    private val sendingDeletions = mutableSetOf<String>()
    private var openThreadID: String? = null
    /** The thread that was open when the client was last closed, until it has been opened again. */
    private var lastSelection: String? = null
        set(value) {
            field = value
            keepSelection()
        }
    /** What the app opens again at the next launch: the thread it waits to open, or what it shows. */
    val keptSelection: String get() = lastSelection ?: draftKey
    /** `lastSelection` was asked for from outside, by a widget or a notification, so it opens over any draft. */
    private var selectionAsked = false
    /** The thread whose composer takes the keyboard once it shows, as a bot's chat over the home screen asks. */
    var composeAsked by mutableStateOf<String?>(null)
    /** Whether what the client opens on can show whole: the account's copy is read, and the thread it opens with its messages. */
    val opensWhole: Boolean get() = ready && !selectionAsked && (selectedThread == null || !transcriptIsEmpty)
    /** The draft whose server wasn't known yet when it was given its server's last choices. */
    private var draftAwaitingServer: String? = null
    private var addServerCount = 0

    init {
        loadPreferences()
        rightPanel.store = this
        screen.store = this
        terminals.store = this
        dictation.store = this
        sideChats.store = this
        linear.store = this
        ricrac.store = this
        gateway.store = this
        updater.onFound = { asked ->
            tellServersOfRelease()
            showServerUpdates(asked)
        }
        AppUpdater.shared = updater
        SkillChip.threadIcon = ::threadIcon
    }

    /** Tells the core whether the device shows a 12-hour clock, for the times it writes. */
    fun sendClock() = core.send("set_clock", mapOf("hour12" to !android.text.format.DateFormat.is24HourFormat(context)))

    /** The icon of a thread's chip: its project's, or a thread's for one the client doesn't know. */
    private fun threadIcon(id: String): SkillChip.ThreadIcon {
        val thread = anyThread(id) ?: return SkillChip.ThreadIcon(Symbol.MessageSquare)
        val project = project(thread.projectID)
        return SkillChip.ThreadIcon(project.menuSymbol, project?.iconPath)
    }

    // Starting

    /** Starts the core. `environment` is what the dev scripts launch the client with, as the Apple clients read their environment. */
    fun start(environment: Map<String, String>) {
        core.decode = ::decode
        val dataDir = environment["MOTILE_DATA_DIR"] ?: dataFolder().path
        logFile = File(dataDir, "client.log")
        val authURL = environment["MOTILE_AUTH_URL"] ?: BuildConfig.AUTH_URL
        val config = buildMap<String, Any?> {
            put("data_dir", dataDir)
            put("auth_url", authURL)
            put("device_name", Platform.deviceName)
            put("platform", Platform.name)
            put("client", Platform.client)
            put("local_only", environment["MOTILE_LOCAL"] == "1")
            environment["MOTILE_SERVER_ADDR"]?.let { put("direct_addr", it) }
            // `key=address,…`: each device at an address of its own, as the dev stack's gateway is.
            environment["MOTILE_SERVER_ADDRS"]?.let { addresses ->
                put("direct_addrs", addresses.split(",").mapNotNull { pair -> pair.split("=", limit = 2).takeIf { it.size == 2 }?.let { it[0] to it[1] } }.toMap())
            }
            // A phone has less room for the images and videos it keeps than a Mac.
            put("media_limit", 500_000_000)
        }
        if (core.start(context, jsonOf(config) as JSON)) {
            preferences.seed()
        } else {
            errorMessage = "Motile couldn't start. Its data folder may not be writable."
        }
        Pushes.keepDataDir(dataDir)
        asksForNotifications = environment["MOTILE_DEMO_SIGN_IN"] == null
        AlertNotifications.createChannels(context)
        registerForPushes()
        environment["MOTILE_RELEASES_URL"]?.let { updater.releases = it }
        dictation.standIn(environment["MOTILE_DICTATION_INPUT"])
        dictation.readGoogleStatus()
        if (environment["MOTILE_DEMO"] != "1") updater.start()
        lifecycle.start(context, this)
        screen.start()
        engagement.start(this)
    }

    /** The client is in front again. */
    fun becameActive() {
        markOpenThreadSeen()
        sideChats.threadsChanged()
        syncPush()
        core.send("reload_keybindings")
        readGit(fetch = true)
        readWorktreeStart(fetch = true)
    }

    /** Where the core keeps the device's key, the copy of the threads and the fetched files. The key is this device's alone, so a backup never takes it. */
    private fun dataFolder(): File = File(context.noBackupFilesDir, "Motile").apply { mkdirs() }

    // Events

    /** Runs off the main thread: reads the event and returns what to do with it on the main thread. */
    internal fun decode(event: JSON): (() -> Unit)? {
        when (event.string("type")) {
            "keybindings" -> {
                val shortcuts = Shortcuts(event.obj("keybindings") ?: EmptyJSON)
                return {
                    val kept = shortcuts.copy(shown = this.shortcuts.shown)
                    if (this.shortcuts != kept) this.shortcuts = kept
                }
            }
            "thread_search" -> {
                val search = MessageSearch.of(event)
                return { if (messageSearch != search) messageSearch = search }
            }
            "panel" -> {
                val ranking = PanelRanking.of(event)
                return { panelRanked?.invoke(ranking) }
            }
            "panel_answer" -> {
                val answer = PanelAnswer(event)
                return { panelAnswered?.invoke(answer) }
            }
            "account" -> {
                val account = Account(event.obj("account") ?: EmptyJSON)
                return { apply(account) }
            }
            "outbox" -> {
                val messages = event.objects("messages").map(::OutgoingMessage)
                return { applyOutbox(messages) }
            }
            "sent" -> {
                val threadID = event.string("thread_id")
                val draftID = event.optionalString("draft_id")
                return { messageSent(threadID, draftID) }
            }
            "unsent" -> {
                val message = OutgoingMessage(event.obj("message") ?: EmptyJSON)
                val error = event.string("error")
                return { messageUnsent(message, error) }
            }
            "restored" -> return {
                ready = true
                ensureDraftProject()
                keepWidgetBots()
            }
            "servers" -> {
                val objects = event.objects("servers")
                val servers = objects.map { Server(it) }
                val roundTrips = objects.mapNotNull { server -> server.optionalInt("rtt_ms")?.let { server.string("id") to it } }.toMap()
                return {
                    if (this.roundTrips != roundTrips) this.roundTrips = roundTrips
                    apply(servers)
                }
            }
            "server_path" -> {
                val serverID = event.string("server_id")
                val path = event.optionalString("path")
                val roundTrip = event.optionalInt("rtt_ms")
                return { applyPath(path, roundTrip, serverID) }
            }
            "preferences" -> {
                val values = event.obj("preferences") ?: EmptyJSON
                return { applyPreferences(values) }
            }
            "backup" -> {
                val backup = Backup(event.obj("backup") ?: EmptyJSON)
                return { this.backup = backup }
            }
            "all_servers" -> {
                val allServers = AllServers(event.obj("all_servers") ?: EmptyJSON)
                return { this.allServers = allServers }
            }
            "server_links" -> {
                val links = ServerLinks.of(event.obj("links") ?: EmptyJSON)
                return { if (serverLinks != links) serverLinks = links }
            }
            "sign_ins" -> {
                val signIns = event.objects("sign_ins").map { NeededSignIn(it) }
                return { this.signIns = signIns }
            }
            "threads" -> {
                val serverID = event.string("server_id")
                val threads = event.objects("threads").map { ThreadInfo(it) }
                return { applyThreads(threads, serverID) }
            }
            "threads_changed" -> {
                val serverID = event.string("server_id")
                val gone = event.strings("gone")
                val changed = event.objects("threads").map { ThreadInfo(it) }
                return { applyChanged(changed, gone, serverID) }
            }
            "thread_upsert" -> {
                val thread = ThreadInfo(event.obj("thread") ?: EmptyJSON)
                return { upsert(thread) }
            }
            "thread_deleted" -> {
                val threadID = event.string("thread_id")
                return { removeThread(threadID) }
            }
            "bots" -> {
                val serverID = event.string("server_id")
                val bots = event.objects("bots").map(BotInfo::of)
                return { applyBots(bots, serverID) }
            }
            "bot_upsert" -> {
                val bot = BotInfo.of(event.obj("bot") ?: EmptyJSON)
                return { upsertBot(bot) }
            }
            "bot_deleted" -> {
                val botID = event.string("bot_id")
                return { removeBot(botID) }
            }
            "groups" -> {
                val serverID = event.string("server_id")
                val groups = event.objects("groups").map(GroupInfo::of)
                return { applyGroups(groups, serverID) }
            }
            "group_upsert" -> {
                val group = GroupInfo.of(event.obj("group") ?: EmptyJSON)
                return { upsertGroup(group) }
            }
            "group_deleted" -> {
                val groupID = event.string("group_id")
                return { removeGroup(groupID) }
            }
            "page" -> return takePage(event)
            "page_gone" -> {
                val (botID, slug, message) = Triple(event.string("bot_id"), event.string("slug"), event.string("message"))
                return { pageGone(botID, slug, message) }
            }
            "projects" -> {
                val serverID = event.string("server_id")
                val projects = event.objects("projects").map { Project(it, serverID) }
                return { applyProjects(projects, serverID) }
            }
            "skills_changed" -> {
                val serverID = event.string("server_id")
                val projectID = event.string("project_id")
                return { skillsChanged(serverID, projectID) }
            }
            "server_stats" -> {
                val serverID = event.string("server_id")
                val shown = ServerStats.shown(event)
                return {
                    if (serverID in watchedStats && serverStats[serverID] != shown) serverStats[serverID] = shown
                }
            }
            "screen" -> {
                val shown = ScreenShown.of(event.obj("screen") ?: EmptyJSON)
                return { screen.received(shown) }
            }
            "screen_clipboard" -> {
                val serverID = event.string("screen_id")
                val text = event.string("text")
                return { screen.copied(serverID, text) }
            }
            "terminal" -> {
                val terminal = TerminalEvent.of(event.obj("terminal") ?: EmptyJSON)
                return { terminals.received(terminal) }
            }
            "voice_settings" -> {
                val settings = VoiceSettings.of(event)
                return { dictation.received(settings) }
            }
            "voice_models" -> {
                val models = VoiceModels.of(event)
                return { dictation.received(models) }
            }
            "voice_providers" -> {
                val providers = event.objects("providers").map(VoiceProvider::of)
                val server = event.string("server")
                return { dictation.received(providers, server) }
            }
            "voice_project_words" -> {
                val words = event.objects("words").map(VoiceWord::of)
                val server = event.string("server")
                val project = event.string("project")
                return { dictation.received(words, server, project) }
            }
            "voice_phase" -> {
                val session = event["session"]?.toString() ?: return null
                if (event.string("phase") != "cleaning_up") return null
                return { dictation.receivedCleaning(session) }
            }
            "voice_text" -> {
                val session = event["session"]?.toString() ?: return null
                val text = event.string("text")
                return { dictation.received(text, session) }
            }
            "stats_placeholders" -> {
                val placeholders = ServerStats.Placeholders(event)
                return { statsPlaceholders = placeholders }
            }
            "server_update" -> {
                val serverID = event.string("server_id")
                val received = event.double("received")
                val total = event.optionalDouble("total")
                val waiting = event.bool("waiting")
                return {
                    val update = serverUpdates[serverID]
                    if (update != null) {
                        serverUpdates[serverID] = if (waiting) update.copy(waiting = true)
                        else update.copy(fraction = total?.takeIf { it > 0 }?.let { received / it })
                    }
                }
            }
            "git_progress" -> {
                val projectID = event.string("project_id")
                val threadID = event.optionalString("thread_id")
                val stage = GitStage.of(event.string("stage"))
                return {
                    project(projectID)?.let { project ->
                        val checkoutID = (threadID?.let { anyThread(it) }?.let { project.seen(it) } ?: project).checkoutID
                        if (gitStages[checkoutID] != null) gitStages = gitStages + (checkoutID to stage)
                    }
                }
            }
            "upload_progress" -> {
                val key = event.string("key")
                val sent = event.double("sent")
                val size = event.double("size")
                if (size <= 0) return null
                return {
                    changeAttachment(key) { attachment ->
                        if (attachment.state is Attachment.State.Uploading) attachment.copy(state = Attachment.State.Uploading(sent / size)) else attachment
                    }
                }
            }
            "media_progress" -> {
                val id = event.string("id")
                val received = event.double("received")
                val size = event.double("size")
                if (size <= 0) return null
                return { mediaProgress[id] = received / size }
            }
            "found" -> return takeFound(event)
            "reveal" -> return takeReveal(event)
            "thread_media" -> return takeThreadMedia(event)
            "thread_highlights" -> return takeThreadHighlights(event)
            "rows" -> {
                val threadID = event.string("thread_id")
                if (!ShownThreads.contains(threadID)) return null
                val reset = event.bool("reset")
                val start = event.int("start")
                val remove = event.int("remove")
                val rows = event.objects("rows").mapNotNull(RowModel::parse)
                val earlier = event.bool("earlier")
                val at = TranscriptPlace.of(event.obj("at"))
                val timeAfter = event.optionalDouble("time_after")
                val loading = event.bool("loading")
                return {
                    if (sideChats.transcript.threadID == threadID) sideChats.transcript.apply(reset, start, remove, rows, earlier, at)
                    if (transcript.threadID == threadID) {
                        transcript.apply(reset, start, remove, rows, earlier, at, timeAfter, loading)
                        if (outbox.isNotEmpty()) showOutboxPending()
                        showWhatLoaded()
                        val turns = transcript.turns
                        if (rightPanel.turns != turns) rightPanel.turns = turns
                    }
                }
            }
            "agents" -> {
                val threadID = event.string("thread_id")
                val agents = event.objects("agents").map(::AgentInfo)
                return {
                    if (transcript.threadID == threadID) {
                        lastAgents[threadID] = agents
                        if (this.agents != agents) this.agents = agents
                        rightPanel.agentsChanged()
                    }
                }
            }
            "agent_rows" -> {
                val threadID = event.string("thread_id")
                if (!ShownThreads.contains(threadID)) return null
                val agentID = event.string("agent_id")
                val reset = event.bool("reset")
                val start = event.int("start")
                val remove = event.int("remove")
                val rows = event.objects("rows").mapNotNull(RowModel::parse)
                val at = TranscriptPlace.of(event.obj("at"))
                return {
                    if (transcript.threadID == threadID && rightPanel.shownAgent == agentID) {
                        agentTranscript.apply(reset, start, remove, rows, earlier = false, at = at)
                    }
                }
            }
            "code_spans" -> {
                val request = event.long("id")
                val lines = event.intLists("lines")
                val file = event.int("file")
                return { rightPanel.colour(request, file, lines) }
            }
            "spans" -> {
                val threadID = event.string("thread_id")
                val rowID = event.string("row_id")
                val spans = event.ints("spans")
                return {
                    if (sideChats.transcript.threadID == threadID) sideChats.transcript.apply(spans, rowID)
                    if (transcript.threadID == threadID) {
                        transcript.apply(spans, rowID)
                        agentTranscript.apply(spans, rowID)
                    }
                }
            }
            "ui_patch" -> {
                val threadID = event.string("thread_id")
                val rowID = event.string("row_id")
                val ops = event.objects("ops")
                return {
                    openPage?.transcript?.takeIf { it.threadID == threadID }?.patchUi(rowID, ops)
                    if (sideChats.transcript.threadID == threadID) sideChats.transcript.patchUi(rowID, ops)
                    if (transcript.threadID == threadID) {
                        transcript.patchUi(rowID, ops)
                        agentTranscript.patchUi(rowID, ops)
                    }
                }
            }
            "ui_confirm" -> {
                val asked = UiConfirm(event.string("thread_id"), event.string("row_id"), event.long("call_id"), event.string("command"))
                return { uiConfirm = asked }
            }
            "live" -> {
                val threadID = event.string("thread_id")
                val live = event.bool("live")
                return {
                    if (sideChats.transcript.threadID == threadID) sideChats.transcript.changeLive(live)
                    if (transcript.threadID == threadID) {
                        transcript.changeLive(live)
                        showWhatLoaded()
                        if (agentTranscript.threadID == threadID) agentTranscript.changeLive(live)
                    }
                }
            }
            "activity" -> {
                val threadID = event.string("thread_id")
                val activity = Activity.of(event.obj("activity") ?: EmptyJSON, event.objects("waiting"), event.obj("context"), event.bool("out_of_reach"))
                return {
                    if (sideChats.transcript.threadID == threadID) sideChats.transcript.changeActivity(activity)
                    if (transcript.threadID == threadID) {
                        if (this.activity.running && !activity.running) keepFollowUp(threadID)
                        if (this.activity != activity) this.activity = activity
                        transcript.changeActivity(activity)
                    }
                }
            }
            "thread_error" -> {
                val message = event.string("message")
                return { errorMessage = message }
            }
            "open_url" -> {
                val url = event.string("url")
                return { Platform.open(url) }
            }
            "copy" -> {
                val text = event.string("text")
                return { Platform.copy(text) }
            }
            "gateway" -> {
                val view = GatewayView.of(event.obj("gateway") ?: EmptyJSON)
                return { gateway.apply(view) }
            }
            "notifications" -> {
                val settings = NotificationSettings.of(event.obj("settings") ?: EmptyJSON)
                return { applyNotificationSettings(settings) }
            }
            "alert" -> {
                if (event.obj("shown")?.optionalBool("toast") != true) return null
                val alert = PushedAlert.of(event.obj("alert") ?: return null)
                val serverName = event.string("server_name")
                return { present(alert, serverName) }
            }
            "work" -> {
                val servers = event.objects("servers").map(ServerWork::of)
                Pushes.later { Pushes.work(context, servers) }
                return null
            }
            else -> return null
        }
    }

    /** Tells core what the user did to the node `node` of the program in the row. */
    fun sendUi(threadID: String, rowID: String, node: String, event: Map<String, Any?>) {
        core.send("ui", mapOf("thread_id" to threadID, "row_id" to rowID, "node" to node, "event" to event))
    }

    /** Lets the command a program asked to run go ahead. */
    fun allowUiConfirm(asked: UiConfirm) {
        uiConfirm = null
        answerUiConfirm(asked, true)
    }

    /** The question went away: unless it was to allow the command, which follows at once, the command is refused. */
    fun dismissUiConfirm() {
        val asked = uiConfirm ?: return
        uiConfirm = null
        main.post { if (!allowed.remove(asked)) answerUiConfirm(asked, false) }
    }

    private val allowed = mutableSetOf<UiConfirm>()

    private fun answerUiConfirm(asked: UiConfirm, allow: Boolean) {
        if (allow) allowed += asked
        core.send("ui_confirm", mapOf("thread_id" to asked.threadID, "row_id" to asked.rowID, "call_id" to asked.callID, "allow" to allow))
    }

    private fun apply(account: Account) {
        val wasSignedIn = this.account.signedIn
        this.account = account
        if (!account.signedIn) pushSent = null
        syncPush()
        if (wasSignedIn && !account.signedIn) {
            openEmptyDraft()
            enrollToken = null
            usage = UsageModel()
            Pushes.later { KeptWork.clear(context) }
        }
        if (!account.signedIn) keepWidgetBots()
    }

    /** How many times a server has connected: each may have what couldn't be fetched before. */
    var connections by mutableIntStateOf(0)
        private set

    private fun apply(all: List<Server>) {
        val composerWasConnected = composerServer?.state == Server.State.Connected
        val wereConnected = this.servers.filter { it.state == Server.State.Connected }.map { it.id }.toSet()
        val wereIncompatible = this.servers.filter { it.isIncompatible }.map { it.id }.toSet()
        val servers = all.filter { !it.removed }
        if (this.servers != servers) this.servers = servers
        val removed = all.filter { it.removed }
        if (removedServers != removed) removedServers = removed
        keepWidgetBots()
        for (server in servers) {
            if (server.state != Server.State.Connected || server.id in wereConnected) continue
            linear.read(server.id)
            ricrac.read(server.id)
            connections += 1
        }
        sendDeletions()
        if (!composerWasConnected && composerServer?.state == Server.State.Connected) {
            readGit(fetch = true)
            readWorktreeStart(fetch = true)
        }
        val known = all.map { it.id }.toSet()
        everyProject = everyProject.filter { it.serverID in known }
        sortProjects()
        if (everyThread.values.any { it.serverID !in known }) replaceThreads(everyThread.filterValues { it.serverID in known })
        // A server that is back with another version has finished updating.
        for (server in servers) {
            if (server.state != Server.State.Connected) continue
            val update = serverUpdates[server.id] ?: continue
            if (update.restarting && server.version != update.from) serverUpdates.remove(server.id)
        }
        showServerUpdates()
        showIncompatible(servers.filter { it.isIncompatible && it.id !in wereIncompatible })
        showOutages(servers)
        ensureDraftProject()
        // The server has arrived; the install command has done its job.
        if (showsAddServer && servers.size > addServerCount) showsAddServer = false
    }

    /**
     * Another way or time to a server. It goes the way of `servers` with nothing else changed, whose
     * pace what waits for a server follows: deletions to send, an outage another toast held back.
     */
    private fun applyPath(path: String?, roundTrip: Int?, serverID: String) {
        val all = servers + removedServers
        if (all.none { it.id == serverID }) return
        val roundTrips = if (roundTrip == null) roundTrips - serverID else roundTrips + (serverID to roundTrip)
        if (this.roundTrips != roundTrips) this.roundTrips = roundTrips
        apply(all.map { if (it.id == serverID && it.path != path) it.copy(path = path) else it })
    }

    /** Opens the sidebar's servers on one that can't connect until it or this client is updated, and looks for the client's update at once. */
    private fun showIncompatible(servers: List<Server>) {
        if (servers.isEmpty()) return
        Preferences.set("sidebar.serversExpanded", true)
        serversExpandedRequests += 1
        if (servers.any { it.state == Server.State.ClientOutdated }) updater.check()
    }

    /** Says a server can't be reached until it is back, unless the user closed it for this outage. A git toast that waits or failed stays. */
    private fun showOutages(servers: List<Server>) {
        for (server in servers) {
            if (server.state == Server.State.Connected) {
                dismissedOutages.remove(server.id)
                if (toast?.serverID == server.id) toast = null
                continue
            }
            val error = server.error ?: continue
            if (server.state != Server.State.Disconnected && server.state != Server.State.Refused && !server.isIncompatible) continue
            if (server.id in dismissedOutages) continue
            val current = toast
            if (current != null && current.serverID != server.id && (current.failed || current.pending)) continue
            val title = when (server.state) {
                Server.State.ClientOutdated -> "Update the app to reach ${server.shortName}"
                Server.State.ServerOutdated -> "Update ${server.shortName} to reach it"
                else -> "Couldn't reach ${server.shortName}"
            }
            if (current?.serverID == server.id && current.title == title && current.description == error) continue
            toast = Toast(serverID = server.id, title = title, description = error, failed = true)
        }
    }

    private fun applyThreads(new: List<ThreadInfo>, serverID: String) {
        val kept = everyThread.filterValues { it.serverID != serverID }.toMutableMap()
        for (thread in new) kept[thread.id] = thread
        for ((id, deletedOn) in deletions) {
            if (deletedOn == serverID) keepDeleted(id, kept.remove(id))
        }
        terminals.listed(new)
        replaceThreads(kept)
        threadsArrived()
    }

    /** Leaves the server's threads as `applyThreads` would with its whole list. */
    private fun applyChanged(changed: List<ThreadInfo>, gone: List<String>, serverID: String) {
        val left = gone.filter { ((anyThread(it) ?: deletedThreads[it])?.serverID ?: serverID) == serverID }
        val placed = left.associateWith<String, ThreadInfo?> { null } + changed.associateBy { it.id }
        terminals.listed(changed)
        if (placed.size > PLACED_ONE_BY_ONE) {
            val kept = everyThread.toMutableMap()
            for ((id, thread) in placed) {
                if (id in deletions) keepDeleted(id, thread) else if (thread == null) kept.remove(id) else kept[id] = thread
            }
            replaceThreads(kept)
        } else {
            for ((id, thread) in placed) placeThread(thread, id)
            showSelectedThread()
        }
        threadsArrived()
    }

    private fun threadsArrived() {
        openArrivedThreads()
        (selection as? Selection.Thread)?.let { if (anyThread(it.id) == null) openEmptyDraft() }
        markOpenThreadSeen()
        restoreSelection()
        sideChats.threadsChanged()
        forks.openOnceHere()
    }

    private fun upsert(thread: ThreadInfo) {
        val before = anyThread(thread.id)
        if (before == thread) return
        terminals.listed(listOf(thread))
        setThread(thread, thread.id)
        openArrivedThreads()
        markOpenThreadSeen()
        sideChats.threadsChanged()
        forks.openOnceHere()
        before ?: return
        if (!before.isArchived && thread.isArchived && before.pullRequest != thread.pullRequest) revealedThreadID = thread.id
        if (selection != Selection.Thread(thread.id)) return
        if (before.moving != null) thread.moved?.takeIf { it.to }?.let { goOnThere(thread, it) }
        if (before.turnEndedAt != thread.turnEndedAt || (before.running && !thread.running)) workspaceVersion += 1
    }

    /** A reply in the open thread has been seen once the client is in front. */
    internal fun markOpenThreadSeen() {
        val thread = selectedThread ?: return
        if (!Platform.isActive || !(thread.unread || thread.woke)) return
        core.send("mark_seen", json("thread_id" to thread.id))
    }

    private fun removeThread(id: String) {
        setThread(null, id)
        rightPanel.forget(id)
        rightPanel.dropSideChat(id)
        lastAgents.remove(id)
        if (selection == Selection.Thread(id)) openEmptyDraft()
    }

    private fun applyProjects(new: List<Project>, serverID: String) {
        val git = gitProject?.git
        everyProject = everyProject.filter { it.serverID != serverID } + new
        sortProjects()
        ensureDraftProject()
        openAwaitedProject()
        pickAwaitedFolder()
        // A server that has just started hasn't read the repository yet.
        gitProject?.let { if (it.serverID == serverID && it.git == null) readGit() }
        if (gitProject?.git != git) workspaceVersion += 1
    }

    /** Puts every project where it is listed: the account's servers' folders, their "No project", or the removed servers' projects. */
    private fun sortProjects() {
        val removed = removedServers.map { it.id }.toSet()
        val live = everyProject.filter { it.serverID !in removed }
        val updated = live.filter { !it.noProject }.sortedBy { it.createdAt }
        // Every row of the sidebar looks at the projects, so they only change when they did.
        if (updated != projects) projects = updated
        val order = servers.map { it.id }
        val none = live.filter { it.noProject }.sortedBy { order.indexOf(it.serverID).let { index -> if (index < 0) order.size else index } }
        if (none != noProjects) noProjects = none
        val gone = everyProject.filter { it.serverID in removed }
        if (gone != removedProjects) removedProjects = gone
    }

    // Lookups

    /** Whether working threads have a shelf of their own, or stay among the active ones. */
    val workingShelf: Boolean get() = preferences.bool(AccountPreferences.WORKING_SHELF, true)

    /** Whether a shelf is open, by its key, as the sidebar keeps it. The snoozed and the archived threads' are closed until the user opens them. */
    fun shelfExpanded(key: String): Boolean = Preferences.optionalBool(key) ?: (key != SNOOZED_EXPANDED_KEY && key != ARCHIVED_EXPANDED_KEY)

    fun changeWorkingShelf(on: Boolean) {
        preferences.set(AccountPreferences.WORKING_SHELF, on)
        replaceThreads(everyThread)
        setBots(bots)
        setGroups(groups)
    }

    /** After how many days of quiet a thread the user read is archived, 0 never. The core archives them. */
    val autoArchiveDays: Int get() = preferences.int(AccountPreferences.AUTO_ARCHIVE_DAYS) ?: 7

    fun changeAutoArchiveDays(days: Int) = preferences.set(AccountPreferences.AUTO_ARCHIVE_DAYS, days)

    /** Whether a finished turn ends with the files it changed, which the core follows. */
    val showsTurnChanges: Boolean get() = preferences.bool(AccountPreferences.TURN_CHANGES, true)

    fun changeShowsTurnChanges(on: Boolean) = preferences.set(AccountPreferences.TURN_CHANGES, on)

    /** Whether a message sent while the agent works steers the turn that runs instead of waiting for it. */
    val steers: Boolean get() = preferences.bool(AccountPreferences.STEERS, true)

    fun changeSteers(on: Boolean) = preferences.set(AccountPreferences.STEERS, on)

    private fun applyPreferences(values: Map<String, JsonElement>) {
        val shelf = workingShelf
        preferences.received(values)
        if (workingShelf == shelf) return
        replaceThreads(everyThread)
        setBots(bots)
        setGroups(groups)
    }

    /** The thread in the part of the sidebar it is listed in here: a working one among the active ones while working threads have no shelf. */
    private fun shelved(thread: ThreadInfo): ThreadInfo {
        if (thread.section != ThreadSection.Active && thread.section != ThreadSection.Working) return thread
        return thread.copy(section = if (workingShelf) thread.awakeSection else ThreadSection.Active)
    }

    /** The lists leave out the threads agents started, which their parents show. */
    private fun replaceThreads(all: Map<String, ThreadInfo>) {
        val new = all.mapValues { shelved(it.value) }
        threads = new.filterValues { it.inSidebar }
        startedThreads = new.filterValues { !it.inSidebar }
        val listed = threads.values.sortedWith(ThreadInfo.order)
        activeThreads = listed.filter { it.section == ThreadSection.Active }
        workingThreads = listed.filter { it.section == ThreadSection.Working }
        snoozedThreads = listed.filter { it.section == ThreadSection.Snoozed }
        archivedThreads = listed.filter { it.section == ThreadSection.Archived }
        showSelectedThread()
    }

    /** Changes one thread, and moves it in its list only when its place there changed. */
    private fun setThread(given: ThreadInfo?, id: String) {
        botOfChat(id)?.let { bot -> return given?.let { setBot(bot.copy(chat = it)) } ?: Unit }
        groupOfChat(id)?.let { group -> return given?.let { setGroup(group.copy(chat = it)) } ?: Unit }
        placeThread(given, id)
        showSelectedThread()
    }

    /** Puts the thread among the threads and in its list, or among the deleted ones. */
    private fun placeThread(given: ThreadInfo?, id: String) {
        if (id in deletions) return keepDeleted(id, given)
        val thread = given?.let(::shelved)
        val before = threads[id]
        if (thread != null && !thread.inSidebar) {
            startedThreads = startedThreads + (id to thread)
            if (before != null) threads = threads - id
        } else {
            threads = if (thread == null) threads - id else threads + (id to thread)
            if (id in startedThreads) startedThreads = startedThreads - id
        }
        relist(before, thread, ::changeList)
    }

    private fun changeList(section: ThreadSection, change: (MutableList<ThreadInfo>) -> Unit) {
        when (section) {
            ThreadSection.Active -> activeThreads = activeThreads.toMutableList().also(change)
            ThreadSection.Working -> workingThreads = workingThreads.toMutableList().also(change)
            ThreadSection.Snoozed -> snoozedThreads = snoozedThreads.toMutableList().also(change)
            ThreadSection.Archived -> archivedThreads = archivedThreads.toMutableList().also(change)
            ThreadSection.Sleeping -> Unit
        }
    }

    /** Keeps `selectedThread` and `parentThread` as the threads have them, assigned only when they change. */
    internal fun showSelectedThread() {
        val selected = (selection as? Selection.Thread)?.let { anyThread(it.id) }
        if (selectedThread != selected) selectedThread = selected
        val bot = botOfChat(selected?.id)
        if (selectedBot != bot) selectedBot = bot
        val group = groupOfChat(selected?.id)
        if (selectedGroup != group) selectedGroup = group
        openPage?.let { if (it.botID != bot?.id) leavePage(it) }
        if (openPage == null && bot != null) leftPages.remove(bot.id)?.takeIf { slug -> bot.pages.any { it.slug == slug } }?.let { openPage(it, bot) }
        val parent = selected?.parentID?.let { anyThread(it) }
        if (parentThread != parent) parentThread = parent
    }

    /** Opens the thread an agent the open thread's agent started works in, or the one whose agent started it. On a phone the panel it was opened from goes away. */
    fun openStartedThread(threadID: String) {
        if (anyThread(threadID) == null) return
        // The agents stay in view on the way between a thread and the agents it started, and where the panel covers the
        // thread, they are what it opens on there.
        val showsAgents = rightPanel.isOpen && rightPanel.tabs.active == PanelTab.Agents
        select(Selection.Thread(threadID))
        if (showsAgents) rightPanel.open(PanelTab.Agents)
        if (Platform.panelCoversThread) rightPanel.isOpen = false
    }

    /** Whether the thread can have side chats: it is one of the server's own that no agent started and no side chat itself, on a server that knows them. */
    fun canHaveSideChats(thread: ThreadInfo): Boolean {
        if (thread.parentID != null || isRemoved(thread.serverID)) return false
        return (server(thread.serverID)?.protocolVersion ?: 0) >= SideChats.PROTOCOL
    }

    /** The thread's side chats, the newest first. */
    fun sideChatsOf(threadID: String): List<ThreadInfo> =
        startedThreads.values.filter { it.sideChatOf == threadID }.sortedByDescending { it.createdAt }

    /** The thread's side chat for the strip over its composer: one that waits for the user, or else one that works, or else one that monitors, unless its tab shows. */
    fun sideChatToShow(thread: ThreadInfo): ThreadInfo? {
        val sideChats = sideChatsOf(thread.id).filter { sideChats.transcript.threadID != it.id }
        return sideChats.firstOrNull { it.needsApproval } ?: sideChats.firstOrNull { it.running } ?: sideChats.firstOrNull { it.monitoring }
    }

    /** Opens the side chat in its thread's panel, opening the thread first when another is open. */
    fun openSideChat(id: String) {
        val parent = anyThread(id)?.sideChatOf ?: return
        if (selection != Selection.Thread(parent)) select(Selection.Thread(parent))
        rightPanel.open(PanelTab.SideChat(id))
    }

    /** Opens the side chat in the thread's place, as a thread of its own. Its tab stays, to be there again on the way back to the thread. On a phone the panel it was opened from goes away. */
    fun openSideChatAsThread(id: String) {
        if (anyThread(id) == null) return
        select(Selection.Thread(id))
        if (Platform.panelCoversThread) rightPanel.isOpen = false
    }

    val selectedDraft: ThreadDraft?
        get() = (selection as? Selection.Draft)?.let { selected -> threadDrafts.firstOrNull { it.id == selected.id } }

    /** Every draft with something written in it, newest first. The open one is listed as it was when it was opened, and one being sent at once, until its thread takes its place, unless the working shelf lists it. */
    val listedDrafts: List<ListedDraft>
        get() = threadDrafts.reversed().mapNotNull { draft ->
            val sending = sendingDrafts[draft.id]
            if (sending != null) return@mapNotNull if (workingShelf) null else ListedDraft(draft, sending.preview, sending = true)
            val written = if (selection == Selection.Draft(draft.id)) openedDraftPreview else preview(draft)
            written?.let { ListedDraft(draft, it) }
        }

    /** The drafts being sent, newest first, which the working shelf lists until their threads take their place. */
    val startingDrafts: List<ListedDraft>
        get() {
            if (!workingShelf) return emptyList()
            return threadDrafts.reversed().mapNotNull { draft -> sendingDrafts[draft.id]?.let { ListedDraft(draft, it.preview, sending = true) } }
        }

    /** The shelf the thread, or the draft that starts it, is listed on. */
    fun shelf(id: String): ThreadSection? {
        anyThread(id)?.let { return it.section.takeIf { section -> section != ThreadSection.Active } }
        return if (startingDrafts.any { it.id == id }) ThreadSection.Working else null
    }

    /** The first line of what was written in a draft without its marks of the files attached, or how many are. Nothing for a draft that is still empty. */
    private fun preview(draft: ThreadDraft): String? = preview(drafts[draft.id] ?: "", attachmentNames(draft.id))

    fun isSending(draft: ThreadDraft): Boolean = sendingDrafts[draft.id] != null

    fun project(id: String?): Project? = id?.let { projectsByID[it] }

    /** The projects, the one a thread was last started in first. A project without threads counts from when it was added. */
    val recentProjects: List<Project>
        get() {
            val lastUsed = HashMap<String, Double>()
            for (thread in threads.values) lastUsed[thread.projectID] = maxOf(lastUsed[thread.projectID] ?: 0.0, thread.createdAt)
            return projects.sortedWith(compareByDescending<Project> { lastUsed[it.id] ?: it.createdAt }.thenByDescending { it.id })
        }

    /** The projects a new thread can start in, each once however many servers have it: the one a thread was last started in first, and "No project" last. */
    val pickableProjects: List<Project>
        get() = (recentProjects + noProjects).map { it.key }.distinct().mapNotNull(::preferredCopy)

    /** The project on each of the account's servers that has it, in the servers' order. */
    fun copies(key: String): List<Project> {
        val all = projectsByKey[key] ?: return emptyList()
        return servers.mapNotNull { server -> all.firstOrNull { it.serverID == server.id } }
    }

    /**
     * The copy of the project a new thread starts in: the one its group picks when a group was picked last, the one the open thread or
     * draft is in, then the one last picked, on a connected server before one that isn't.
     */
    fun preferredCopy(key: String): Project? {
        pickedGroup(key)?.let { group -> groupCopy(group, key, staying = composerProject?.serverID)?.let { return it } }
        val copies = copies(key)
        composerProject?.let { here -> copies.firstOrNull { it.id == here.id }?.let { return it } }
        val picked = preferences.string(AccountPreferences.newServer(key))
        val connected = copies.filter { server(it.serverID)?.state == Server.State.Connected }
        return connected.firstOrNull { it.serverID == picked } ?: connected.firstOrNull() ?: copies.firstOrNull { it.serverID == picked } ?: copies.firstOrNull()
    }

    /** The servers the open draft's project is on, when it is on more than one. */
    val draftProjectCopies: List<Project>
        get() {
            if (selectedThread != null) return emptyList()
            val project = project(selectedDraft?.projectID) ?: return emptyList()
            return copies(project.key).takeIf { it.size > 1 } ?: emptyList()
        }

    /** What Ctrl+Shift+N and Ctrl+Alt+N open: the project on the server picked for it, or the next server that has it while an empty draft is open there, so that pressing again goes through the servers. */
    fun projectToOpen(key: String): Project? {
        val copies = copies(key)
        val draft = selectedDraft?.takeIf { preview(it) == null }
        val index = copies.indexOfFirst { it.id == draft?.projectID }
        if (draft != null && index >= 0) return copies[(index + 1) % copies.size]
        return preferredCopy(key)
    }

    fun server(id: String?): Server? = servers.firstOrNull { it.id == id } ?: removedServers.firstOrNull { it.id == id }

    /**
     * Opens the sheet of what a chip names: a server's of what its machine does, a server group's, a model's as `serverID`, the
     * thread's server, runs it, or a group chat member's of its bot. A server, a group or a bot the client doesn't know opens nothing.
     */
    fun showSheet(mention: ChipMention, serverID: String) {
        when (mention) {
            is ModelMention -> mentionedModel = MentionedModel(mention, serverID)
            is ServerMention if mention.group -> chipServerGroup = mention.takeIf { serverGroup(it.id) != null }
            is ServerMention -> statsServerID = server(mention.id)?.id
            is MemberMention -> chipBotID = mention.face.botID
        }
    }

    /** The servers whose agents' spending the usage counts: the removed ones' too, from the copies. */
    val usageServers: List<Server> get() = servers + removedServers

    /** Whether the server was removed from the account, so that nothing can be done there. */
    fun isRemoved(serverID: String?): Boolean = removedServers.any { it.id == serverID }

    /** Whether the thread is a copy of a removed server's, which can only be read. */
    fun onRemovedServer(thread: ThreadInfo): Boolean = isRemoved(thread.serverID)

    /** What the right panel says in place of what it can't show of a removed server. */
    private fun removedNote(serverID: String): String? {
        if (!isRemoved(serverID)) return null
        return "“${server(serverID)?.shortName ?: "Its server"}” is unlinked, so this thread is read-only."
    }

    /** The server the open thread was on, once it was removed from the account. The thread then ends with the way to go on elsewhere, in place of the composer. */
    val openThreadRemovedServer: Server?
        get() {
            val thread = selectedThread ?: return null
            if (!isRemoved(thread.serverID)) return null
            return server(thread.serverID)
        }

    /** The project the composer's thread works in, or the one the open draft would start in. */
    val composerProject: Project?
        get() = threadProject ?: project(selectedDraft?.projectID)

    /** The line over the thread's title: its project, its branch, and whether it starts in a new worktree. */
    val composerProjectLine: List<String>?
        get() {
            val project = composerProject
            val folder = selectedThread?.cwd?.let(ServerPath::name)
            val name = project?.name ?: folder ?: return null
            val start = draftStart
            if (draftUsesWorktree && start != null) return listOf(name, start, "New worktree")
            val branch = project?.branch ?: return listOf(name)
            return listOf(name, branch)
        }

    /** The open thread's project, as the thread works in it. */
    val threadProject: Project?
        get() {
            val thread = selectedThread ?: return null
            return project(thread.projectID)?.seen(thread)
        }

    /** The project git works in from here: the open thread's, or the open draft's, unless its thread starts in a new worktree, where only its base can be pulled. */
    val gitProject: Project?
        get() {
            val project = threadProject ?: (if (draftUsesWorktree) null else project(selectedDraft?.projectID)) ?: return null
            return if (canUseGit(project)) project else null
        }

    /** The toast to draw here: a server's over its threads, a project's anywhere, a git one over the checkout git works in from here, or over the project the open draft starts a worktree in. */
    val openToast: Toast?
        get() {
            val toast = toast ?: return null
            toast.serverID?.let { return if (it == composerServer?.id) toast else null }
            val wanted = toast.checkoutID ?: return toast
            val draftProject = if (draftUsesWorktree) project(selectedDraft?.projectID) else null
            val checkoutID = (gitProject ?: draftProject)?.checkoutID ?: return null
            return if (wanted == checkoutID) toast else null
        }

    /** The folder the right panel looks into: the one the open thread works in, or the project's for the open draft. */
    val panelTarget: PanelTarget?
        get() {
            selectedBot?.let { bot ->
                return PanelTarget(
                    key = bot.chatID, serverID = bot.serverID, projectID = BotInfo.projectID(bot.id), threadID = bot.chatID, name = bot.name, hasFolder = true,
                    repository = false, worktree = false, awaitsWorktree = false, pullRequest = null, botScreen = bot.id.takeIf { bot.ownScreen },
                )
            }
            selectedGroup?.let { group ->
                return PanelTarget(
                    key = group.chatID, serverID = group.serverID, projectID = "", threadID = group.chatID, name = group.title, hasFolder = false,
                    repository = false, worktree = false, awaitsWorktree = false, pullRequest = null,
                )
            }
            val project = threadProject ?: project(selectedDraft?.projectID) ?: return null
            val folder = if (project.noProject) selectedThread?.cwd else project.worktree?.path
            val awaitsWorktree = selectedThread == null && draftUsesWorktree
            // A thread without a project has no folder until it starts.
            val hasFolder = !project.noProject || selectedThread != null
            return PanelTarget(
                key = draftKey, serverID = project.serverID, projectID = project.id, threadID = selectedThread?.id,
                name = if (hasFolder) ServerPath.name(folder ?: project.path) else project.name, hasFolder = hasFolder,
                repository = hasFolder && project.branch != null, worktree = project.worktree != null, awaitsWorktree = awaitsWorktree,
                pullRequest = if (awaitsWorktree) null else (selectedThread?.pullRequest ?: project.git?.pullRequest)?.number,
            )
        }

    /** The folder a chat's file or change is in: the bot's home, or a group chat member's. */
    fun detailTarget(detail: PanelDetail): PanelTarget? {
        val group = selectedGroup ?: return panelTarget
        val bot = bot(detail.botID) ?: return null
        return PanelTarget(
            key = "${group.chatID}/${bot.id}", serverID = group.serverID, projectID = BotInfo.projectID(bot.id), threadID = null, name = bot.name,
            hasFolder = true, repository = false, worktree = false, awaitsWorktree = false, pullRequest = null,
        )
    }

    /** Why no pull request can be shown here, when none can. */
    val pullRequestsUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            val server = server(target.serverID) ?: return null
            removedNote(server.id)?.let { return it }
            if (!target.hasFolder) return NO_FOLDER_YET
            if (server.protocolVersion < 8) return "Update ${server.shortName} to see pull requests here."
            return if (target.repository) null else "This folder isn't a git repository."
        }

    /** Why the thread's pull request tab has nothing to show here, when it hasn't. */
    val pullRequestUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            return pullRequestsUnavailable ?: if (target.pullRequest == null) "This branch has no pull request yet." else null
        }

    /** Why the Actions tabs have nothing to show here, when they haven't. */
    val actionsUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            val server = server(target.serverID) ?: return null
            pullRequestsUnavailable?.let { return it }
            return if (server.protocolVersion >= 45) null else "Update ${server.shortName} to see its GitHub Actions here."
        }

    /** The server lists, links, edits and watches pull requests, and reviews their lines. */
    val pullRequestsExtended: Boolean
        get() {
            val target = panelTarget ?: return false
            return (server(target.serverID)?.protocolVersion ?: 0) >= 9
        }

    /** What the server does with pull requests by itself. */
    fun setPullRequestSettings(
        server: Server, doneOnMerge: Boolean? = null, cleanMergedWorktrees: WorktreeCleanup? = null, pullDefaultBranch: Boolean? = null,
    ) {
        val cleanup = cleanMergedWorktrees ?: server.cleanMergedWorktrees
        val settings = mapOf(
            "done_on_merge" to (doneOnMerge ?: server.doneOnMerge),
            "remove_merged_worktrees" to (cleanup == WorktreeCleanup.Delete),
            "clean_merged_worktrees" to cleanup.wire,
            "pull_default_branch" to (pullDefaultBranch ?: server.pullDefaultBranch),
        )
        core.send("set_pull_request_settings", mapOf("server_id" to server.id, "settings" to settings)) { alert(it) }
    }

    /** Opens the pull request's tab, or the pull request on GitHub where the tab can't show it. */
    fun showPullRequest(url: String) {
        toast = null
        if (panelUnavailable != null || pullRequestUnavailable != null) return Platform.open(url)
        rightPanel.open(app.motile.panel.PanelTab.PullRequest)
    }

    /** Puts a prompt that a pull request's tab wrote in the composer, under what is there, for the user to read and send. */
    fun handOff(prompt: String) {
        val written = draft.trim()
        draft = if (written.isEmpty()) prompt else "$written\n\n$prompt"
        if (rightPanel.isMaximized) rightPanel.toggleMaximized()
        if (Platform.panelCoversThread) rightPanel.isOpen = false
        composerFocus += 1
    }

    /** Puts the prompt in the composer of the open draft. From a thread it opens a draft in the project first, which takes the panel's open tab along. */
    fun startWork(prompt: String, projectID: String) {
        if (selectedDraft != null) return handOff(prompt)
        val project = project(projectID) ?: return
        val tab = rightPanel.tabs.active
        startNewThread(project)
        if (tab != null && tab.blankNumber == null) rightPanel.open(tab)
        handOff(prompt)
    }

    /** Why the panel can't start a terminal here, when it can't. */
    val terminalUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            val server = server(target.serverID) ?: return null
            if (server.state != Server.State.Connected) return "Your server isn't connected."
            if (target.threadID != null) return null
            if (server.protocolVersion < 48) return "Update ${server.shortName} to open a terminal before the thread starts."
            return if (target.awaitsWorktree) "Available once the thread's worktree is made." else null
        }

    /** The open thread's server keeps terminals, for the panel's Terminal tab. */
    val showsTerminals: Boolean
        get() = panelTarget?.let { server(it.serverID)?.terminals } == true

    /** The open thread's server can show its screen, in the panel's Screen tab. */
    val showsScreen: Boolean
        get() = panelTarget?.let { server(it.serverID)?.screen } != null

    /** Why the right panel has nothing to show here, when it hasn't. */
    val panelUnavailable: String?
        get() {
            val target = panelTarget ?: return "Add a project to see its files."
            removedNote(target.serverID)?.let { return it }
            val server = server(target.serverID)
            if (server == null || server.state != Server.State.Connected) return "Your server isn't connected."
            return if (server.protocolVersion >= 7) null else "Update ${server.shortName} to see files and changes."
        }

    /** Why the files and the changes can't be shown here, when they can't. */
    val folderUnavailable: String?
        get() = panelUnavailable ?: if (panelTarget?.hasFolder == false) NO_FOLDER_YET else null

    /** The thread the composer writes in. A side chat that hasn't started has its parent's settings, as its composer changed them. */
    fun composerThread(scope: ComposerScope): ThreadInfo? = when (scope) {
        ComposerScope.Main -> selectedThread
        is ComposerScope.SideChat -> anyThread(scope.threadID) ?: sideChats.settings(scope.threadID)
    }

    /** The draft the composer starts a thread from. */
    fun composerDraft(scope: ComposerScope): ThreadDraft? = if (scope == ComposerScope.Main) selectedDraft else null

    /** The transcript over the composer. */
    fun transcript(scope: ComposerScope): TranscriptModel = if (scope is ComposerScope.SideChat) sideChats.transcript else transcript

    fun composerActivity(scope: ComposerScope): Activity = if (scope is ComposerScope.SideChat) sideChats.transcript.activity else activity

    /** What the composer's text and attachments are kept under. */
    fun composerKey(scope: ComposerScope): String = (scope as? ComposerScope.SideChat)?.threadID ?: draftKey

    fun composerProject(scope: ComposerScope): Project? {
        if (scope == ComposerScope.Main) return composerProject
        val thread = composerThread(scope) ?: return null
        return project(thread.projectID)?.seen(thread)
    }

    /** The server the composer is talking to: the open thread's, or the open draft's project's. */
    val composerServer: Server? get() = composerServer(ComposerScope.Main)

    fun composerServer(scope: ComposerScope): Server? {
        composerThread(scope)?.let { return server(it.serverID) }
        return composerDraft(scope)?.let(::serverOf) ?: servers.firstOrNull()
    }

    /** The server a draft starts its thread on: its project's, or the first one. */
    private fun serverOf(draft: ThreadDraft): Server? = server(project(draft.projectID)?.serverID) ?: servers.firstOrNull()

    /** The models the composer offers. An open thread on a server from before accounts stays with its agent. */
    val composerModels: List<ModelInfo> get() = composerModels(ComposerScope.Main)

    fun composerModels(scope: ComposerScope): List<ModelInfo> {
        val server = composerServer(scope)
        val models = server?.models ?: emptyList()
        val thread = composerThread(scope) ?: return models
        if (server?.switchesAccounts == true) return models
        return models.filter { it.agent == thread.agent }
    }

    /** The model the thread runs, or the one the draft starts with: the first one offered when its own isn't. */
    val composerModel: ModelInfo? get() = composerModel(ComposerScope.Main)

    fun composerModel(scope: ComposerScope): ModelInfo? {
        composerThread(scope)?.next?.let { return composerServer(scope)?.running(it.model, it.account, it.agent, it.effort) }
        return Server.model(composerDraft(scope)?.model, composerAccountID(scope), composerModels(scope))
    }

    /** The account the composer's thread or draft works with, by id. */
    private fun composerAccountID(scope: ComposerScope): String? = composerThread(scope)?.next?.account ?: composerDraft(scope)?.agentAccount

    /** The agent a draft starts with: its model's, or its server's first model's. */
    fun agentOf(draft: ThreadDraft): Agent? {
        val server = serverOf(draft) ?: return null
        return Server.model(draft.model, draft.agentAccount, server.models)?.agent
    }

    /** The account of the composer's model's agent the thread works with. */
    val composerAccount: AgentAccount? get() = composerAccount(ComposerScope.Main)

    fun composerAccount(scope: ComposerScope): AgentAccount? {
        val model = composerModel(scope) ?: return null
        return composerServer(scope)?.account(composerAccountID(scope), model.agent)
    }

    /** The model the composer shows, with the account when its agent has more than one. */
    fun composerModelLabel(scope: ComposerScope): String {
        val model = composerModel(scope) ?: return "No provider"
        return composerServer(scope)?.label(model, composerAccountID(scope)) ?: model.shortName
    }

    /** The composer's model runs through the gateway. */
    fun composerProxied(scope: ComposerScope): Boolean {
        val model = composerModel(scope) ?: return false
        return composerServer(scope)?.runsThroughGateway(composerAccountID(scope), model.agent) ?: false
    }

    /** The composer's model is pinned to one of the gateway's accounts. */
    fun composerPinned(scope: ComposerScope): Boolean {
        val model = composerModel(scope) ?: return false
        return composerServer(scope)?.runsPinned(composerAccountID(scope), model.agent) ?: false
    }

    /** Whether the thread's model runs through the gateway. */
    fun modelProxied(account: String, agent: Agent, serverID: String): Boolean = server(serverID)?.runsThroughGateway(account, agent) ?: false

    /** Whether the thread's model is pinned to one of the gateway's accounts. */
    fun modelPinned(account: String, agent: Agent, serverID: String): Boolean = server(serverID)?.runsPinned(account, agent) ?: false

    /** The model the thread's last turn ran, with the account when its agent has more than one. */
    fun modelLabel(thread: ThreadInfo): String = thread.ran.let { modelLabel(it.model, it.account, it.agent, thread.serverID) }

    fun modelLabel(model: String?, account: String, agent: Agent, serverID: String): String {
        val server = server(serverID) ?: return model ?: agent.title
        val running = server.running(model, account, agent, effort = null) ?: return server.nameOfModel(model, agent)
        return server.label(running, account)
    }

    /** The effort a model runs at, the model's own when it is given none, where the model takes one; the one it was given while the server's models are not known. */
    fun effort(effort: String?, model: String?, account: String, agent: Agent, serverID: String): String? {
        val running = server(serverID)?.running(model, account, agent, effort) ?: return effort?.takeIf { it.isNotEmpty() }
        return if (running.efforts.isEmpty()) null else botEffort(effort ?: "", running)
    }

    /** One account with its agent's models, or those of one of its providers, as the composer's model menu lists them. */
    data class ModelChoice(val title: String, val name: String?, val account: AgentAccount, val models: List<ModelInfo>, val provider: String? = null) {
        val id: String get() = if (provider == null) account.id else "${account.id}/$provider"

        /** The models a search finds: each of its words in a model's, its provider's or its account's name, in any order. */
        fun matching(query: String): List<ModelInfo> {
            if (query.isBlank()) return models
            val rows = models.map { listOf(it.name, it.shortName, account.name, account.agent.title, provider.orEmpty()) }
            return Json.decodeFromString<List<Int>>(Native.modelSearch(json("query" to query, "rows" to rows).toString())).map(models::get)
        }

        /** The account's usage limits. An OpenCode account's are of OpenCode's own plan, not of its other providers. */
        fun windows(server: Server?): List<LimitsReport.Window> {
            if (provider != null && !provider.startsWith(account.agent.title)) return emptyList()
            return server?.accountLimits?.get(account.id).orEmpty()
        }
    }

    /** An account's sections under one header, as the model picker lists them. */
    data class AccountChoices(val account: AgentAccount, val name: String?, val sections: List<ModelChoice>) {
        val id: String get() = account.id
        val models: List<ModelInfo> get() = sections.flatMap { it.models }
        val opensPage: Boolean get() = models.size > MOST_IN_PLACE

        /** Whether each section says its provider, which one named as the agent alone needs not. */
        val namesProviders: Boolean get() = sections.size > 1 || sections.first().title != account.agent.title

        fun windows(server: Server?): List<LimitsReport.Window> = sections.map { it.windows(server) }.firstOrNull { it.isNotEmpty() }.orEmpty()

        /** The sections with only the models a search finds, without those it finds none in. */
        fun matching(query: String): List<ModelChoice> = sections.map { it.copy(models = it.matching(query)) }.filter { it.models.isNotEmpty() }

        companion object {
            /** The most models the picker lists in place. More open a page of their own, with a search. */
            private const val MOST_IN_PLACE = 15

            fun of(choices: List<ModelChoice>): List<AccountChoices> = choices.filter { it.models.isNotEmpty() }.groupBy { it.account.id }.values
                .map { sections -> AccountChoices(sections.first().account, sections.first().name, sections) }
        }
    }

    /** What the composer's model menu lists. */
    fun composerChoices(scope: ComposerScope): List<ModelChoice> = modelChoices(composerServer(scope), composerModels(scope))

    /** The effort the thread or the draft runs at: "" where the agent applies its own default. */
    val composerEffort: String? get() = composerEffort(ComposerScope.Main)

    fun composerEffort(scope: ComposerScope): String? {
        val thread = composerThread(scope)
        val effort = if (thread != null) thread.next.effort else composerDraft(scope)?.effort
        val model = composerModel(scope) ?: return null
        if (model.efforts.isEmpty()) return null
        if (effort != null && effort in model.efforts) return effort
        return model.defaultEffort ?: ""
    }

    fun composerAccess(scope: ComposerScope): Access = composerThread(scope)?.access ?: composerDraft(scope)?.access ?: Access.Full

    /** How much of its context window the thread's agent session takes, or an empty bar until it has one. */
    fun composerContextFill(scope: ComposerScope): ContextFill =
        (if (composerThread(scope) == null) null else composerActivity(scope).context) ?: ContextFill.empty

    /** The context window the thread or the draft runs with, when its model offers more than one. */
    val composerContext: ModelContext? get() = composerContext(ComposerScope.Main)

    fun composerContext(scope: ComposerScope): ModelContext? {
        val thread = composerThread(scope)
        return composerModel(scope)?.context(if (thread != null) thread.next.model else composerDraft(scope)?.model)
    }

    /** What the composer's text and attachments are kept under: the open draft or thread. */
    val draftKey: String get() = selection.id

    /** What the composer says: the draft, or while the agent asks questions, the answer written to the one that shows. */
    var draft: String
        get() = draft(ComposerScope.Main)
        set(value) = setDraft(value, ComposerScope.Main)

    fun draft(scope: ComposerScope): String {
        val asking = asking(scope) ?: return drafts[composerKey(scope)] ?: ""
        return typedAnswer(asking)
    }

    fun setDraft(text: String, scope: ComposerScope) {
        val asking = asking(scope) ?: return setText(text, composerKey(scope))
        writeAnswer(text, asking)
    }

    val attachments: List<Attachment> get() = attachments(ComposerScope.Main)

    fun attachments(scope: ComposerScope): List<Attachment> = attachmentsByKey[composerKey(scope)] ?: emptyList()

    /** What is written under `key`: a draft's, a thread's or a side chat's. */
    fun written(key: String): String = drafts[key] ?: ""

    fun setText(text: String, key: String) {
        if (written(key) != text) typedSinceUndo = true
        drafts = if (text.isEmpty()) drafts - key else drafts + (key to text)
        if (text.isEmpty()) dropEmptyFollowUps()
        Preferences.set("drafts", drafts)
    }

    fun holdsMessage(key: String): Boolean = written(key).isNotBlank() || !attachmentsByKey[key].isNullOrEmpty()

    private fun keepFollowUp(key: String) {
        if (holdsMessage(key)) followUps = followUps + key
    }

    private fun dropEmptyFollowUps() {
        followUps = followUps.filterTo(mutableSetOf(), ::holdsMessage)
    }

    // Preferences

    private fun keepSelection() {
        Preferences.set("selection", keptSelection)
    }

    private fun loadPreferences() {
        drafts = Preferences.strings("drafts")
        lastSelection = Preferences.string("selection")
        val saved = Preferences.string("threadDrafts")?.let { text ->
            runCatching { kotlinx.serialization.json.Json.parseToJsonElement(text) as? kotlinx.serialization.json.JsonArray }.getOrNull()
                ?.mapNotNull { (it as? JSON)?.let(ThreadDraft::of) }
        } ?: emptyList()
        takeBackSavedSends()
        threadDrafts = saved.filter { preview(it) != null || it.id == lastSelection }
        val restored = threadDrafts.firstOrNull { it.id == lastSelection }
        val restoredPreview = Preferences.string("openedDraftPreview")
        val opened = restored ?: emptyDraft()
        if (opened.model == null && opened.agentAccount == null && opened.effort == null) draftAwaitingServer = opened.id
        selection = Selection.Draft(opened.id)
        if (restored != null) lastSelection = null
        openedDraftPreview = if (restored == null) null else restoredPreview
        showSendingMessage()
        deletions = Preferences.strings("deletions")
        botDeletions = Preferences.strings("botDeletions")
        groupDeletions = Preferences.strings("groupDeletions")
        resumeDeletionOffer()
    }

    private fun saveThreadDrafts() {
        Preferences.set("threadDrafts", jsonOf(threadDrafts.map { it.json }).toString())
    }

    private fun setSending(draftID: String, sending: SendingDraft?) {
        sendingDrafts = if (sending == null) sendingDrafts - draftID else sendingDrafts + (draftID to sending)
    }

    /** Puts the first messages a client from before the outbox kept back in their drafts, since nothing sends them now. A thread one of them started still replaces its draft once it arrives. */
    private fun takeBackSavedSends() {
        val saved = Preferences.string("sendingDrafts")?.let(::parseJSON) ?: return
        Preferences.remove("sendingDrafts")
        for ((draftID, value) in saved) {
            val sending = (value as? JSON)?.let(SendingDraft::ofSaved) ?: continue
            putBack(draftID, sending.text, sending.paths, sending.attachments, sending.serverID)
        }
    }

    /** A draft that starts with what the last one was set to. */
    private fun addDraft(): ThreadDraft {
        val projectID = preferences.string(AccountPreferences.NEW_PROJECT)
        val draft = applyLastSettings(ThreadDraft(projectID = groupPlacement(projectID, staying = false) ?: projectID))
        threadDrafts = threadDrafts + draft
        saveThreadDrafts()
        return draft
    }

    /** The model, account and effort are the server's, so each server keeps what was last chosen on it. A draft whose server isn't known yet keeps what it had. */
    private fun applyLastSettings(draft: ThreadDraft): ThreadDraft {
        val reset = draft.copy(
            access = Access.of(preferences.string(AccountPreferences.NEW_ACCESS)) ?: Access.Full,
            worktree = preferences.bool(AccountPreferences.NEW_WORKTREE, false),
            base = null,
        )
        val server = serverOf(reset)
        if (server == null) {
            draftAwaitingServer = reset.id
            return reset
        }
        if (draftAwaitingServer == reset.id) draftAwaitingServer = null
        val last = reset.copy(
            model = preferences.string(AccountPreferences.newModel(server.id)),
            agentAccount = preferences.string(AccountPreferences.newAgentAccount(server.id)),
            effort = preferences.string(AccountPreferences.newEffort(server.id)),
        )
        return movedToRoomierAccount(last, server)
    }

    /** The draft on the account of its agent that has used the least of its limits and runs its model, where the settings say so. */
    private fun movedToRoomierAccount(draft: ThreadDraft, server: Server): ThreadDraft {
        if (!server.picksAccountForNewThreads) return draft
        val (account, model) = server.roomier(than = draft.agentAccount, model = draft.model) ?: return draft
        val keepsContext = server.models.firstOrNull { it.id == model }?.named(draft.model) ?: false
        return draft.copy(agentAccount = account, model = if (keepsContext) draft.model else model)
    }

    /** Has the next draft start with what was just chosen, and only that. */
    private fun rememberChoices(draft: ThreadDraft, before: ThreadDraft) {
        val project = project(draft.projectID)
        if (draft.projectID != before.projectID && project != null) {
            preferences.set(AccountPreferences.NEW_PROJECT, project.id)
            preferences.set(AccountPreferences.newServer(project.key), project.serverID)
        }
        if (draft.worktree != before.worktree) preferences.set(AccountPreferences.NEW_WORKTREE, draft.worktree == true)
        if (draft.access != before.access) preferences.set(AccountPreferences.NEW_ACCESS, draft.access.raw)
        val server = serverOf(draft) ?: return
        if (draft.model != before.model) preferences.set(AccountPreferences.newModel(server.id), draft.model)
        if (draft.agentAccount != before.agentAccount) preferences.set(AccountPreferences.newAgentAccount(server.id), draft.agentAccount)
        if (draft.effort != before.effort) preferences.set(AccountPreferences.newEffort(server.id), draft.effort)
    }

    /** A draft with nothing in it: the one that is already there, or a new one. */
    private fun emptyDraft(): ThreadDraft {
        val index = threadDrafts.indexOfLast { preview(it) == null && !isSending(it) }
        if (index >= 0) {
            val draft = threadDrafts[index]
            val empty = applyLastSettings(draft.copy(from = null, projectID = groupPlacement(draft.projectID, staying = true) ?: draft.projectID))
            threadDrafts = threadDrafts.toMutableList().also { it[index] = empty }
            saveThreadDrafts()
            return empty
        }
        return addDraft()
    }

    /** Changes the open draft, and has the next draft start with what changed. */
    private fun updateDraft(change: (ThreadDraft) -> ThreadDraft) {
        val index = threadDrafts.indexOfFirst { selection == Selection.Draft(it.id) }
        if (index < 0) return
        val before = threadDrafts[index]
        val after = change(before)
        threadDrafts = threadDrafts.toMutableList().also { it[index] = after }
        rememberChoices(after, before)
        saveThreadDrafts()
    }

    private fun removeDraft(id: String) {
        val draft = threadDrafts.firstOrNull { it.id == id } ?: return
        threadDrafts = threadDrafts.filter { it.id != id }
        saveThreadDrafts()
        forget(draft)
    }

    /** Closes what a draft that is gone had open, and forgets what was written in it. */
    private fun forget(draft: ThreadDraft) {
        project(draft.projectID)?.let { terminals.closeAll(draft.id, it.serverID) }
        rightPanel.forget(draft.id)
        attachmentsByKey = attachmentsByKey - draft.id
        setText("", draft.id)
    }

    /** Keeps the open draft pointing at a project of the account's servers, once the projects are known. */
    private fun ensureDraftProject() {
        try {
            val draft = selectedDraft ?: return
            if (!ready || startsThreads(project(draft.projectID))) return
            val first = projects.firstOrNull() ?: noProjects.firstOrNull() ?: return
            moveDraft(first.id)
        } finally {
            applyLastSettingsOnceServerKnown()
        }
    }

    /** Gives the draft opened at launch without choices of its own its server's last ones, once the cache has said which server that is. */
    private fun applyLastSettingsOnceServerKnown() {
        val index = threadDrafts.indexOfFirst { it.id == draftAwaitingServer && selection == Selection.Draft(it.id) }
        if (index < 0) return
        val draft = threadDrafts[index]
        val known = if (draft.projectID == null) servers.isNotEmpty() else project(draft.projectID) != null
        if (!known) return
        threadDrafts = threadDrafts.toMutableList().also { it[index] = applyLastSettings(draft) }
        saveThreadDrafts()
    }

    /** Puts the open draft in a project. On another server, it keeps its model when that server runs it too, and starts with that server's last choices when it doesn't. */
    private fun moveDraft(projectID: String?) {
        val from = selectedDraft?.let(::serverOf)
        updateDraft { it.copy(projectID = projectID, base = null) }
        val index = threadDrafts.indexOfFirst { selection == Selection.Draft(it.id) }
        if (index < 0 || serverOf(threadDrafts[index])?.id == from?.id) return
        val moved = keptChoices(threadDrafts[index], from) ?: applyLastSettings(threadDrafts[index])
        threadDrafts = threadDrafts.toMutableList().also { it[index] = moved }
        saveThreadDrafts()
        refreshComposerModels()
    }

    /** The draft that moved from [old] to another server that runs its model, with its model, account and effort kept, which that server's next draft starts with. */
    private fun keptChoices(draft: ThreadDraft, old: Server?): ThreadDraft? {
        if (old == null || draftAwaitingServer == draft.id) return null
        val server = serverOf(draft) ?: return null
        val remembered = preferences.string(AccountPreferences.newAgentAccount(server.id))
        val (model, account) = server.keeps(draft.model, draft.agentAccount, old, remembered) ?: return null
        preferences.set(AccountPreferences.newModel(server.id), model)
        preferences.set(AccountPreferences.newAgentAccount(server.id), account)
        preferences.set(AccountPreferences.newEffort(server.id), draft.effort)
        return movedToRoomierAccount(draft.copy(model = model, agentAccount = account), server)
    }

    /** Has the open draft's server ask its agents what models they run, so that its menus offer what the thread would start with. */
    private fun refreshComposerModels() {
        val server = composerServer ?: return
        if (server.state != Server.State.Connected || !server.refreshesModels) return
        core.send("request", mapOf("server_id" to server.id, "request" to mapOf("type" to "refresh_models")))
    }

    /** Opens the thread that was open when the client was last closed, once it is known. */
    internal fun restoreSelection() {
        val wanted = lastSelection ?: return
        val thread = anyThread(wanted) ?: return
        lastSelection = null
        if (selectionAsked) return openThread(ThreadLink(thread.serverID, wanted))
        val draft = selectedDraft ?: return
        if (preview(draft) != null || isSending(draft)) return
        select(Selection.Thread(wanted))
    }

    // Account

    fun signIn() {
        if (signingIn) return
        signingIn = true
        signInError = null
        core.send("begin_sign_in") { result ->
            val url = result.getOrNull()?.string("url")?.takeIf { it.isNotEmpty() }
            if (url == null) return@send signInFailed("The sign-in couldn't be started.")
            val session = SignInSession()
            signInSession = session
            session.start(context, url) { callback ->
                signInSession = null
                if (callback == null) {
                    signingIn = false
                    return@start
                }
                core.send("complete_sign_in", json("url" to callback)) { completed ->
                    val error = completed.coreError
                    if (error != null) signInFailed(error.message) else signingIn = false
                }
            }
        }
    }

    /** Signs in on an auth server that allows it without Google. Used by the demo and local work. */
    fun devSignIn(email: String, done: (() -> Unit)? = null) {
        signingIn = true
        core.send("dev_sign_in", json("email" to email)) { result ->
            val error = result.coreError
            if (error != null) signInFailed(error.message) else signingIn = false
            done?.invoke()
        }
    }

    private fun signInFailed(message: String) {
        signingIn = false
        signInError = message
    }

    fun signOut() {
        closeSettings()
        undo = null
        deletions = emptyMap()
        deletedThreads.clear()
        botDeletions = emptyMap()
        groupDeletions = emptyMap()
        deletedBots.clear()
        deletedGroups.clear()
        saveDeletionOffer()
        drafts = emptyMap()
        attachmentsByKey = emptyMap()
        threadDrafts = emptyList()
        Preferences.remove("drafts")
        botMemories.clear()
        closePage()
        leftPages.clear()
        openEmptyDraft()
        core.send("sign_out")
    }

    // Servers

    /** Asks for an install command and keeps looking for the server it will link. */
    fun prepareToAddServer() {
        addServerCount = servers.size
        core.send("watch_servers", json("on" to true))
        val token = enrollToken
        if (token != null && !token.isExpired()) return
        regenerateEnrollToken()
    }

    fun regenerateEnrollToken() {
        if (enrollTokenPending) return
        enrollTokenPending = true
        core.send("create_enroll_token") { result ->
            enrollTokenPending = false
            result.onSuccess { enrollToken = EnrollToken(it) }
            alert(result)
        }
    }

    fun stopAddingServer() {
        core.send("watch_servers", json("on" to false))
        // A token links one server; the next server gets a new one.
        if (servers.size != addServerCount) enrollToken = null
    }

    /** Whether the server runs an older version than the newest release, or one this client can't read. */
    fun isOutdated(server: Server): Boolean =
        server.state == Server.State.ServerOutdated || server.state == Server.State.Connected && Version.isOlder(server.version, updater.latest)

    /** Tells the servers that update themselves of the newest release, so they install it now. */
    private fun tellServersOfRelease() {
        val latest = updater.latest ?: return
        core.send("release_found", mapOf("version" to latest))
    }

    /** Opens the sidebar's servers on an update one of them needs: once for each release, or whenever the user looked for one. */
    private fun showServerUpdates(asked: Boolean = false) {
        val latest = updater.latest ?: return
        if (servers.none(::isOutdated)) return
        if (!asked && Preferences.string("sidebar.serversOpenedFor") == latest) return
        Preferences.set("sidebar.serversOpenedFor", latest)
        Preferences.set("sidebar.serversExpanded", true)
        serversExpandedRequests += 1
    }

    /** Counts up when the sidebar should open its servers. */
    var serversExpandedRequests by mutableIntStateOf(0)
        private set

    /** Whether an agent works on the server: in a turn, or watching something it left running. */
    fun isBusy(server: Server): Boolean = threads.values.any { it.serverID == server.id && it.busy } || startedThreads.values.any { it.serverID == server.id && it.busy }

    /** Whether the server can wait for its agents before it restarts, or stop them and go on with them after. */
    fun canChooseRestart(server: Server): Boolean = server.protocolVersion >= 14

    /** What the server's sheet shows: its machine, or the rows with nothing in them while it loads or once it can't. */
    fun stats(serverID: String): ServerStats? = when (val shown = serverStats[serverID] ?: ServerStats.Shown.Loading) {
        is ServerStats.Shown.Showing -> shown.stats
        ServerStats.Shown.Loading -> statsPlaceholders?.loading
        ServerStats.Shown.Unknown -> statsPlaceholders?.unknown
    }

    /** Follows what the server's machine does while its sheet is open. One opened again shows what it last showed until the server answers. */
    fun watchStats(serverID: String, on: Boolean) {
        if (on) {
            watchedStats += serverID
            if (serverStats[serverID] !is ServerStats.Shown.Showing) serverStats[serverID] = ServerStats.Shown.Loading
        } else {
            watchedStats -= serverID
        }
        core.send("watch_server_stats", json("server_id" to serverID, "on" to on))
    }

    /** Has the server install the newest release and start it: `when` its agents work, once they have finished or at once. A server that can't choose refuses while they work. */
    fun update(server: Server, whenBusy: RestartWhen = RestartWhen.Idle) {
        val current = serverUpdate(server)
        if (current?.waiting == true && whenBusy == RestartWhen.Now) return restartNow(server)
        if (current != null) return
        serverUpdates[server.id] = ServerUpdate(from = server.version)
        val command = buildMap<String, Any?> {
            put("server_id", server.id)
            if (canChooseRestart(server)) put("when", whenBusy.raw)
        }
        core.send("update_server", command) { result ->
            if (result.isSuccess) {
                serverUpdates[server.id]?.let { serverUpdates[server.id] = it.copy(waiting = false, restarting = true) }
                // If the server never says it is back, the row stops waiting for it.
                main.postDelayed({ if (serverUpdates[server.id]?.restarting == true) serverUpdates.remove(server.id) }, 60_000)
            } else {
                serverUpdates.remove(server.id)
                result.coreError?.let { updateFailed(server.id, it) }
            }
        }
    }

    /** Has the server update the agent's CLI, or install it when it isn't installed. Its row follows the update the server says it runs. */
    fun updateAgent(agent: Agent, server: Server) {
        core.send("update_agent", mapOf("server_id" to server.id, "agent" to agent.raw)) { alert(it) }
    }

    /** Shows why a server's update failed, or the command that installs it on a server that can't itself. */
    fun updateFailed(serverID: String, error: CoreError) {
        val install = error.install ?: return alert(error)
        updatingByHand = UpdateByHand(serverID, error.message, install)
    }

    /** Whether the server is out of reach on an older version, which another server of the account can keep an update for until it is back. */
    fun canQueueUpdate(server: Server): Boolean {
        if (server.state != Server.State.Off && server.state != Server.State.Disconnected || server.removed || !server.known) return false
        if (server.protocolVersion < Server.QUEUED_UPDATES_PROTOCOL || !Version.isOlder(server.version, updater.latest)) return false
        return servers.any { it.id != server.id && it.state == Server.State.Connected && it.protocolVersion >= Server.QUEUED_UPDATES_PROTOCOL }
    }

    /** Whether the other servers keep an update for the server, which is out of reach. */
    fun hasQueuedUpdate(server: Server): Boolean = server.state != Server.State.Connected && server.queuedUpdate != null

    /** Has the other servers update the server to the latest release once it is back. */
    fun queueUpdate(server: Server) {
        val version = updater.latest ?: return
        core.send("queue_update", mapOf("server_id" to server.id, "version" to version)) { alert(it) }
    }

    fun cancelQueuedUpdate(server: Server) {
        core.send("cancel_queued_update", mapOf("server_id" to server.id)) { alert(it) }
    }

    /** The update a server is putting in place: as it says, or, from a server too old to say, as the request that began it goes. */
    fun serverUpdate(server: Server): ServerUpdate? = server.update ?: serverUpdates[server.id]

    /** Has a server that waits for its agents to update stop them and restart now. The request that started the update answers once it restarts. */
    private fun restartNow(server: Server) {
        core.send("update_server", json("server_id" to server.id, "when" to RestartWhen.Now.raw)) { alert(it) }
    }

    /** Shows the server with `icon` on every device of the account; its machine's goes back to following what the machine says. */
    fun setServerIcon(icon: ServerIcon, server: Server) {
        core.send("set_server_icon", mapOf("server_id" to server.id, "icon" to icon.raw)) { alert(it) }
    }

    fun setSometimesOff(sometimesOff: Boolean, server: Server) {
        core.send("set_sometimes_off", mapOf("server_id" to server.id, "sometimes_off" to sometimesOff)) { alert(it) }
    }

    fun setAutoUpdate(enabled: Boolean, server: Server) {
        core.send("set_auto_update", mapOf("server_id" to server.id, "enabled" to enabled)) { alert(it) }
    }

    fun setComputerUse(enabled: Boolean, server: Server) {
        core.send("set_computer_use", mapOf("server_id" to server.id, "enabled" to enabled)) { alert(it) }
    }

    fun setAnswerDialogs(enabled: Boolean, server: Server) {
        core.send("set_answer_dialogs", mapOf("server_id" to server.id, "enabled" to enabled)) { alert(it) }
    }

    fun setAutoApprove(enabled: Boolean, server: Server) {
        core.send("set_auto_approve", mapOf("server_id" to server.id, "enabled" to enabled)) { alert(it) }
    }

    /** Has the server open the page of System Settings that [opens] names, for whoever is at it. */
    fun openPrivacySettings(opens: OpenSettings, server: Server) {
        core.send("open_privacy_settings", mapOf("server_id" to server.id, "pane" to opens.pane)) { alert(it) }
    }

    fun saveAllServers(settings: AllServers) {
        val json = mapOf(
            "continue_after_limits" to settings.continueAfterLimits,
            "continue_after_restarts" to settings.continueAfterRestarts,
            "pick_account_for_new_threads" to settings.pickAccountForNewThreads,
            "switch_accounts_at_limits" to settings.switchAccountsAtLimits,
            "computer_use" to settings.computerUse,
            "answer_dialogs" to settings.answerDialogs,
            "auto_approve" to settings.autoApprove,
            "auto_update" to settings.autoUpdate,
        )
        core.send("set_all_servers", json) { alert(it) }
    }

    // Linked servers

    /** Has the servers command each other as `links` say, the whole set: shown at once, and the links as they were come back if the auth server refuses. */
    fun setServerLinks(links: List<ServerLink>) {
        core.send("set_server_links", mapOf("links" to links.map { it.json })) { alert(it) }
    }

    /** Keeps where the servers sit on the links canvas, on every server. One that can't be reached gets it once it can. */
    fun setServerMap(map: JSON) {
        core.send("set_server_map", mapOf("map" to map))
    }

    /** Keeps the account's server groups, on every device. */
    fun setServerGroups(groups: List<ServerGroup>) {
        preferences.set(AccountPreferences.SERVER_GROUPS, groups.map { it.json })
    }

    /** The servers a thread of `serverID` can move to: the account's others, new enough to link. */
    fun moveTargets(serverID: String): List<Server> =
        servers.filter { it.id != serverID && !it.removed && it.id in serverLinks.capable }

    /** Whether the thread can move to another server: an idle one of its server's own that went on nowhere else, on a server new enough. */
    fun canMove(thread: ThreadInfo): Boolean {
        if (thread.readOnly || thread.side || thread.deleting || thread.unfinished || onRemovedServer(thread)) return false
        if (thread.serverID !in serverLinks.capable) return false
        return moveTargets(thread.serverID).isNotEmpty()
    }

    /** Opens the sheet that moves the thread, with `to` picked when it can be reached. */
    fun chooseMove(thread: ThreadInfo, to: String? = null) {
        movingThread = MoveChoice(thread.id, to)
    }

    /** Moves an idle thread to the server `to`, linking the two both ways first where they aren't, and opens it there once it has come. `done` gets the error, or null. */
    fun moveThread(thread: ThreadInfo, to: String, done: (CoreError?) -> Unit) {
        core.send("move_thread", mapOf("server_id" to thread.serverID, "thread_id" to thread.id, "to" to to)) { result ->
            result.onSuccess { answer ->
                awaitedMove = answer.string("thread_id").takeIf { it.isNotEmpty() }
                openArrivedThreads()
            }
            done(result.coreError)
        }
    }

    /** Whether the thread can move to another project of its server: one of its server's own that doesn't work in a worktree, on a server new enough. */
    fun movesBetweenProjects(thread: ThreadInfo): Boolean {
        if (onRemovedServer(thread) || thread.deleting || thread.readOnly || thread.side) return false
        if ((server(thread.serverID)?.protocolVersion ?: 0) < 54) return false
        val project = project(thread.projectID) ?: return false
        return project.worktrees.none { it.path == thread.cwd }
    }

    /** The projects the thread can move to: its server's others, without No project. */
    fun projectTargets(thread: ThreadInfo): List<Project> =
        projects.filter { it.serverID == thread.serverID && it.id != thread.projectID }

    /** Whether the thread works without a project, in a folder of its own that can become a project. */
    fun turnsIntoProject(thread: ThreadInfo): Boolean {
        val project = project(thread.projectID)?.takeIf { it.noProject } ?: return false
        return ServerPath.parent(thread.cwd) == project.path
    }

    /** Moves the idle thread into the project's folder, where its next message runs. Its files stay. */
    fun moveToProject(thread: ThreadInfo, project: Project) {
        request(thread.serverID, mapOf("type" to "move_to_project", "thread_id" to thread.id, "project_id" to project.id))
    }

    /** Moves the idle thread out of its project, into a new empty folder of its own. */
    fun continueWithoutProject(thread: ThreadInfo) {
        val none = noProjects.firstOrNull { it.serverID == thread.serverID } ?: return
        moveToProject(thread, none)
    }

    /** Adds the folder of the idle thread without a project as a project, with the thread in it. */
    fun turnIntoProject(thread: ThreadInfo) {
        request(thread.serverID, mapOf("type" to "turn_into_project", "thread_id" to thread.id))
    }

    /** Answers an agent's ask to link its server to another: links them `direction`, "both" or "one_way", then allows it; none refuses it. */
    fun answerLink(approval: Approval, direction: String?) {
        val thread = asker(approval) ?: return
        answerCard(approval, "answer_link", mapOf("server_id" to thread.serverID, "thread_id" to thread.id, "approval_id" to approval.id, "direction" to direction))
    }

    /** Answers an agent's ask to move its thread to another server, linking the two both ways first where they aren't. */
    fun answerMove(approval: Approval, allow: Boolean) {
        val thread = asker(approval) ?: return
        answerCard(approval, "answer_move", mapOf("server_id" to thread.serverID, "thread_id" to thread.id, "approval_id" to approval.id, "allow" to allow))
    }

    private fun answerCard(approval: Approval, type: String, fields: Map<String, Any?>) {
        if (approval.id in answeringCards) return
        answeringCards = answeringCards + approval.id
        core.send(type, fields) { result ->
            answeringCards = answeringCards - approval.id
            alert(result)
        }
    }

    /** Opens a thread of another server, now or once the client has it. */
    fun openThreadOn(serverID: String, threadID: String) = openThread(ThreadLink(serverID, threadID))

    fun setContinueSettings(afterLimits: Boolean, afterRestarts: Boolean, server: Server) {
        val settings = mapOf("after_limits" to afterLimits, "after_restarts" to afterRestarts)
        core.send("set_continue_settings", mapOf("server_id" to server.id, "settings" to settings)) { alert(it) }
    }

    fun setAccountSwitching(newThreads: Boolean, atLimits: Boolean, server: Server) {
        val settings = mapOf("new_threads" to newThreads, "at_limits" to atLimits)
        core.send("set_account_switching", mapOf("server_id" to server.id, "settings" to settings)) { alert(it) }
    }

    /** Backs every server up to the bucket once one of them could write to it; null turns the backup off. `done` gets the error, or null. */
    fun setBackup(bucket: BackupBucket?, done: (String?) -> Unit) {
        core.send("set_backup", mapOf("bucket" to bucket?.json)) { done(it.coreError?.message) }
    }

    /** Has every device of the account use the relay; null goes back to Motile's. `done` gets the error, or null. */
    fun setRelay(url: String?, done: (String?) -> Unit) {
        core.send("set_relay", mapOf("url" to url)) { done(it.coreError?.message) }
    }

    /** Puts the server at `index` among the others: shown at once, then kept by the core. */
    fun moveServer(server: Server, index: Int) {
        val moved = servers.moving(index) { it.id == server.id } ?: return
        servers = moved
        core.send("set_server_order", mapOf("servers" to moved.map { it.id })) { alert(it) }
    }

    fun removeServer(server: Server) {
        core.send("remove_server", json("server_id" to server.id)) { alert(it) }
    }

    /** Removes the server if it is still the account's, and deletes every copy of its threads. */
    fun deleteServerCompletely(server: Server) {
        core.send("delete_server_completely", json("server_id" to server.id)) { alert(it) }
    }

    /** Has `taker` take over the bots the account's servers keep of the removed server. */
    fun restoreBots(removed: Server, taker: Server) {
        if (removed.id in restoringBots) return
        restoringBots = restoringBots + (removed.id to taker.id)
        val finish = { restoringBots = restoringBots - removed.id }
        request(taker.id, mapOf("type" to "restore_bots", "origin" to removed.id), done = finish, failed = finish)
    }

    // Projects

    /** Adds the folder as a project and opens a thread in it. A folder that is a project already is opened where it was left. */
    fun addProject(serverID: String, path: String) {
        val trimmed = if (path.length > 1 && path.endsWith("/")) path.dropLast(1) else path
        projects.firstOrNull { it.serverID == serverID && it.path == trimmed }?.let { return goTo(it) }
        val name = ServerPath.name(trimmed)
        core.send("request", mapOf("server_id" to serverID, "request" to mapOf("type" to "add_project", "path" to path))) { result ->
            val error = result.coreError
            if (error != null) return@send show(Toast(title = "Couldn't add $name", description = error.message, failed = true))
            awaitedFolder = serverID to trimmed
            pickAwaitedFolder()
        }
    }

    private fun pickAwaitedFolder() {
        val (serverID, path) = awaitedFolder ?: return
        val project = projects.firstOrNull { it.serverID == serverID && it.path == path } ?: return
        awaitedFolder = null
        openThread(project)
    }

    /** Opens a thread in the project: the open draft, moved into it, or a new one. */
    private fun openThread(project: Project) {
        closeSettings()
        val draft = selectedDraft
        if (draft == null || isSending(draft)) return startNewThread(project)
        setNewThreadProject(project.id)
        threadsShown += 1
    }

    /** Goes to the project's latest thread that is still going, or opens a new one in it. */
    private fun goTo(project: Project) {
        val thread = listedThreads.firstOrNull { it.projectID == project.id } ?: return openThread(project)
        closeSettings()
        show(Selection.Thread(thread.id))
    }

    /** Opens the panel on the ways to add a project, after the servers when there is a choice. */
    fun addProject() = openPanel(addProjectPage)

    val addProjectPage: PanelPage
        get() {
            val connected = servers.filter { it.state == Server.State.Connected }
            val server = connected.singleOrNull() ?: return PanelPage.Servers
            return PanelPage.Sources(server.id)
        }

    /** Whether the server can start a project from a name or from GitHub. */
    fun startsProjects(server: Server?): Boolean = (server?.protocolVersion ?: 0) >= 5

    /** With `icons`, the images that can be a project's icon are listed too. */
    fun browse(serverID: String, query: String, done: (Result<FolderListing>) -> Unit) {
        core.send("browse", json("server_id" to serverID, "query" to query)) { result ->
            done(result.map(::FolderListing))
        }
    }

    /** The images in the project's folder that fit [query], the best first. */
    fun images(project: Project, query: String, done: (Result<List<ProjectImage>>) -> Unit) {
        core.send("project_images", json("server_id" to project.serverID, "project_id" to project.id, "query" to query)) { result ->
            done(result.map { answer -> answer.objects("images").map(::ProjectImage) })
        }
    }

    /** Where the image is on this device, fetched from the project's server the first time. */
    suspend fun file(image: ProjectImage, project: Project): String? = suspendCoroutine { done ->
        core.send("project_image", json("server_id" to project.serverID, "project_id" to project.id, "path" to image.inside)) { result ->
            done.resume(result.getOrNull()?.string("file")?.takeIf { it.isNotEmpty() })
        }
    }

    fun readGitHub(serverID: String) {
        core.send("request", mapOf("server_id" to serverID, "request" to mapOf("type" to "github_status"))) { result ->
            result.getOrNull()?.let { heardGitHub(it, serverID) }
        }
    }

    private fun heardGitHub(answer: JSON, serverID: String) {
        val state = GitHubState.of(answer.string("state")) ?: return
        github = github + (serverID to state)
        Preferences.set("github-$serverID", state.raw)
    }

    fun isOn(integration: Integration): Boolean = preferences.bool(integration.preferencesKey, integration.onByDefault)

    fun setIntegration(integration: Integration, on: Boolean) = preferences.set(integration.preferencesKey, on)

    /** Why Linear can't be shown here, when it can't. */
    val linearUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            val server = server(target.serverID) ?: return null
            removedNote(server.id)?.let { return it }
            return if (server.protocolVersion >= 12) null else "Update ${server.shortName} to connect it to Linear."
        }

    /** The panel's server is connected to a Linear workspace. */
    val linearConnected: Boolean
        get() {
            if (!isOn(Integration.Linear)) return false
            val target = panelTarget ?: return false
            if (linearUnavailable != null) return false
            return linear.connected(target.serverID).isNotEmpty()
        }

    /** Why Ricrac can't be shown here, when it can't. */
    val ricracUnavailable: String?
        get() {
            val target = panelTarget ?: return null
            val server = server(target.serverID) ?: return null
            removedNote(server.id)?.let { return it }
            return if (server.protocolVersion >= 29) null else "Update ${server.shortName} to connect it to Ricrac."
        }

    /** The panel's server is connected to a Ricrac workspace. */
    val ricracConnected: Boolean
        get() {
            if (!isOn(Integration.Ricrac)) return false
            val target = panelTarget ?: return false
            if (ricracUnavailable != null) return false
            return ricrac.connected(target.serverID).isNotEmpty()
        }

    /** Asks the server for its GitHub repositories, unless it listed them in the last minute or `fresh` asks again anyway. The ones it listed before stay until it answers. */
    fun loadRepos(serverID: String, fresh: Boolean = false) {
        if (serverID in listingRepos) return
        val listed = reposListed[serverID]
        if (!fresh && listed != null && Time.now() - listed < 60) return
        listingRepos = listingRepos + serverID
        repoErrors = repoErrors - serverID
        core.send("request", mapOf("server_id" to serverID, "request" to mapOf("type" to "github_repos"))) { result ->
            listingRepos = listingRepos - serverID
            val answer = result.getOrNull()
            when {
                answer == null -> repoErrors = repoErrors + (serverID to (result.coreError?.message ?: ""))
                answer.string("type") == "repos" -> {
                    repos = repos + (serverID to answer.objects("repos").map(::Repo))
                    reposListed[serverID] = Time.now()
                }
                else -> {
                    repos = repos - serverID
                    heardGitHub(answer, serverID)
                }
            }
        }
    }

    /** Makes the project and opens a thread in it. The panel waits, so that a name that is taken can be changed or its folder taken up. */
    fun newProject(name: String, serverID: String) {
        if (addingProject != null) return
        addingProject = AddingProject(serverID, name)
        panelNotice = null
        projectTaken = null
        val request = mapOf("type" to "new_project", "name" to name, "ask_when_taken" to true)
        add(request, serverID, arrived = { project ->
            addingProject = null
            openThread(project)
        }, taken = { taken ->
            addingProject = null
            if (panel == null) errorMessage = taken.message(server(serverID)?.home ?: "") else projectTaken = taken
        }, failed = { error ->
            addingProject = null
            if (panel == null) alert(error) else panelNotice = error.message
        })
    }

    /** Opens a thread in the project that has the name a new one would have had. */
    fun openTakenProject() {
        val project = project(projectTaken?.projectID) ?: return
        projectTaken = null
        openThread(project)
    }

    /** Adds the folder a new project would have had as a project, and opens a thread in it. */
    fun addTakenFolder() {
        val taken = projectTaken ?: return
        projectTaken = null
        addProject(taken.serverID, taken.path)
    }

    /** Clones the repository, into `folder` when it says, while the toast over the thread says so, and opens a thread in it once it is there. Someone who has gone elsewhere meanwhile is offered the thread instead. */
    fun clone(repo: String, serverID: String, folder: String? = null) {
        val server = server(serverID)
        val place = server?.shownProjectsFolder ?: "~/projects"
        val into = if (folder == null) place else "$place/$folder"
        val on = server?.let { " on ${it.shortName}" } ?: ""
        show(Toast(title = "Cloning $repo", description = "Into $into$on", pending = true))
        threadsShown += 1
        val from = selection
        val request = mapOf("type" to "clone_repo", "repo" to repo, "folder" to folder, "ask_when_taken" to true).filterValues { it != null }
        add(request, serverID, arrived = { project ->
            if (selection != from) return@add show(Toast(title = "Cloned $repo", description = project.path, projectID = project.id))
            show(Toast(title = "Cloned $repo", description = project.path))
            openThread(project)
        }, taken = { taken ->
            val description = "${shortenedFolder(taken.path, server?.home ?: "")} is another repository."
            show(Toast(title = "Couldn't clone $repo", description = description, failed = true, cloneAgain = CloneAgain(repo, serverID, taken.freeName)))
        }, failed = { error ->
            show(Toast(title = "Couldn't clone $repo", description = error.message, failed = true))
        })
    }

    /** Clones the repository a toast offers again, into the free folder it names. */
    fun cloneAgain() {
        val again = toast?.cloneAgain ?: return
        toast = null
        clone(again.repo, again.serverID, again.folder)
    }

    private fun add(request: Map<String, Any?>, serverID: String, arrived: (Project) -> Unit, taken: (ProjectTaken) -> Unit, failed: (CoreError) -> Unit) {
        core.send("request", mapOf("server_id" to serverID, "request" to request)) { result ->
            val answer = result.getOrNull() ?: return@send failed(result.coreError!!)
            ProjectTaken.of(answer, serverID)?.let { return@send taken(it) }
            projectsAdded += 1
            awaitedProject = answer.string("project_id") to arrived
            openAwaitedProject()
        }
    }

    /** Does what was planned for the project that was just made, once the server has told about it. */
    private fun openAwaitedProject() {
        val (id, arrived) = awaitedProject ?: return
        val project = project(id) ?: return
        awaitedProject = null
        arrived(project)
    }

    // Branches

    /** Whether a turn is running in the project's folder, which is when its branch can't be switched. */
    fun isWorking(project: Project): Boolean {
        val working = { thread: ThreadInfo -> thread.projectID == project.id && thread.running && thread.cwd == project.path }
        return threads.values.any(working) || startedThreads.values.any(working)
    }

    /** Whether the project's server is new enough to start threads in worktrees of their own. */
    fun canUseWorktrees(project: Project): Boolean =
        project.branch != null && project.git?.hasCommit != false && (server(project.serverID)?.protocolVersion ?: 0) >= 6

    /** Whether the open draft starts its thread in a new worktree. */
    val draftUsesWorktree: Boolean
        get() {
            val draft = selectedDraft ?: return false
            val project = project(draft.projectID) ?: return false
            return draft.worktree == true && canUseWorktrees(project)
        }

    /** The branch the open draft's worktree starts from: the one picked, the one picked last in its project, or the default one. */
    val draftBase: String?
        get() {
            val draft = selectedDraft ?: return null
            val project = project(draft.projectID) ?: return null
            return draft.base ?: Preferences.string("new.base-${project.id}") ?: project.git?.defaultBranch ?: project.branch
        }

    /** The project and the base of the open draft's worktree, when its thread starts in one. */
    val draftWorktreeKey: String?
        get() {
            if (!draftUsesWorktree) return null
            val projectID = selectedDraft?.projectID ?: return null
            val base = draftBase ?: return null
            return "$projectID $base"
        }

    /** What the open draft's worktree starts at: its base, or the remote's when that has commits the local one lacks. */
    val draftStart: String?
        get() {
            val base = draftBase ?: return null
            return draftWorktreeKey?.let { worktreeStarts[it] } ?: base
        }

    /** Asks the project's server what the open draft's worktree would start at. With `fetch` the remote is asked first, and a fetch that fails is said. */
    fun readWorktreeStart(fetch: Boolean) {
        val key = draftWorktreeKey ?: return
        val base = draftBase ?: return
        val project = project(selectedDraft?.projectID) ?: return
        if ((server(project.serverID)?.protocolVersion ?: 0) < 13) return
        val request = mapOf("type" to "worktree_start", "project_id" to project.id, "base" to base, "fetch" to fetch)
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            val answer = result.getOrNull() ?: return@send
            worktreeStarts = worktreeStarts + (key to answer.string("start"))
            val problem = answer.optionalString("problem") ?: return@send
            show(Toast(checkoutID = project.checkoutID, title = "Couldn't fetch $base", description = problem, failed = true))
        }
    }

    /** The open draft's base, when its worktree would start from the remote's instead, which has commits the local one lacks. */
    val draftBaseToPull: String?
        get() {
            val base = draftBase ?: return null
            val start = draftStart ?: return null
            val project = project(selectedDraft?.projectID) ?: return null
            if (start == base || (server(project.serverID)?.protocolVersion ?: 0) < 20) return null
            return base
        }

    val pullingDraftBase: Boolean get() = draftWorktreeKey?.let { it in pullingBases } ?: false

    /** Brings the open draft's local base up to the remote's, for its worktree to start from it. */
    fun pullDraftBase() {
        val key = draftWorktreeKey ?: return
        val base = draftBaseToPull ?: return
        val project = project(selectedDraft?.projectID) ?: return
        if (key in pullingBases) return
        pullingBases = pullingBases + key
        toast = null
        val request = mapOf("type" to "update_base", "project_id" to project.id, "base" to base)
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            pullingBases = pullingBases - key
            val answer = result.getOrNull()
            if (answer != null) {
                worktreeStarts = worktreeStarts + (key to answer.string("start"))
                show(Toast(checkoutID = project.checkoutID, title = "Pulled $base"))
            } else {
                show(Toast(checkoutID = project.checkoutID, title = "Couldn't pull $base", description = result.coreError?.message, failed = true))
            }
        }
    }

    fun setDraftWorktree(worktree: Boolean) {
        updateDraft { it.copy(worktree = worktree) }
        readGit(fetch = true)
    }

    fun setDraftBase(branch: String) {
        updateDraft { it.copy(base = branch) }
        val projectID = selectedDraft?.projectID ?: return
        Preferences.set("new.base-$projectID", branch)
    }

    /** Whether the project's server is new enough to list and switch branches, and still the account's. */
    fun canSwitchBranches(project: Project): Boolean =
        project.branch != null && !isRemoved(project.serverID) && (server(project.serverID)?.protocolVersion ?: 0) >= 3

    /** Opens the branch picker at once, on the branches last listed or on placeholders, and lists them again. */
    fun showBranches(project: Project) {
        listedBranches = knownBranches[project.id]?.let { Result.success(it) }
        branchesProjectID = project.id
        showsBranches = true
        listBranches(project)
    }

    /** Lists the branches of the project the composer is on before the picker is opened. */
    private fun listComposerBranches() {
        val project = composerProject ?: return
        if (canSwitchBranches(project)) listBranches(project)
    }

    private fun listBranches(project: Project) {
        val request = mapOf("type" to "branches", "project_id" to project.id)
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            val listed = result.map { answer -> answer.objects("branches").map(::Branch) }
            listed.getOrNull()?.let { knownBranches[project.id] = it }
            if (branchesProjectID != project.id || !showsBranches) return@send
            listedBranches = listed
        }
    }

    /** Checks the branch out in the project's folder, making it first if asked to. `done` gets what went wrong, if anything. */
    fun switchBranch(project: Project, name: String, create: Boolean, done: (String?) -> Unit) {
        val request = mapOf("type" to "switch_branch", "project_id" to project.id, "branch" to name, "create" to create)
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            done(result.coreError?.message)
        }
    }

    // Git

    /** Whether the project's server is new enough to commit, push and open pull requests, and still the account's. */
    fun canUseGit(project: Project): Boolean = !isRemoved(project.serverID) && (server(project.serverID)?.protocolVersion ?: 0) >= 4

    /** Whether the project's folder is no git repository and its server, still the account's, can make it one. */
    fun canInitializeGit(project: Project): Boolean =
        !isRemoved(project.serverID) && !project.noProject && project.branch == null && project.git == null && (server(project.serverID)?.protocolVersion ?: 0) >= 16

    fun initializeGit(project: Project) {
        if (project.id in initializingGit) return
        initializingGit = initializingGit + project.id
        val request = mapOf("type" to "init_repository", "project_id" to project.id)
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            initializingGit = initializingGit - project.id
            alert(result)
        }
    }

    /** Has the server read the repository git works in from here again, which the project then arrives with. With `fetch` the remote is asked first, and a fetch that fails is said. */
    private fun readGit(fetch: Boolean = false, done: ((List<ChangedFile>) -> Unit)? = null) {
        if (fetch) listComposerBranches()
        val project = gitProject ?: return
        val request = buildMap<String, Any?> {
            put("type", "git_status")
            put("project_id", project.id)
            put("fetch", fetch)
            selectedThread?.let { put("thread_id", it.id) }
        }
        core.send("request", mapOf("server_id" to project.serverID, "request" to request)) { result ->
            val answer = result.getOrNull()
            if (answer != null) {
                answer.optionalString("problem")?.let { problem ->
                    show(Toast(checkoutID = project.checkoutID, title = "Couldn't fetch from the remote", description = problem, failed = true))
                }
                done?.invoke(answer.objects("files").map(::ChangedFile))
            } else if (done != null) {
                // Only said when the user is waiting for the answer.
                alert(result)
            }
        }
    }

    /** What the run in the project's checkout is at, started here or from another client. */
    fun gitStage(project: Project): GitStage? {
        gitStages[project.checkoutID]?.let { return it }
        val thread = selectedThread ?: return null
        return if (thread.projectID == project.id) thread.gitStage else null
    }

    /** What a run starts with, until your server says what it is at. */
    private fun firstStage(action: String, project: Project, written: Boolean): GitStage = when (action) {
        "pull" -> GitStage.Pull
        "push" -> GitStage.Push
        "create_pr" -> {
            val pushes = project.gitControl?.menu?.any { it.action == "push" && it.reason == null } ?: false
            if (pushes) GitStage.Push else GitStage.PullRequestText
        }
        else -> if (written) GitStage.Commit else GitStage.Message
    }

    /** What a tap on the git button does: the one action the repository calls for, at once. */
    fun runQuickGit(project: Project) {
        val quick = project.gitControl?.quick ?: return
        if (gitStage(project) != null) return
        quick.url?.let { return showPullRequest(it) }
        val action = quick.action ?: return show(Toast(checkoutID = project.checkoutID, title = quick.hint ?: quick.label))
        startGit(action, project, quick.confirm)
    }

    /** What a pick from the menu does: a commit opens its sheet, the others happen at once. */
    fun chooseGit(item: GitMenuItem, project: Project) {
        if (item.reason != null || gitStage(project) != null) return
        if (item.action != "commit") return startGit(item.action, project, item.confirm)
        // A sheet takes its size from what it opens with, so the files come first.
        readGit { files ->
            gitFiles = files
            committingProject = project
        }
    }

    /** Runs the action, after asking where when it would push from the default branch. */
    private fun startGit(action: String, project: Project, confirm: GitConfirm?) {
        if (confirm == null) return runGit(action, project)
        pendingGit = PendingGit(project, action, confirm)
    }

    /** Carries on with the action that waited, on the default branch or on a branch made for it. */
    fun confirmGit(pending: PendingGit, onNewBranch: Boolean) {
        runGit(pending.action, pending.project, pending.message, pending.paths, onNewBranch)
    }

    /** Has the project's server carry the action out. It writes the commit message when there is none, and the pull request. What it did, or what git refused, shows under the button. */
    fun runGit(action: String, project: Project, message: String? = null, paths: List<String> = emptyList(), newBranch: Boolean = false) {
        val checkoutID = project.checkoutID
        if (gitStage(project) != null) return
        gitStages = gitStages + (checkoutID to firstStage(action, project, written = !message.isNullOrEmpty() && !newBranch))
        toast = null
        val command = buildMap<String, Any?> {
            put("server_id", project.serverID)
            put("project_id", project.id)
            put("action", action)
            put("paths", paths)
            put("new_branch", newBranch)
            if (!message.isNullOrEmpty()) put("message", message)
            selectedThread?.let { if (it.projectID == project.id) put("thread_id", it.id) }
        }
        core.send("git_run", command) { result ->
            gitStages = gitStages - checkoutID
            val done = result.getOrNull()
            if (done != null) {
                show(Toast(
                    checkoutID = checkoutID, title = done.string("title"), description = done.optionalString("description"),
                    url = done.optionalString("url"), next = done.optionalString("next"),
                ))
            } else {
                show(Toast(checkoutID = checkoutID, title = "Git stopped", description = result.coreError?.message, failed = true))
            }
        }
    }

    /** A quiet line that goes away by itself, as dictation's note that its cleanup didn't run. */
    fun notice(text: String) = show(Toast(title = text))

    /** What worked goes away by itself; what failed or is still under way stays until it is closed or replaced. */
    internal fun show(toast: Toast, lastingMillis: Long = 10_000) {
        this.toast = toast
        if (toast.failed || toast.pending) return toastCountdown.cancel()
        toastCountdown.start(lastingMillis) { if (this.toast == toast) this.toast = null }
    }

    /** Says what a shortcut did for a moment, beside whatever toast is up. */
    internal fun flash(notice: Notice) {
        this.notice = notice
        noticeCountdown.start(1_500) { this.notice = null }
    }

    fun dismissNotice() {
        notice = null
    }

    /** Dismisses the toast or the notice only while it is still the showing `serial` names. */
    fun dismissToast(serial: Long) {
        if (toast != null && toastSerial == serial) dismissToast()
    }

    fun dismissNotice(serial: Long) {
        if (notice != null && noticeSerial == serial) dismissNotice()
    }

    /** Stops the toasts going away by themselves while `holder` holds them, and lets them go on with the time they had left once nothing does. */
    fun holdToasts(held: Boolean, holder: String) {
        if (held) toastHolds.add(holder) else toastHolds.remove(holder)
        toastCountdown.hold(toastHolds.isNotEmpty())
        noticeCountdown.hold(toastHolds.isNotEmpty())
    }

    /** Shows an alert of another thread inside the client, unless what failed or is still under way has the toast. */
    private fun present(alert: PushedAlert, serverName: String) {
        if (toast?.let { it.failed || it.pending } == true) return
        val told = AlertToast(alert.kind, ThreadLink(alert.serverID, alert.threadID), alert.project, serverName)
        show(Toast(title = alert.threadTitle, alert = told), lastingMillis = 6_000)
    }

    fun dismissToast() {
        toast?.serverID?.let { dismissedOutages.add(it) }
        toast = null
    }

    /** The action a toast says comes next, like the push after a commit. */
    fun runNextGit() {
        val toast = toast ?: return
        val next = toast.next ?: return
        val project = gitProject ?: return
        if (project.checkoutID != toast.checkoutID) return
        val confirm = project.gitControl?.menu?.firstOrNull { it.action == next }?.confirm
        this.toast = null
        startGit(next, project, confirm)
    }

    /** Opens a thread in the project a toast is about. */
    fun openToastProject() {
        val project = project(toast?.projectID) ?: return
        toast = null
        openThread(project)
    }

    /** What the agents spent on the connected `servers`, or all of them, in the last `buckets` spans of `bucketSeconds`, by this device's clock. `kept` answers at once with what was last read. */
    fun loadUsage(bucketSeconds: Int, buckets: Int, kept: Boolean, servers: Set<String>?, reply: (Result<UsageReport>) -> Unit) {
        val command = buildMap<String, Any?> {
            put("bucket_secs", bucketSeconds)
            put("buckets", buckets)
            put("utc_offset_secs", TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000)
            put("kept", kept)
            servers?.let { put("servers", it.toList()) }
        }
        core.send("usage", command, read = { UsageReport(it) }, reply = reply)
    }

    /** What was done on the connected `servers`, or all of them, in the last `buckets` spans of `bucketSeconds`, by this device's clock. `kept` answers at once with what was last read. */
    fun loadActivity(bucketSeconds: Int, buckets: Int, kept: Boolean, servers: Set<String>?, reply: (Result<ActivityReport>) -> Unit) {
        val command = buildMap<String, Any?> {
            put("bucket_secs", bucketSeconds)
            put("buckets", buckets)
            put("utc_offset_secs", TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000)
            put("kept", kept)
            servers?.let { put("servers", it.toList()) }
        }
        core.send("activity", command, read = { ActivityReport(it) }, reply = reply)
    }

    /** How much of their plans the agents' accounts on the connected `servers`, or all of them, have used, as the servers read it now. `kept` answers at once with what was last read. */
    fun loadLimits(kept: Boolean, servers: Set<String>?, reply: (Result<LimitsReport>) -> Unit) {
        val command = buildMap<String, Any?> {
            put("kept", kept)
            servers?.let { put("servers", it.toList()) }
        }
        core.send("limits", command, read = { LimitsReport(it) }, reply = reply)
    }

    /** Picks the model and effort a writer of the server runs; without either, the server picks. An effort the new model doesn't take goes back to automatic. */
    fun setWriter(purpose: WriterPurpose, model: String?, effort: String?, server: Server) {
        val takes = server.writerModels.firstOrNull { it.id == model }?.writerEfforts?.contains(effort) ?: false
        val command = buildMap<String, Any?> {
            put("server_id", server.id)
            put("purpose", purpose.raw)
            model?.let { put("model", it) }
            if (effort != null && takes) put("effort", effort)
        }
        core.send("set_writer", command) { alert(it) }
    }

    /** Says how the server's writer names branches. Without instructions the server goes back to its own. */
    fun setBranchInstructions(instructions: String?, server: Server) {
        core.send("set_branch_instructions", buildMap { put("server_id", server.id); instructions?.let { put("instructions", it) } }) { alert(it) }
    }

    /** Has the server name its branches its own way again. */
    fun resetBranchNames(server: Server) {
        core.send("reset_branch_names", mapOf("server_id" to server.id)) { alert(it) }
    }

    /** Has the server end the names of the branches it makes with random characters. */
    fun setRandomBranchSuffix(enabled: Boolean, server: Server) {
        core.send("set_random_branch_suffix", mapOf("server_id" to server.id, "enabled" to enabled)) { alert(it) }
    }

    /** Sets the shell script that runs in every new worktree of the project, or takes it away. */
    fun setSetup(project: Project, script: String) {
        val change = buildMap<String, Any?> {
            put("type", "set_project_setup")
            put("project_id", project.id)
            if (script.isNotBlank()) put("script", script)
        }
        request(project.serverID, change)
    }

    fun removeProject(project: Project) = request(project.serverID, mapOf("type" to "remove_project", "project_id" to project.id))

    /** Makes an image on the project's server its icon. Without one, the project goes back to the icon found in its folder. */
    fun setIcon(project: Project, path: String?) {
        val command = buildMap<String, Any?> {
            put("server_id", project.serverID)
            put("project_id", project.id)
            path?.let { put("path", it) }
        }
        core.send("set_project_icon", command) { alert(it) }
    }

    // Settings

    fun openSettings(section: SettingsSection = SettingsSection.General, target: String? = null) {
        if (!account.signedIn) return
        showsUsage = false
        settings = section
        settingsTarget = target
    }

    /** Opens the group the settings' search found and lights it. */
    fun openFoundSetting(entry: SettingsEntry) = openSettingsLit(entry.section, entry.id)

    /** Opens the settings at the group or item `target`, scrolled to it, and lights it. */
    fun openSettingsLit(section: SettingsSection, target: String) {
        openSettings(section, target)
        settingsLight.light(target)
    }

    fun closeSettings() {
        settings = null
        settingsTarget = null
        settingsQuery = ""
        settingsLight.clear()
    }

    fun openUsage() {
        if (!account.signedIn) return
        closeSettings()
        showsUsage = true
        usage.start(this)
    }

    /** What the back gesture does when nothing else claims it: leaves a route, leaves a chat's file for where it was opened from, restores the maximized right panel, or hides a right panel that only has its blank tab. Nothing while the command panel, the viewer or the branches have it. */
    val escapes: (() -> Unit)?
        get() {
            if (find.active) return { closeFind() }
            if (panel != null || viewing != null || expandedPage != null || showsBranches) return null
            if (settings != null || showsUsage || newBot != null) return { closeRoute() }
            if (shownPage != null) return { closePage() }
            if (selectedChat && rightPanel.isOpen && rightPanel.tabs.detail != null) return { rightPanel.showFiles() }
            if (rightPanel.isMaximized) return { rightPanel.toggleMaximized() }
            if (rightPanel.isOpen && rightPanel.tabs.isBlank) return { rightPanel.isOpen = false }
            return null
        }

    /** Leaves the settings or the usage for the threads. */
    fun closeRoute() {
        closeSettings()
        showsUsage = false
        newBot = null
    }

    // Command panel

    fun openPanel(page: PanelPage) {
        if (!account.signedIn || (servers.isEmpty() && removedServers.isEmpty())) return
        panel = page
        readGitHubOfServers()
    }

    fun readGitHubOfServers() {
        for (server in servers) {
            if (server.state != Server.State.Connected || !startsProjects(server)) continue
            if (github[server.id] == null) GitHubState.of(Preferences.string("github-${server.id}"))?.let { github = github + (server.id to it) }
            readGitHub(server.id)
        }
    }

    fun closePanel() {
        if (panel == null) return
        panel = null
        panelNotice = null
        projectTaken = null
        composerFocus += 1
    }

    /** Goes to another page of the open command panel. */
    fun goToPanelPage(page: PanelPage) {
        if (panel == null) return openPanel(page)
        panel = page
    }

    // Threads

    fun select(new: Selection) {
        lastSelection = null
        selectionAsked = false
        showsUsage = false
        val reopens = selectedThread != null && openThreadID == null
        newBot = null
        if (new == selection && !reopens) return
        closeFind()
        openThreadID?.let {
            if (activity.running) keepFollowUp(it)
            transcript.leave { place -> keepPlace(place, it) }
            core.send("close_thread", json("thread_id" to it))
            threadMedia -= it
            threadHighlights -= it
            openThreadID = null
        }
        val left = selectedDraft
        selection = new
        if (new != revealedThreadID?.let { Selection.Thread(it) }) revealedThreadID = null
        steppedTo = null
        // A draft that only has a terminal open keeps it, for the next new thread to take up.
        if (left != null && preview(left) == null && !isSending(left) && rightPanel.terminals(left.id).isEmpty()) removeDraft(left.id)
        openedDraftPreview = selectedDraft?.let(::preview)
        activity = Activity()
        transcriptIsEmpty = true
        transcriptIsLoading = false
        rightPanel.turns = emptyList()
        rightPanel.showAgents()
        agents = emptyList()
        val thread = (new as? Selection.Thread)?.let { anyThread(it.id) }
        if (thread == null) {
            transcript.begin(null)
            showSendingMessage()
            ensureDraftProject()
            readGit(fetch = true)
            refreshComposerModels()
            return
        }
        open(thread)
    }

    /** Has the core open the transcript of the thread, or of its agent, where it was left. */
    fun keepPlace(place: TranscriptPlace?, threadID: String, agentID: String? = null) {
        core.send("keep_place", mapOf("thread_id" to threadID, "agent_id" to agentID, "at" to place?.json))
    }

    /** A draft whose first message is still on its way shows it as it was sent. */
    private fun showSendingMessage() {
        val sending = selectedDraft?.let { sendingDrafts[it.id] } ?: return
        activity = sending.activity
        transcript.changeActivity(activity)
        transcript.setPending(sending.text, sending.attachments, collapsible = collapsesOnItsWay(sending.text))
        transcriptIsEmpty = false
    }

    private fun open(thread: ThreadInfo) {
        openThreadID = thread.id
        AlertNotifications.cancel(context, thread.id)
        activity = Activity.of(thread)
        transcript.begin(thread.id, keepingRows = true)
        transcriptIsEmpty = transcript.isEmpty
        showOutboxPending()
        core.openThread(thread.serverID, thread.id, OPENING_WAIT_MILLIS) { result ->
            if (result.isFailure && transcript.threadID == thread.id) {
                transcript.dropKeptRows(failed = true)
                showWhatLoaded()
            }
        }
        main.postDelayed({ showLoading(thread.id) }, KEEPS_ROWS_FOR_MILLIS)
        core.send("mark_seen", json("thread_id" to thread.id))
        readGit(fetch = true)
    }

    private fun showLoading(threadID: String) {
        if (transcript.threadID != threadID || !transcript.isLoading) return
        transcript.dropKeptRows()
        transcriptIsLoading = true
    }

    /** Assigns only what changes: rows arrive many times a second. */
    private fun showWhatLoaded() {
        val isEmpty = transcript.isEmpty
        if (transcriptIsEmpty != isEmpty) transcriptIsEmpty = isEmpty
        if (transcriptIsLoading && !transcript.isLoading) transcriptIsLoading = false
    }

    /** What the new thread button does: with one project there is nothing to pick and the draft opens at once, without one it starts without a project, and with more the panel asks which. */
    fun newThread() {
        val picked = pickableProjects.filter { !it.noProject }
        if (picked.size <= 1) return startNewThread(picked.firstOrNull() ?: preferredCopy(Project.NO_PROJECT_KEY))
        openPanel(PanelPage.Projects)
    }

    /** Opens an empty draft. The one that was open stays in the sidebar if something was written in it. */
    fun startNewThread(project: Project? = null) {
        openEmptyDraft()
        if (project != null && startsThreads(project)) setNewThreadProject(project.id)
        threadsShown += 1
    }

    /** Opens the thread a toast says started, or the draft it is still sent from. */
    fun openToastThread() {
        val id = toast?.threadID ?: return
        toast = null
        if (anyThread(id) != null) return show(Selection.Thread(id))
        if (threadDrafts.any { it.id == id }) show(Selection.Draft(id))
    }

    /** Whether a thread can start in the project: it is one of the account's servers'. */
    fun startsThreads(project: Project?): Boolean {
        project ?: return false
        return !isRemoved(project.serverID)
    }

    /** Opens a draft of a new thread that goes on from the open one, whose server was removed, in its project on a server that has it, or else in "No project". */
    fun continueOnAnotherServer() {
        val thread = selectedThread ?: return
        if (!isRemoved(thread.serverID)) return
        val from = ContinuedThread(thread.serverID, thread.id, thread.title)
        startNewThread(continuation(project(thread.projectID)) ?: preferredCopy(Project.NO_PROJECT_KEY))
        updateDraft { it.copy(from = from) }
        composerFocus += 1
    }

    /** The removed server's project on a server that has it: the same repository, or else a folder of the same name, for an older copy that doesn't say its repository. */
    private fun continuation(project: Project?): Project? {
        if (project == null) return null
        preferredCopy(project.key)?.let { return it }
        val named = projects.firstOrNull { !isRemoved(it.serverID) && it.name == project.name } ?: return null
        return preferredCopy(named.key)
    }

    /** The open draft starts a thread of its own, not one that goes on from a removed server's. */
    fun dropContinuation() = updateDraft { it.copy(from = null) }

    /** Opens a thread or a draft and brings it to the front. */
    fun show(selection: Selection) {
        select(selection)
        threadsShown += 1
    }

    /** Opens the thread and brings its row into sight in the sidebar. */
    fun reveal(threadID: String) {
        show(Selection.Thread(threadID))
        revealedThreadID = threadID
    }

    /** Opens the thread a notification or a widget is about, over the settings, the usage, a bot's page or a panel that covers it, or once it is known. */
    fun openThread(link: ThreadLink, compose: Boolean = false) {
        closeRoute()
        if (compose) composeAsked = link.threadID
        if (anyThread(link.threadID) == null) {
            lastSelection = link.threadID
            selectionAsked = true
            return
        }
        selectionAsked = false
        openPage?.let { leavePage(it) }
        botOfChat(link.threadID)?.let { leftPages.remove(it.id) }
        editingBotID = null
        if (Platform.panelCoversThread || rightPanel.isMaximized) rightPanel.isOpen = false
        reveal(link.threadID)
        anyThread(link.threadID)?.let { thread -> thread.dialogs.firstOrNull()?.let { openScreen(it, thread) } }
    }

    /** Opens the thread's server's screen in the panel, zoomed in on the dialog. */
    fun openScreen(dialog: ScreenDialog, thread: ThreadInfo) {
        screen.focus[thread.serverID] = ScreenFocus(dialog.area)
        rightPanel.open(PanelTab.Screen)
    }

    /** Opens the thread's server's screen, on the dialog that is open there if there is one. */
    fun openScreen(threadID: String) {
        val thread = anyThread(threadID)
        val dialog = thread?.dialogs?.firstOrNull() ?: return rightPanel.open(PanelTab.Screen)
        openScreen(dialog, thread)
    }

    /** The dialogs open on the screen aren't the thread's: it stops showing and waiting on them. */
    fun dismissDialogs(thread: ThreadInfo) {
        for (dialog in thread.dialogs) {
            val shown = anyThread(thread.id) ?: return
            update(shown, mapOf("dismissed_dialog" to dialog.id)) { it.copy(dialogs = it.dialogs.filter { open -> open.id != dialog.id }) }
        }
    }

    /** Clears the thread's goal, which stops its agent while it works towards it, or puts away one that ended. */
    fun clearGoal(thread: ThreadInfo) {
        val consequence = thread.goal?.consequence ?: return clearGoalNow(thread.id)
        clearingGoal = ClearGoalQuestion(thread.id, consequence)
    }

    /** Stops the agent too, while it works towards the goal. */
    fun clearGoalNow(threadID: String) {
        val thread = anyThread(threadID) ?: return
        update(thread, mapOf("clear_goal" to true)) { it.copy(goal = null) }
    }

    /** Takes back the move that waits for the thread's turn to end. */
    fun keepHere(thread: ThreadInfo) = update(thread, mapOf("keep_here" to true)) { it.copy(moving = null) }

    /** Opens the thread that moved while it was open on the server it moved to, with what was written and attached in the meantime. */
    private fun goOnThere(thread: ThreadInfo, moved: MovedThread) {
        drafts[thread.id]?.let {
            setText(it, moved.threadID)
            setText("", thread.id)
        }
        attachmentsByKey[thread.id]?.let {
            attachmentsByKey = attachmentsByKey - thread.id + (moved.threadID to it)
            upload(it, moved.serverID)
        }
        openThreadOn(moved.serverID, moved.threadID)
    }

    /** Opens the thread a message's link names: a side chat beside its thread, any other thread in the open one's place. */
    fun openLinkedThread(url: String) {
        val link = chatLink(url) ?: ThreadLink.of(url) ?: return
        val thread = anyThread(link.threadID) ?: return run { errorMessage = "That thread isn't on any of your servers." }
        closeRoute()
        if (thread.sideChatOf != null) return openSideChat(thread.id)
        reveal(thread.id)
        if (Platform.panelCoversThread || rightPanel.isMaximized) rightPanel.isOpen = false
    }

    /** Opens the file a reply's chip points at in the panel, showing its lines. */
    fun openLinkedFile(file: ChipFile, botID: String? = null) = rightPanel.openFile(file.path, file.line, file.endLine, botID.takeIf { selectedGroup != null })

    /** Whether the client is in front with the thread on screen, where a notification of it would only repeat it. */
    fun showsThread(id: String): Boolean =
        Platform.isActive && selection == Selection.Thread(id) && settings == null && !showsUsage

    /** Where the client goes when what was open is gone. */
    internal fun openEmptyDraft() = select(Selection.Draft(emptyDraft().id))

    // Notifications

    fun changeNotifications(settings: NotificationSettings) {
        applyNotificationSettings(settings)
        core.send("set_notifications", json("settings" to settings.json))
    }

    private fun applyNotificationSettings(settings: NotificationSettings) {
        if (settings == notificationSettings) return
        val liveChanged = settings.live != notificationSettings.live
        notificationSettings = settings
        Pushes.settings = settings
        syncPush()
        if (liveChanged) Pushes.later { Pushes.work(context, emptyList()) }
    }

    /** Asks Firebase for the push token, which it gives again through `PushService` when it changes. */
    @Suppress("DEPRECATION")
    private fun registerForPushes() {
        runCatching {
            com.google.firebase.messaging.FirebaseMessaging.getInstance().token.addOnSuccessListener { token ->
                Pushes.tokenChanged(token)
                syncPush()
            }
        }
    }

    /**
     * Has the auth server push to this phone while the system lets it notify and the user wants
     * alerts or the ongoing activity, and stops it otherwise. The core sends the registration again
     * whenever the settings change, and until the auth server takes it.
     */
    fun syncPush() {
        val token = Pushes.token
        val wanted = account.signedIn && AlertNotifications.allowed(context) && (notificationSettings.notifies || notificationSettings.live)
        if (wanted && token != null) {
            if (pushSent == token) return
            pushSent = token
            Preferences.set(PUSH_REGISTERED_KEY, true)
            core.send("register_push", json("service" to json("kind" to "fcm"), "token" to token))
            return
        }
        if (!account.signedIn || !Preferences.bool(PUSH_REGISTERED_KEY)) return
        pushSent = null
        Preferences.set(PUSH_REGISTERED_KEY, false)
        core.send("unregister_push")
    }

    fun setNewThreadProject(id: String?) {
        moveDraft(id)
        uploadToComposerServer()
        readGit(fetch = true)
    }

    fun discard(draft: ThreadDraft) {
        if (isSending(draft)) return
        val index = threadDrafts.indexOfFirst { it.id == draft.id }
        if (index < 0) return
        val wasOpen = selection == Selection.Draft(draft.id)
        val removed = threadDrafts[index]
        threadDrafts = threadDrafts.toMutableList().also { it.removeAt(index) }
        saveThreadDrafts()
        showUndo(UndoNotice(UndoNotice.Kind.Discard(removed, index, wasOpen), emptyList(), "Discarded"))
        if (!wasOpen) return
        threadDrafts.lastOrNull { !isSending(it) }?.let { return select(Selection.Draft(it.id)) }
        listedThreads.firstOrNull()?.let { return select(Selection.Thread(it.id)) }
        openEmptyDraft()
    }

    val canSend: Boolean get() = canSend(ComposerScope.Main)

    fun canSend(scope: ComposerScope): Boolean {
        val server = composerServer(scope) ?: return false
        if (composerThread(scope)?.readOnly == true) return false
        // It goes along to the server the thread is on its way to, and is sent there.
        if (composerThread(scope)?.moving?.underWay == true) return false
        asking(scope)?.let { return server.state == Server.State.Connected && canGoOn(it) }
        if (server.state != Server.State.Connected) return false
        val key = composerKey(scope)
        if (scope is ComposerScope.SideChat) {
            if (anyThread(key) == null && outbox.any { it.threadID == key }) return false
        } else {
            if (sendingDrafts[key] != null) return false
            if (selectedThread == null && project(selectedDraft?.projectID) == null) return false
        }
        if (!attachments(scope).all { it.state == Attachment.State.Ready && it.serverID == server.id }) return false
        return hasMessage(scope)
    }

    /** Whether the composer holds something to send, whether or not it can be sent now. */
    val hasMessage: Boolean get() = hasMessage(ComposerScope.Main)

    fun hasMessage(scope: ComposerScope): Boolean = draft(scope).isNotBlank() || attachments(scope).isNotEmpty()

    /** Why a message with the composer's attachments can't be sent yet. */
    fun attachmentsHold(scope: ComposerScope): String? {
        val attachments = attachments(scope)
        if (attachments.any { it.state is Attachment.State.Failed }) return "Try the attachment that failed again, or remove it"
        return if (attachments.any { it.state != Attachment.State.Ready }) "Waiting for the attachments to upload" else null
    }

    /** Sends what the composer holds: the thread's or the draft's, or the side chat's. */
    fun send(scope: ComposerScope, alternate: Boolean = false) {
        if (scope is ComposerScope.SideChat) return sendInSideChat(scope, alternate)
        send(alternate)
    }

    /** Sends what is written in the side chat, with the files attached. Its first message starts it beside its parent, with the settings its composer shows. */
    private fun sendInSideChat(scope: ComposerScope.SideChat, alternate: Boolean) {
        asking(scope)?.let { return goOn(it) }
        if (!canSend(scope)) return
        val key = scope.threadID
        val settings = composerThread(scope) ?: return
        val text = draft(scope).trim()
        val attached = attachments(scope)
        val starts = anyThread(key) == null
        if (!starts && settings.canFork && Forks.asks(text)) return sendFork(text, attached, settings)
        val switchesTo = settings.pick?.switchesTo.takeIf { !starts }
        val steers = !starts && this.steers != alternate && switchesTo == null
        val command = buildMap<String, Any?> {
            put("server_id", settings.serverID)
            put("thread_id", key)
            put("text", text)
            put("attachments", attached.mapNotNull { it.path })
            put("shown", OutgoingMessage.shown(attached.map { it.attached }, null))
            put("now", steers)
            if (starts) {
                put("side_chat_of", settings.id)
                put("new_thread", sideChats.newThread(key, settings))
            }
        }
        setText("", key)
        attachmentsByKey = attachmentsByKey - key
        val shown = attached.map { it.attached }
        sideChats.sending(key, text, shown, queued = !starts && composerActivity(scope).running && !steers, switchesTo)
        core.send("send", command) { result ->
            val error = result.coreError ?: return@send
            alert(error)
            val written = AttachmentMarks.after(attached.map { it.markedName }, written(key).trim(), attachmentNames(key))
            setText(if (written.isEmpty()) text else "$text\n\n$written", key)
            val back = attached + attachmentsByKey[key].orEmpty()
            if (back.isNotEmpty()) attachmentsByKey = attachmentsByKey + (key to back)
            sideChats.unsent(key)
        }
    }

    /** What opens the place to go on to from the open thread or draft, worked out before it is left. */
    private fun goingOn(next: AfterSending): (() -> Unit)? {
        if (next == AfterSending.Stay) return null
        val open = selectedThread
        val sent = selectedDraft
        val project = if (open != null && isChat(open.id)) null else composerProject?.let { preferredCopy(it.key) }
        val following = if (next == AfterSending.NextThread) ThreadInfo.following(open?.id, nextThreads) else emptyList()
        return fun() {
            val thread = following.firstNotNullOfOrNull { id -> anyThread(id)?.takeIf { it.isAwake } }
            if (thread != null) return show(Selection.Thread(thread.id))
            startNewThread(project)
            if (sent == null) return
            startLike(sent)
            if (openToast?.let { it.failed || it.pending } == true) return
            show(Toast(title = "Started in the background", threadID = sent.id), lastingMillis = 5_000)
        }
    }

    /** Has the open draft start in a worktree as `sent` did, from the same branch. */
    private fun startLike(sent: ThreadDraft) {
        val draft = selectedDraft ?: return
        val base = if (draft.projectID == sent.projectID) sent.base else draft.base
        if (draft.worktree == sent.worktree && draft.base == base) return
        updateDraft { it.copy(worktree = sent.worktree, base = base) }
        readGit(fetch = true)
    }

    /**
     * Sends what is written. While the agent works, an `alternate` message steers when the setting queues, and queues when it steers.
     * Once the core has it, the client goes on to `next`.
     */
    fun send(alternate: Boolean = false, next: AfterSending = AfterSending.Stay) {
        asking?.let { return goOn(it) }
        if (!canSend) return
        val written = draft
        val text = written.trim()
        val attached = attachments
        val key = draftKey
        val existing = selectedThread
        if (existing != null && canHaveSideChats(existing) && SideChats.asks(text)) return startSideChat(text, attached, existing)
        if (existing?.canFork == true && Forks.asks(text)) return sendFork(text, attached, existing)
        val command = mutableMapOf<String, Any?>("text" to text, "attachments" to attached.mapNotNull { it.path })
        // Another model can't join the turn that runs.
        val switchesTo = existing?.pick?.switchesTo
        val steers = existing != null && this.steers != alternate && switchesTo == null
        if (existing != null) {
            command["server_id"] = existing.serverID
            command["thread_id"] = existing.id
            command["now"] = steers
        } else {
            val draft = selectedDraft
            val project = project(draft?.projectID)
            val model = composerModel
            if (draft == null || project == null || model == null) {
                errorMessage = "No provider is installed. Install Claude Code, Codex, Antigravity or OpenCode on your server and try again."
                return
            }
            val settings = buildMap<String, Any?> {
                put("project_id", project.id)
                put("agent", model.agent.raw)
                put("model", composerContext?.model ?: model.id)
                put("agent_account", composerAccount?.id ?: model.agent.raw)
                put("access", draft.access.raw)
                composerEffort?.let { put("effort", it) }
                val base = draftBase
                if (draftUsesWorktree && base != null) put("worktree", mapOf("base" to base))
                draft.from?.let { put("from", mapOf("origin" to it.origin, "thread_id" to it.threadID)) }
                draftServerGroup?.let { put("server_group", it.id) }
                put("id", draft.id)
            }
            command["server_id"] = project.serverID
            command["new_thread"] = settings
            command["shown"] = OutgoingMessage.shown(attached.map { it.attached }, draft)
            val sending = SendingDraft(text, attached.map { it.attached }, attached.mapNotNull { it.path }, project.serverID, Time.now())
            setSending(draft.id, sending)
            if (workingShelf) revealedThreadID = draft.id
            activity = sending.activity
            transcript.changeActivity(activity)
        }
        if (existing != null) command["shown"] = OutgoingMessage.shown(attached.map { it.attached }, null)
        // Sending can move the thread in the sidebar.
        val goOn = goingOn(next)
        this.draft = ""
        attachmentsByKey = attachmentsByKey - key
        dropEmptyFollowUps()
        // The server queues what is sent while the agent works, unless the message steers it.
        val queued = existing != null && activity.running && !steers
        // Otherwise the message starts the agent, which shows at work under it at once, as it will
        // once the server has the message, so that the line doesn't push the message up then.
        if (existing != null && !activity.running && !activity.outOfReach) {
            val starting = activity.copy(running = true, startedAt = Time.now())
            activity = starting
            startedBySending = starting
            transcript.changeActivity(starting)
        }
        val shown = attached.map { it.attached }
        val known = shownSpans(text, written)
        transcript.setPending(text, shown, queued, known.orEmpty(), collapsesOnItsWay(text, queued), switchesTo)
        if (known == null) readSkillSpans(text) { spans, _ -> transcript.setPendingSkills(spans, text, shown, queued, switchesTo) }
        transcriptIsEmpty = false

        // The core keeps the message in its outbox until the server has it; `unsent` says if it won't be sent.
        core.send("send", command) { result ->
            val error = result.coreError
            if (error == null) {
                if (draftKey == key) goOn?.invoke()
                return@send
            }
            alert(error)
            if (existing == null) return@send unsend(key)
            // The message goes back to where it was written, wherever the client is now.
            setText(text, key)
            attachmentsByKey = if (attached.isEmpty()) attachmentsByKey - key else attachmentsByKey + (key to attached)
            if (draftKey != key) return@send
            transcript.setPending(null)
            transcriptIsEmpty = transcript.isEmpty
            stopStartedBySending()
        }
    }

    /** Starts a side chat of the open thread with what is written, and the files attached, and opens it. */
    fun sendAsSideChat() {
        val thread = selectedThread ?: return
        if (asking != null || !canSend || !canHaveSideChats(thread)) return
        startSideChat(draft.trim(), attachments, thread, typed = false)
    }

    /**
     * Starts a side chat of the thread with what was written and opens it: the whole message, or the question of a
     * `typed` `/side <question>` or `/btw <question>`. Without a question it opens empty, for one.
     */
    private fun startSideChat(text: String, attached: List<Attachment>, thread: ThreadInfo, typed: Boolean = true) {
        val key = thread.id
        draft = ""
        attachmentsByKey = attachmentsByKey - key
        val command = mapOf(
            "server_id" to thread.serverID, (if (typed) "thread_id" else "side_chat_of") to thread.id, "text" to text,
            "attachments" to attached.mapNotNull { it.path }, "shown" to OutgoingMessage.shown(attached.map { it.attached }, null),
        )
        core.send("send", command) { result ->
            val answer = result.getOrNull()
            if (answer == null) {
                alert(result)
                return@send putBack(key, text, attached.mapNotNull { it.path }, attached.map { it.attached }, thread.serverID)
            }
            val sideChat = answer.optionalString("thread_id")?.takeIf { answer.optionalString("side_chat_of") == thread.id } ?: return@send
            if (selection == Selection.Thread(thread.id)) sideChats.open(sideChat)
        }
    }

    /** Forks the thread with the `/fork` written in its composer and opens the fork. */
    private fun sendFork(text: String, attached: List<Attachment>, thread: ThreadInfo) {
        val key = thread.id
        setText("", key)
        attachmentsByKey = attachmentsByKey - key
        val command = mapOf(
            "server_id" to thread.serverID, "thread_id" to key, "text" to text,
            "attachments" to attached.mapNotNull { it.path }, "shown" to OutgoingMessage.shown(attached.map { it.attached }, null),
        )
        core.send("send", command) { result ->
            val answer = result.getOrNull()
            if (answer == null) {
                alert(result)
                return@send putBack(key, text, attached.mapNotNull { it.path }, attached.map { it.attached }, thread.serverID)
            }
            forks.open(answer)
        }
    }

    /** The core's outbox changed. After a restart it is what tells which drafts are being sent; an error a message met is shown once. */
    private fun applyOutbox(messages: List<OutgoingMessage>) {
        outbox = messages
        for (message in messages) {
            if (!message.startsThread || message.sideChatOf != null) continue
            if (sendingDrafts[message.threadID] != null || anyThread(message.threadID) != null) continue
            if (threadDrafts.none { it.id == message.threadID }) message.draft?.let { draft ->
                threadDrafts = threadDrafts + draft
                saveThreadDrafts()
            }
            setSending(message.threadID, SendingDraft.of(message))
            if (selection == Selection.Draft(message.threadID)) showSendingMessage()
        }
        openArrivedThreads()
        for (message in messages) {
            val error = message.error ?: continue
            if (alertedOutbox.add("${message.id}\n$error")) errorMessage = error
        }
        showOutboxPending()
        sideChats.showPending()
    }

    /** A message of the outbox reached its server. A draft's waits for its thread to arrive, which a server from before thread ids gives another id. */
    private fun messageSent(threadID: String, draftID: String?) {
        draftID ?: return
        if (threadID != draftID) awaitedThreads[threadID] = draftID
        openArrivedThreads()
    }

    /** A message of the outbox won't be sent: it goes back to where it was written, and the user is told why. */
    private fun messageUnsent(message: OutgoingMessage, error: String) {
        errorMessage = error
        sideChats.unsent(message.threadID)
        if (message.startsThread && message.sideChatOf == null) {
            if (sendingDrafts[message.threadID] == null) setSending(message.threadID, SendingDraft.of(message))
            return unsend(message.threadID)
        }
        putBack(message.threadID, message.text, message.paths, message.attachments, message.serverID)
        if (draftKey != message.threadID) return
        transcript.setPending(null)
        transcriptIsEmpty = transcript.isEmpty
        stopStartedBySending()
    }

    /** The message put back didn't start the agent: it no longer shows at work, unless its server said it is since. */
    private fun stopStartedBySending() {
        if (startedBySending != null && activity == startedBySending) activity = activity.copy(running = false, startedAt = null)
        startedBySending = null
        transcript.changeActivity(activity)
    }

    /** The open thread's newest message still in the outbox, on screen as it travels: after a restart, or once the thread's rows took the copy shown away before the server had it. */
    private fun showOutboxPending() {
        val threadID = (selection as? Selection.Thread)?.id ?: return
        if (transcript.threadID != threadID || transcript.pending.isNotEmpty()) return
        val message = outbox.lastOrNull { it.threadID == threadID && !it.startsThread } ?: return
        if (transcript.has(message.id)) return
        transcript.setPending(message.text, message.attachments, collapsible = collapsesOnItsWay(message.text))
        transcriptIsEmpty = false
    }

    /** Puts a draft's first message back in its composer, before what was written there since. */
    private fun unsend(draftID: String) {
        val sending = sendingDrafts[draftID] ?: return
        setSending(draftID, null)
        putBack(draftID, sending.text, sending.paths, sending.attachments, sending.serverID)
        if (draftKey != draftID) return
        transcript.setPending(null)
        transcriptIsEmpty = transcript.isEmpty
        activity = Activity()
        transcript.changeActivity(activity)
    }

    /** Puts a message back in the composer under `key`, before what was written and attached there since, whose marks count on from its files. */
    private fun putBack(key: String, text: String, paths: List<String>, shown: List<AttachedFile>, serverID: String) {
        val written = AttachmentMarks.after(paths.map(ServerPath::name), drafts[key].orEmpty().trim(), attachmentNames(key))
        setText(if (written.isEmpty()) text else "$text\n\n$written", key)
        val back = paths.zip(shown) { path, file -> Attachment.of(path, file, serverID) } + attachmentsByKey[key].orEmpty()
        attachmentsByKey = if (back.isEmpty()) attachmentsByKey - key else attachmentsByKey + (key to back)
    }

    /** Replaces the drafts whose threads the client now has with them. */
    private fun openArrivedThreads() {
        awaitedMove?.takeIf { anyThread(it) != null }?.let {
            awaitedMove = null
            reveal(it)
        }
        for (draft in threadDrafts) {
            val awaited = awaitedThreads.entries.firstOrNull { it.value == draft.id }?.key
            val thread = anyThread(draft.id) ?: awaited?.let(::anyThread) ?: continue
            awaited?.let { awaitedThreads.remove(it) }
            openNewThread(thread, draft.id)
        }
    }

    /** Replaces a draft with the thread its first message started. What was written or attached in the meantime stays in the composer, which is the thread's now. If the draft is still open, the thread opens in its place with the message kept on screen. */
    private fun openNewThread(thread: ThreadInfo, draftID: String) {
        val wasOpen = selection == Selection.Draft(draftID)
        setSending(draftID, null)
        threadDrafts = threadDrafts.filter { it.id != draftID }
        saveThreadDrafts()
        if (thread.id != draftID) {
            setText(drafts[draftID].orEmpty(), thread.id)
            setText("", draftID)
            attachmentsByKey[draftID]?.let { attachmentsByKey = attachmentsByKey - draftID + (thread.id to it) }
            rightPanel.move(draftID, thread.id)
        }
        if (!wasOpen) return
        selection = Selection.Thread(thread.id)
        openThreadID = thread.id
        transcript.adopt(thread.id)
        core.send("open_thread", json("server_id" to thread.serverID, "thread_id" to thread.id))
        core.send("mark_seen", json("thread_id" to thread.id))
    }

    // Images and videos

    /** The file of an image or a video the open thread shows. The core fetches it from the thread's server if this device doesn't have it. */
    fun media(id: String, done: (File?) -> Unit) = fetchMedia(id) { done(it.getOrNull()) }

    /** Whether a file of the open thread that couldn't be fetched can be asked for again: not from a removed server. */
    val fetchesAgain: Boolean get() = openThreadRemovedServer == null

    /** The file, or why it can't be had. */
    fun fetchMedia(id: String, done: (Result<File>) -> Unit) {
        val serverID = selectedThread?.serverID ?: composerServer?.id
            ?: return done(Result.failure(CoreError("That server isn't connected. Try again when it is back.")))
        core.send("media", json("server_id" to serverID, "media_id" to id)) { result ->
            done(result.mapCatching { value -> File(value.optionalString("path") ?: throw CoreError("Something went wrong.")) })
        }
    }

    fun cancelMedia(id: String) {
        core.send("cancel_media", json("media_id" to id))
    }

    fun refreshMediaStorage() {
        core.send("storage") { result ->
            val value = result.getOrNull() ?: return@send
            mediaStorage = MediaStorage(value.long("media_bytes"), value.long("media_limit"))
        }
    }

    /** Removes the images and videos kept on this device. The servers still have them. */
    fun clearMedia() {
        core.send("clear_media") { refreshMediaStorage() }
    }

    fun stop() {
        val thread = selectedThread ?: return
        stop(thread.id)
    }

    /** Stops the composer's thread: the open one, asking first while its agents work, or the side chat. */
    fun stop(scope: ComposerScope) {
        if (scope is ComposerScope.SideChat) return stopNow(scope.threadID)
        stop()
    }

    /** Stops the thread's agent, and the agents it started, asking first while those work. */
    fun stop(threadID: String) {
        val thread = anyThread(threadID) ?: return
        if (onRemovedServer(thread)) return
        val question = thread.children?.stopQuestion ?: return stopNow(threadID)
        stopping = StopQuestion(threadID, question)
    }

    fun stopNow(threadID: String) {
        val thread = anyThread(threadID) ?: return
        if (onRemovedServer(thread)) return
        request(thread.serverID, mapOf("type" to "stop", "thread_id" to thread.id))
    }

    /** The agent the open thread's agent started that shows in the thread's place, read only. */
    val shownAgent: AgentInfo?
        get() = rightPanel.shownAgent?.let { id -> agents.firstOrNull { it.id == id } }

    /** The thread whose agent waits with the tool call: the shown side chat's, or the open thread's. */
    private fun asker(approval: Approval): ThreadInfo? =
        (if (sideChats.owns(approval)) sideChats.transcript.threadID?.let(::anyThread) else selectedThread)?.takeIf { !onRemovedServer(it) }

    /** Allows or refuses a tool call the agent waits with. `answers` is what was chosen, by question, when the call asks questions. */
    fun answer(approval: Approval, allow: Boolean, answers: Map<String, String> = emptyMap()) {
        val thread = asker(approval) ?: return
        request(thread.serverID, mapOf("type" to "answer", "thread_id" to thread.id, "approval_id" to approval.id, "allow" to allow, "answers" to answers))
        questionAnswers = questionAnswers - approval.id
    }

    /** Gives the thread's agent a queued message now, in the turn that runs. */
    fun sendNow(queued: String, threadID: String) {
        val thread = anyThread(threadID) ?: return
        if (onRemovedServer(thread)) return
        request(thread.serverID, mapOf("type" to "send_queued", "thread_id" to thread.id, "message_id" to queued))
    }

    /** Takes a queued message of the transcript's thread back into its composer, after what is written there. */
    fun takeBack(queued: String, model: TranscriptModel = transcript) {
        val thread = model.threadID?.let(::anyThread) ?: return
        if (onRemovedServer(thread)) return
        val ofThread = model === transcript
        val message = (if (ofThread) activity else model.activity).queued.firstOrNull { it.id == queued } ?: return
        val key = thread.id
        request(thread.serverID, mapOf("type" to "cancel_queued", "thread_id" to thread.id, "message_id" to queued), done = {
            val text = AttachmentMarks.after(attachmentNames(key), message.text, message.attachments.map(ServerPath::name))
            val written = listOf(drafts[key] ?: "", text).filter { it.isNotEmpty() }
            setText(written.joinToString("\n\n"), key)
            val back = message.attachments.map { Attachment.of(it, message.media[it], thread.serverID) }
            val attached = (attachmentsByKey[key] ?: emptyList()) + back
            attachmentsByKey = if (attached.isEmpty()) attachmentsByKey - key else attachmentsByKey + (key to attached)
            message.runsWith?.let { runsWith -> anyThread(key)?.let { pick(runsWith, it) } }
            when {
                ofThread -> if (selectedThread?.id == key) focusComposer()
                model.threadID == key -> sideChats.focus()
            }
        })
    }

    fun rename(thread: ThreadInfo, title: String) {
        val trimmed = title.trim()
        if (trimmed.isEmpty() || trimmed == thread.title) return
        update(thread, mapOf("title" to trimmed)) { it.copy(title = trimmed) }
    }

    /** Deletes the side chat. Its tab shows the other side chats in its place when it is the one shown, and closes when it isn't. */
    fun deleteSideChat(id: String) {
        if (rightPanel.tabs.active == PanelTab.SideChat(id)) sideChats.showAll(id) else rightPanel.close(PanelTab.SideChat(id))
        val thread = anyThread(id) ?: return
        if (onRemovedServer(thread)) return
        request(thread.serverID, mapOf("type" to "delete", "thread_id" to id))
    }

    /** Hides the thread at once, and deletes it on its server once the offer to undo it goes. */
    fun delete(thread: ThreadInfo) {
        if (thread.id in deletions) return
        endUndo()
        val wasOpen = selection == Selection.Thread(thread.id)
        leave(listOf(thread))
        setThread(null, thread.id)
        deletions = deletions + (thread.id to thread.serverID)
        deletedThreads[thread.id] = thread
        showUndo(UndoNotice(UndoNotice.Kind.Delete(wasOpen), listOf(thread.id), "Deleted"))
    }

    /** Hides the bot at once, and deletes it with its chat and its home folder on its server once the offer to undo it goes. */
    fun deleteBot(bot: BotInfo) {
        if (bot.id in botDeletions) return
        endUndo()
        val wasOpen = selection == Selection.Thread(bot.chatID)
        if (editingBotID == bot.id) editingBotID = null
        leave(listOf(bot.chat))
        botDeletions = botDeletions + (bot.id to bot.serverID)
        deletedBots[bot.id] = bots[bot.id] ?: bot
        hideBot(bot.id)
        showUndo(UndoNotice(UndoNotice.Kind.DeleteBot(bot.id, wasOpen), listOf(bot.chatID), "Deleted"))
    }

    /** Hides the group chat at once, and deletes it on its server once the offer to undo it goes. Its bots stay. */
    fun deleteGroup(group: GroupInfo) {
        if (group.id in groupDeletions) return
        endUndo()
        val wasOpen = selection == Selection.Thread(group.chatID)
        if (editingGroupID == group.id) editingGroupID = null
        leave(listOf(group.chat))
        groupDeletions = groupDeletions + (group.id to group.serverID)
        deletedGroups[group.id] = groups[group.id] ?: group
        hideGroup(group.id)
        showUndo(UndoNotice(UndoNotice.Kind.DeleteGroup(group.id, wasOpen), listOf(group.chatID), "Deleted"))
    }

    /** Deletes the threads, bots and group chats whose offer to undo it has gone on their servers, once they are connected. */
    private fun sendDeletions() {
        sendDeletions(deletions, { mapOf("type" to "delete", "thread_id" to it) }, ::restoreDeleted)
        sendDeletions(botDeletions, { mapOf("type" to "delete_bot", "bot_id" to it) }, ::restoreDeletedBot)
        sendDeletions(groupDeletions, { mapOf("type" to "delete_group", "group_id" to it) }, ::restoreDeletedGroup)
    }

    private fun sendDeletions(pending: Map<String, String>, deletion: (String) -> Map<String, Any?>, restore: (String) -> Unit) {
        val offered = offeredDeletions
        for ((id, serverID) in pending) {
            if (id in offered || id in sendingDeletions || !deletesNow(serverID)) continue
            sendingDeletions += id
            request(serverID, deletion(id), done = { sendingDeletions -= id }, failed = {
                sendingDeletions -= id
                restore(id)
            })
        }
    }

    /** Whether a deletion on the server can go now: it is connected, or for a removed server's thread, one that keeps a copy of it may be. */
    private fun deletesNow(serverID: String): Boolean {
        if (isRemoved(serverID)) return servers.any { it.state == Server.State.Connected }
        return server(serverID)?.state == Server.State.Connected
    }

    private val offeredDeletions: List<String>
        get() {
            val notice = undo ?: return emptyList()
            return when (val kind = notice.kind) {
                is UndoNotice.Kind.Delete -> notice.threadIDs
                is UndoNotice.Kind.DeleteBot -> listOf(kind.id)
                is UndoNotice.Kind.DeleteGroup -> listOf(kind.id)
                else -> emptyList()
            }
        }

    private fun restoreDeleted(id: String) {
        deletions = deletions - id
        val thread = deletedThreads.remove(id) ?: return
        setThread(thread, id)
    }

    private fun restoreDeletedBot(id: String) {
        botDeletions = botDeletions - id
        val bot = deletedBots.remove(id) ?: return
        setBot(bot)
    }

    private fun restoreDeletedGroup(id: String) {
        groupDeletions = groupDeletions - id
        val group = deletedGroups.remove(id) ?: return
        setGroup(group)
    }

    /** Keeps a deleted thread as its server last had it, or lets it go once its server has deleted it. */
    private fun keepDeleted(id: String, thread: ThreadInfo?) {
        if (thread != null) {
            deletedThreads[id] = thread
            return
        }
        deletedThreads.remove(id)
        deletions = deletions - id
    }

    /** Keeps the time left of the offer to undo a deletion, for it to go on from there after a restart. */
    fun saveDeletionOffer() {
        val notice = undo
        val kind = notice?.kind as? UndoNotice.Kind.Delete ?: return Preferences.remove("deletionOffer")
        val left = if (undoHeld) UNDO_FOR else maxOf(0L, undoEndsAt - SystemClock.uptimeMillis())
        Preferences.set("deletionOffer", json("threads" to notice.threadIDs, "wasOpen" to kind.wasOpen, "left" to left).toString())
    }

    private fun resumeDeletionOffer() {
        val saved = Preferences.string("deletionOffer")?.let(::parseJSON) ?: return
        val threadIDs = saved.strings("threads").filter { it in deletions }
        if (threadIDs.isEmpty()) return saveDeletionOffer()
        val left = saved.optionalDouble("left")?.toLong() ?: UNDO_FOR
        showUndo(UndoNotice(UndoNotice.Kind.Delete(saved.bool("wasOpen")), threadIDs, "Deleted"), left)
    }

    /** Has the thread or the draft work with `model` under `account`. A thread that moves to an account without its session goes on in a new one, which is told what was said. */
    fun setModel(model: ModelInfo, account: AgentAccount, scope: ComposerScope = ComposerScope.Main) {
        val label = composerContext(scope)?.label
        val id = (model.contexts.firstOrNull { it.label == label } ?: model.context(null))?.model ?: model.id
        val thread = composerThread(scope) ?: return updateDraft { it.copy(model = id, agentAccount = account.id) }
        val effort = thread.next.effort?.takeIf { it in model.efforts }
        pick(RunSettings(model.agent, account.id, id, effort), thread, scope)
    }

    /**
     * Has the user's next message to the thread run with `settings`: until it is sent, the thread goes on as it was. A
     * side chat that hasn't started starts with them.
     */
    private fun pick(settings: RunSettings, thread: ThreadInfo, scope: ComposerScope = ComposerScope.Main) {
        if (scope is ComposerScope.SideChat && anyThread(scope.threadID) == null) {
            return sideChats.changeSettings(scope.threadID) {
                it.copy(agent = settings.agent, agentAccount = settings.account, model = settings.model, effort = settings.effort)
            }
        }
        if (onRemovedServer(thread)) return
        val picked = ThreadPick(settings, thread.pick?.switchesTo).takeIf { settings != thread.runs }
        setThread(thread.copy(pick = picked), thread.id)
        core.send("pick_settings", mapOf("server_id" to thread.serverID, "thread_id" to thread.id, "settings" to settings.json)) { result ->
            val error = result.coreError ?: return@send
            setThread(thread, thread.id)
            alert(error)
        }
    }

    /** Has the thread or the draft run its model with the context window. */
    fun setContext(context: ModelContext, scope: ComposerScope = ComposerScope.Main) {
        val thread = composerThread(scope) ?: return updateDraft { it.copy(model = context.model) }
        pick(thread.next.copy(model = context.model), thread, scope)
    }

    /** Adds an account of an agent on the server, or changes one. `done` says whether it was kept. */
    fun saveAgentAccount(account: AgentAccount, server: Server, done: (Boolean) -> Unit) {
        request(server.id, mapOf("type" to "save_agent_account", "account" to account.json), done = { done(true) }, failed = { done(false) })
    }

    /** Removes an account. Its threads go on with the agent's default account. */
    fun removeAgentAccount(account: AgentAccount, server: Server) = request(server.id, mapOf("type" to "remove_agent_account", "id" to account.id))

    /** Makes an account its agent's default, the first of its accounts. */
    fun makeAgentAccountDefault(account: AgentAccount, server: Server) =
        request(server.id, mapOf("type" to "make_agent_account_default", "id" to account.id))

    fun setEffort(effort: String, scope: ComposerScope = ComposerScope.Main) {
        val thread = composerThread(scope) ?: return updateDraft { it.copy(effort = effort) }
        pick(thread.next.copy(effort = effort.ifEmpty { null }), thread, scope)
    }

    fun setAccess(access: Access, scope: ComposerScope = ComposerScope.Main) {
        val thread = composerThread(scope) ?: return updateDraft { it.copy(access = access) }
        update(thread, mapOf("access" to access.raw), scope) { it.copy(access = access) }
    }

    /** Archives threads or brings them back. A thread that is working or monitoring can't be archived. */
    fun setArchived(ids: List<String>, archived: Boolean) {
        val changed = ids.mapNotNull { anyThread(it) }
            .filter { !isChat(it.id) && it.isArchived != archived && !(archived && it.unfinished) && !onRemovedServer(it) }
        if (changed.isEmpty()) return
        val wasOpen = changed.any { selection == Selection.Thread(it.id) }
        if (archived) leave(changed)
        val now = Time.now()
        for (thread in changed) {
            update(thread, mapOf("done" to archived)) {
                val awake = it.copy(archivedAt = null, snoozedUntil = null)
                if (archived) awake.copy(archivedAt = now, section = ThreadSection.Archived) else awake.copy(section = awake.awakeSection)
            }
        }
        if (!archived) return endUndo()
        val text = if (changed.size == 1) "Archived" else "Archived ${changed.size} threads"
        showUndo(UndoNotice(UndoNotice.Kind.Archive(wasOpen), changed.map { it.id }, text))
    }

    /** Snoozes threads until `until`, out of the sidebar's way until then. */
    fun snooze(ids: List<String>, until: Double, fromSidebar: Boolean = false) {
        val changed = ids.mapNotNull { anyThread(it) }.filter { snoozes(it) }
        if (changed.isEmpty()) return
        if (fromSidebar) leave(changed)
        for (thread in changed) {
            update(thread, mapOf("snoozed_until" to until)) {
                it.copy(snoozedUntil = until, archivedAt = null, section = ThreadSection.Snoozed)
            }
        }
        val text = if (changed.size == 1) "Snoozed" else "Snoozed ${changed.size} threads"
        showUndo(UndoNotice(UndoNotice.Kind.Snooze, changed.map { it.id }, text))
    }

    /** Brings snoozed threads back among the active ones. */
    fun wake(ids: List<String>) {
        val now = Time.now()
        for (thread in ids.mapNotNull { anyThread(it) }) {
            if (thread.section != ThreadSection.Snoozed || onRemovedServer(thread)) continue
            update(thread, mapOf("snoozed_until" to 0)) {
                val awake = it.copy(snoozedUntil = null, position = now)
                awake.copy(section = awake.awakeSection)
            }
        }
    }

    fun snoozes(thread: ThreadInfo): Boolean = !isChat(thread.id) && !onRemovedServer(thread) && !thread.deleting && server(thread.serverID)?.snoozes == true

    /** Leaves the open thread when it is put away, for the next bot, active or working thread the sidebar lists. */
    internal fun leave(threads: List<ThreadInfo>) {
        val open = (selection as? Selection.Thread)?.id ?: return
        if (threads.none { it.id == open }) return
        val listed = listedBots + listedActive + listedWorking
        val position = listed.indexOfFirst { it.id == open }.coerceAtLeast(0)
        val remaining = listed.filter { thread -> threads.none { it.id == thread.id } }
        val next = if (remaining.isEmpty()) null else remaining[minOf(position, remaining.size - 1)]
        if (next != null) select(Selection.Thread(next.id)) else openEmptyDraft()
    }

    /** Has the agent of the open thread go on with what it was doing when it was interrupted. */
    fun continueThread() {
        val thread = selectedThread ?: return
        if (onRemovedServer(thread)) return
        request(thread.serverID, mapOf("type" to "continue", "thread_id" to thread.id))
    }

    /** Opens the sheet that signs the agent's account in again, for the thread whose error asked. */
    fun signInAgain(accountID: String, threadID: String) {
        val account = server(anyThread(threadID)?.serverID)?.agentAccounts?.firstOrNull { it.id == accountID }
        if (account?.gateway == true) return openSettings(SettingsSection.AgentGateway)
        signingInThread = ThreadSignIn(threadID, accountID)
    }

    /** Whether the open thread goes on by itself once its usage limit resets. */
    fun setContinues(on: Boolean) {
        val thread = selectedThread ?: return
        val limit = thread.interruption as? Interruption.Limit ?: return
        update(thread, mapOf("continues" to on)) { it.copy(interruption = Interruption.Limit(limit.resetsAt, on)) }
    }

    /** The limit resets of the account the thread works on, when it holds some. */
    fun resets(thread: ThreadInfo): LimitResets? = server(thread.serverID)?.accountResets?.get(thread.agentAccount)

    /** Uses one of an account's limit resets. The threads its limit stopped stop waiting: those to continue at its reset continue. */
    fun useLimitReset(option: LimitResets.Option, resets: LimitResets, done: (() -> Unit)? = null) {
        val target = resets.target
        if (target in usingResets) return
        usingResets = usingResets + target
        core.send("use_limit_reset", mapOf("target" to target.command, "reset" to option.id)) { result ->
            usingResets = usingResets - target
            result.coreError?.let(::alert) ?: done?.invoke()
        }
    }

    /** Whether a reset of these is being used. */
    fun usingReset(resets: LimitResets): Boolean = resets.target in usingResets

    fun toggleArchived() {
        if (toggleChatAsleep()) return
        val thread = selectedThread ?: return
        if (onRemovedServer(thread) || thread.deleting) return
        setArchived(listOf(thread.id), !thread.isArchived)
    }

    /** Whether the user can move the thread among the others of its list: the active or the working ones. */
    fun moves(thread: ThreadInfo): Boolean {
        val list = when (thread.section) {
            ThreadSection.Active -> if (isChat(thread.id)) listedBots else listedActive
            ThreadSection.Working -> listedWorking
            ThreadSection.Snoozed, ThreadSection.Archived, ThreadSection.Sleeping -> return false
        }
        return list.size > 1 && !onRemovedServer(thread) && server(thread.serverID)?.movesThreads == true
    }

    /** The list the thread moves among in the sidebar: the Bots shelf for an awake bot's or group chat's chat, else its section. */
    fun movesAmong(thread: ThreadInfo): String =
        if (thread.section == ThreadSection.Active && isChat(thread.id)) "bots" else thread.section.raw

    /** Puts the thread where `index` is among the sidebar's rows without it: `rows` is the thread of each that is in its list, or null for a row that isn't one. */
    fun move(thread: ThreadInfo, index: Int, rows: List<ThreadInfo?>) {
        val others = rows.filter { it?.id != thread.id }
        move(thread, others.getOrNull(index - 1), others.getOrNull(index))
    }

    /** Puts the thread between two of its list in the sidebar, or at the top or the bottom when one of them is missing. Its position is kept on its server. */
    private fun move(thread: ThreadInfo, above: ThreadInfo?, below: ThreadInfo?) {
        if (!moves(thread)) return
        val position = when {
            above == null && below == null -> return
            above == null -> maxOf(Time.now(), below!!.listedAt + 1)
            below == null -> above.listedAt - 1
            else -> (above.listedAt + below.listedAt) / 2
        }
        if (position == thread.listedAt) return
        val field = if (thread.section == ThreadSection.Working) "working_position" else "position"
        botOfChat(thread.id)?.let { return updateBot(it, mapOf(field to position)) }
        groupOfChat(thread.id)?.let { return updateGroup(it, mapOf(field to position)) }
        if (thread.section == ThreadSection.Working) {
            update(thread, mapOf("working_position" to position)) { it.copy(workingPosition = position) }
            return
        }
        update(thread, mapOf("position" to position)) { it.copy(position = position) }
    }

    internal fun showUndo(notice: UndoNotice, time: Long = UNDO_FOR) {
        endUndo()
        undo = notice
        typedSinceUndo = false
        scheduleUndoDismissal(time)
    }

    /** Whether Ctrl+Z undoes what the offer says: until something is typed, even from a field. */
    val undoTakesKeys: Boolean get() = undo != null && !typedSinceUndo

    /** Keeps the offer to undo while a finger is on it, and gives it its full time again once it lets go. */
    fun holdUndo(held: Boolean) {
        undoHeld = held
        scheduleUndoDismissal()
    }

    private fun scheduleUndoDismissal(time: Long = UNDO_FOR) {
        undoTimer?.let(main::removeCallbacks)
        undoEndsAt = SystemClock.uptimeMillis() + time
        saveDeletionOffer()
        if (undo == null || undoHeld) return
        val timer = Runnable { endUndo() }
        undoTimer = timer
        main.postDelayed(timer, time)
    }

    /** Takes the offer away and carries out what it held back. */
    internal fun endUndo() {
        val notice = undo ?: return
        undo = null
        saveDeletionOffer()
        when (val kind = notice.kind) {
            is UndoNotice.Kind.Archive, UndoNotice.Kind.Snooze, UndoNotice.Kind.Rest -> Unit
            is UndoNotice.Kind.Discard -> forget(kind.draft)
            is UndoNotice.Kind.Delete, is UndoNotice.Kind.DeleteBot, is UndoNotice.Kind.DeleteGroup -> sendDeletions()
        }
    }

    fun performUndo() {
        val notice = undo ?: return
        undo = null
        saveDeletionOffer()
        when (val kind = notice.kind) {
            is UndoNotice.Kind.Archive -> {
                setArchived(notice.threadIDs, false)
                val id = notice.threadIDs.firstOrNull()
                if (kind.wasOpen && id != null && anyThread(id) != null) select(Selection.Thread(id))
            }
            UndoNotice.Kind.Snooze -> wake(notice.threadIDs)
            UndoNotice.Kind.Rest -> notice.threadIDs.forEach { id ->
                botOfChat(id)?.let { wake(it, keepPlace = true) } ?: groupOfChat(id)?.let { wake(it, keepPlace = true) }
            }
            is UndoNotice.Kind.Discard -> {
                threadDrafts = threadDrafts.toMutableList().also { it.add(minOf(kind.index, it.size), kind.draft) }
                saveThreadDrafts()
                if (kind.wasOpen) select(Selection.Draft(kind.draft.id))
            }
            is UndoNotice.Kind.Delete -> {
                notice.threadIDs.forEach(::restoreDeleted)
                val id = notice.threadIDs.firstOrNull()
                if (kind.wasOpen && id != null && anyThread(id) != null) select(Selection.Thread(id))
            }
            is UndoNotice.Kind.DeleteBot -> {
                restoreDeletedBot(kind.id)
                val bot = bots[kind.id]
                if (kind.wasOpen && bot != null) select(Selection.Thread(bot.chatID))
            }
            is UndoNotice.Kind.DeleteGroup -> {
                restoreDeletedGroup(kind.id)
                val group = groups[kind.id]
                if (kind.wasOpen && group != null) select(Selection.Thread(group.chatID))
            }
        }
    }

    /** Changes a thread on its server, and here at once so the client doesn't wait for the answer. */
    /** Changes the composer's thread: a side chat that hasn't started keeps the change until its first message. */
    private fun update(thread: ThreadInfo, change: Map<String, Any?>, scope: ComposerScope, locally: (ThreadInfo) -> ThreadInfo) {
        if (scope !is ComposerScope.SideChat || anyThread(scope.threadID) != null) return update(thread, change, locally)
        sideChats.changeSettings(scope.threadID, locally)
    }

    private fun update(thread: ThreadInfo, change: Map<String, Any?>, locally: (ThreadInfo) -> ThreadInfo) {
        if (onRemovedServer(thread)) return
        setThread(locally(thread), thread.id)
        request(thread.serverID, mapOf("type" to "update", "thread_id" to thread.id, "change" to change), failed = { setThread(thread, thread.id) })
    }

    internal fun request(serverID: String, request: Map<String, Any?>, done: (() -> Unit)? = null, failed: (() -> Unit)? = null) {
        core.send("request", mapOf("server_id" to serverID, "request" to request)) { result ->
            if (result.isSuccess) {
                done?.invoke()
            } else {
                failed?.invoke()
                alert(result)
            }
        }
    }

    // Attachments

    /** Adds the files to what is being written and starts sending them to its server, so they are there when the message is sent. */
    fun attach(files: List<File>, scope: ComposerScope = ComposerScope.Main) {
        val server = composerServer(scope) ?: return
        if (server.removed) return
        val key = composerKey(scope)
        for (file in files) {
            val attached = attachments(scope).firstOrNull { it.file == file }
            if (attached != null) {
                addMark(attached.id, key)
                continue
            }
            val attachment = Attachment.of(file, server.id)
            attachmentsByKey = attachmentsByKey + (key to (attachmentsByKey[key] ?: emptyList()) + attachment)
            addMark(attachment.id, key)
            upload(attachment.id)
        }
        focusAfterAttaching(scope)
    }

    private fun focusAfterAttaching(scope: ComposerScope) {
        if (scope is ComposerScope.SideChat) sideChats.focus(scope.threadID) else composerFocus += 1
    }

    /**
     * Puts an image marked up in the viewer in the composer, in the place of the attachment it was
     * or after the others, and its pins' notes in the message, in the place of those it had.
     */
    fun attachMarkup(result: MarkupResult, replacing: String?) {
        val server = composerServer ?: return
        if (server.removed) return
        val key = draftKey
        val attachment = Attachment.of(result.file, server.id).copy(markup = result.saved)
        val replaced = replacing?.let { id -> attachments.indexOfFirst { it.id == id }.takeIf { it >= 0 } }
        val earlier = replaced?.let { attachments[it].markup?.notes }
        val attached = attachmentsByKey[key].orEmpty().toMutableList()
        if (replaced != null) {
            // It is called as the one it replaces, whose marks point at it now.
            cancelUpload(attached[replaced])
            attached[replaced] = attachment
        } else {
            attached += attachment
            addMark(attachment.id, key)
        }
        attachmentsByKey = attachmentsByKey + (key to attached)
        upload(attachment.id)
        draft = MarkupSession.placingNotes(result.notes, earlier, draft)
        composerFocus += 1
    }

    /** Shows a picked photo or video at once, before its file is copied. */
    fun prepareAttachment(video: Boolean, scope: ComposerScope = ComposerScope.Main): String? {
        val server = composerServer(scope) ?: return null
        if (server.removed) return null
        val key = composerKey(scope)
        val attachment = Attachment.preparing(video, server.id)
        attachmentsByKey = attachmentsByKey + (key to (attachmentsByKey[key] ?: emptyList()) + attachment)
        addMark(attachment.id, key)
        focusAfterAttaching(scope)
        return attachment.id
    }

    /** Starts sending a prepared file, or drops its tile when it couldn't be copied. */
    fun prepared(id: String, file: File?) {
        if (file == null) return removeAttachment(id)
        if (attachmentsByKey.values.none { attached -> attached.any { it.id == id } }) {
            file.parentFile?.deleteRecursively()
            return
        }
        changeAttachment(id) { it.prepared(file) }
        upload(id)
    }

    /** The names of the files attached to what is written under `key`, by which its marks count them. */
    fun attachmentNames(key: String): List<String> = attachmentsByKey[key].orEmpty().map { it.markedName }

    /** Has the file marked in what is written with it. A message with nothing written has no place to mark. */
    private fun addMark(id: String, key: String) {
        if (AttachmentMarks.plain(written(key), attachmentNames(key)).isBlank()) return
        addedMarks = addedMarks + id
    }

    /** Whether the composer has marks to put in. One that writes an answer to a question has none: they wait for its message. */
    fun hasAddedMarks(scope: ComposerScope): Boolean =
        addedMarks.isNotEmpty() && asking(scope) == null && attachments(scope).any { it.id in addedMarks }

    /** The marks the composer is to put in, once. */
    fun takeAddedMarks(scope: ComposerScope): List<FileMark> {
        if (!hasAddedMarks(scope)) return emptyList()
        val added = attachments(scope).zip(AttachmentMarks.of(attachmentNames(composerKey(scope)))).filter { (attachment, _) -> attachment.id in addedMarks }
        addedMarks = addedMarks - added.map { (attachment, _) -> attachment.id }.toSet()
        return added.map { (_, mark) -> mark }
    }

    private fun cancelUpload(attachment: Attachment) {
        if (attachment.state is Attachment.State.Uploading) core.send("cancel_upload", json("key" to attachment.id))
    }

    /** Takes the attachment out of the composer it is in, and its marks out of the text, where the others count anew. */
    fun removeAttachment(id: String) {
        val (key, attached) = attachmentsByKey.entries.firstOrNull { (_, attached) -> attached.any { it.id == id } } ?: return
        val index = attached.indexOfFirst { it.id == id }
        cancelUpload(attached[index])
        addedMarks = addedMarks - id
        val written = written(key)
        val left = AttachmentMarks.without(index, written, attachmentNames(key))
        attachmentsByKey = if (attached.size == 1) attachmentsByKey - key else attachmentsByKey + (key to attached.filter { it.id != id })
        if (left != written) setText(left, key)
        dropEmptyFollowUps()
    }

    fun retryAttachment(id: String) = upload(id)

    private fun changeAttachment(id: String, change: (Attachment) -> Attachment) {
        for ((key, attached) in attachmentsByKey) {
            val index = attached.indexOfFirst { it.id == id }
            if (index < 0) continue
            attachmentsByKey = attachmentsByKey + (key to attached.toMutableList().also { it[index] = change(it[index]) })
            return
        }
    }

    private fun upload(id: String) {
        val attachment = attachmentsByKey.values.flatten().firstOrNull { it.id == id } ?: return
        val file = attachment.file ?: return
        val serverID = attachment.serverID
        changeAttachment(id) { it.copy(state = Attachment.State.Uploading(0.0)) }
        core.send("upload", json("server_id" to serverID, "key" to id, "file" to file.path)) { result ->
            val value = result.getOrNull()
            if (value == null) {
                changeAttachment(id) { current ->
                    // An upload that was stopped to go to another server is on its way there.
                    if (current.serverID != serverID) current else current.copy(state = Attachment.State.Failed(result.coreError?.message ?: ""))
                }
                return@send
            }
            val path = value.string("path")
            val media = value.optionalString("media")
            changeAttachment(id) { it.copy(path = path, media = media) }
            if (!attachment.video || media == null) return@send changeAttachment(id) { it.copy(state = Attachment.State.Ready) }
            uploadPoster(id, file, path, serverID)
        }
    }

    /** Sends the first frame of a video after it, which stands for it wherever it isn't played. A video without one is sent all the same. */
    private fun uploadPoster(id: String, file: File, path: String, serverID: String) {
        val ready = { poster: String? ->
            changeAttachment(id) { if (it.path != path) it else it.copy(poster = poster, state = Attachment.State.Ready) }
        }
        thread(isDaemon = true) {
            val poster = Pictures.firstFrame(file, 1280)?.let { Pictures.writeJPEG(it, File(context.cacheDir, "posters")) }
            main.post {
                if (poster == null) return@post ready(null)
                val upload = json("server_id" to serverID, "key" to "$id.poster", "file" to poster.path, "poster_of" to path)
                core.send("upload", upload) { result ->
                    poster.delete()
                    ready(result.getOrNull()?.optionalString("media"))
                }
            }
        }
    }

    /** Sends the open draft's files again when its project is on another server than they are. */
    private fun uploadToComposerServer() {
        val server = composerServer ?: return
        upload(attachments, server.id)
    }

    /** Sends the files again that are on another server than `serverID`. */
    private fun upload(attachments: List<Attachment>, serverID: String) {
        for (attachment in attachments) {
            if (attachment.serverID == serverID) continue
            if (attachment.state == Attachment.State.Preparing) {
                changeAttachment(attachment.id) { it.copy(serverID = serverID) }
                continue
            }
            if (attachment.file == null) continue
            core.send("cancel_upload", json("key" to attachment.id))
            changeAttachment(attachment.id) { it.copy(serverID = serverID, path = null, media = null, poster = null) }
            upload(attachment.id)
        }
    }

    // Viewer

    fun view(media: List<ViewedMedia>, index: Int) {
        if (index !in media.indices) return
        show(Viewing(media, index))
    }

    private fun show(shown: Viewing) {
        viewing = shown
    }

    /**
     * Opens an image or a video at once among `media`, and goes on among all of the thread's images
     * and videos once the core has loaded those around it.
     */
    fun view(media: List<ViewedMedia>, index: Int, threadID: String) {
        if (index !in media.indices) return
        show(Viewing(media, index, threadID))
        viewerMedia = null
        loadAroundViewed(again = true)
    }

    /** Opens the thread's image or video among all of them, in the Media tab's order. */
    fun viewThreadMedia(threadID: String, id: String) {
        show(threadMedia[threadID]?.let { Viewing.ofThread(threadID, it, id) } ?: return)
        loadAroundViewed()
    }

    internal fun take(change: ThreadMedia.Change, list: ThreadMedia.Listed, threadID: String) {
        val media = when (list) {
            ThreadMedia.Listed.Tab -> ThreadMedia.taking(change, threadMedia[threadID])?.also { threadMedia = threadMedia + (threadID to it) }
            ThreadMedia.Listed.Viewer -> ThreadMedia.taking(change, viewerMedia).also { viewerMedia = it }
        } ?: return
        val viewing = viewing?.takeIf { it.threadID == threadID && (it.list ?: ThreadMedia.Listed.Viewer) == list } ?: return
        if (media.count == 0 && viewing.list != null) return closeViewer()
        this.viewing = viewing.taking(media, list)
        loadAroundViewed()
    }

    /** Has the core load at least the newest `count` of the thread's images and videos. */
    fun listThreadMedia(threadID: String, count: Int) {
        core.send("list_media", json("thread_id" to threadID, "count" to count, "again" to (threadID !in threadMedia)))
    }

    /** Shows the image or video before or after the one that is shown, around the ends, once it is loaded. */
    fun viewNext(step: Int) {
        viewing = viewing?.stepped(step) ?: return
        loadAroundViewed()
    }

    /** Has the core load more before the viewer comes to the last of those loaded. */
    private fun loadAroundViewed(again: Boolean = false) {
        val viewing = viewing?.takeIf { again || it.runsOut } ?: return
        val threadID = viewing.threadID ?: return
        if (viewing.list == ThreadMedia.Listed.Tab) return listThreadMedia(threadID, viewing.items.size + Viewing.PAGE)
        val shownIn = viewing.item?.shownIn ?: return
        val media = viewing.item?.source as? ViewedMedia.Source.Media ?: return
        core.send("view_media", json("thread_id" to threadID, "item" to shownIn.item, "media" to media.id, "again" to again))
    }

    fun closeViewer() {
        viewing = null
        composerFocus += 1
    }

    fun expand(page: ExpandedPage) {
        expandedPage?.close()
        expandedPage = page
    }

    fun closeExpandedPage() {
        val page = expandedPage ?: return
        expandedPage = null
        page.close()
        composerFocus += 1
    }

    companion object {
        private const val PUSH_REGISTERED_KEY = "push.registered"
        const val BOTS_EXPANDED_KEY = "sidebar.botsExpanded"
        const val THREADS_EXPANDED_KEY = "sidebar.threadsExpanded"
        const val WORKING_EXPANDED_KEY = "sidebar.workingExpanded"
        const val SLEEPING_EXPANDED_KEY = "sidebar.sleepingExpanded"
        const val SNOOZED_EXPANDED_KEY = "sidebar.snoozedExpanded"
        const val ARCHIVED_EXPANDED_KEY = "sidebar.doneExpanded"
        /** How long the offer to undo lasts, in milliseconds. */
        private const val UNDO_FOR = 10_000L
        /** How long switching to a thread waits for its rows from the cache, so that the screen never shows its header over the rows of the thread before. */
        private const val OPENING_WAIT_MILLIS = 150L
        /** How long after that the rows before stay, so that nothing flashes when the thread's come a moment later. One that takes longer, as its server has to send them, shows that it loads. */
        private const val KEEPS_ROWS_FOR_MILLIS = 100L
        const val NO_FOLDER_YET = "A thread without a project gets its folder once you send its first message."

        /**
         * What a model menu lists: each of the server's accounts that runs any of `models` with those it runs, each agent's
         * that a new thread would start on first, titled with its agent's name, and named when its agent has more than
         * one. The models of an agent that runs several providers' are listed by provider, titled with the provider's
         * name. The Gateway account goes unnamed, as the gateway's symbol follows its title.
         */
        fun modelChoices(server: Server?, models: List<ModelInfo>): List<ModelChoice> {
            val agents = models.map { it.agent }.toSet()
            val order = server?.accountsByRoom ?: emptyList()
            val place = { account: AgentAccount -> order.indexOf(account.id).takeIf { it >= 0 } ?: order.size }
            val accounts = Agent.entries.filter { it in agents }.flatMap { agent -> (server?.accounts(agent) ?: emptyList()).sortedBy(place) }
            return accounts.flatMap { account ->
                val several = (server?.accounts(account.agent)?.size ?: 0) > 1
                val name = account.name.takeIf { several && !account.gateway }
                models.filter { it.runs(account) }.distinctBy { it.id }.groupBy { it.provider }.map { (provider, served) ->
                    ModelChoice(provider ?: account.agent.title, name, account, served, provider)
                }
            }
        }

        fun preview(text: String, attachments: List<String>): String? {
            val trimmed = AttachmentMarks.plain(text, attachments).trim()
            trimmed.split('\n').firstOrNull()?.takeIf { it.isNotEmpty() }?.let { return it }
            if (attachments.isEmpty()) return null
            return if (attachments.size == 1) "1 attachment" else "${attachments.size} attachments"
        }
    }
}

/** The list with the item `matches` picks put at `index` among the others, kept within the list; null when none matches. */
internal fun <T> List<T>.moving(index: Int, matches: (T) -> Boolean): List<T>? {
    val from = indexOfFirst(matches)
    if (from < 0) return null
    val moved = toMutableList()
    val item = moved.removeAt(from)
    moved.add(index.coerceIn(0, moved.size), item)
    return moved
}
