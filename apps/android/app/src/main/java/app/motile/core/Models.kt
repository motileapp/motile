package app.motile.core

import android.webkit.MimeTypeMap
import app.motile.platform.Symbol
import app.motile.sidebar.shortenedFolder
import app.motile.usage.cost
import java.io.File
import java.text.NumberFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.UUID
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max

// What the core sends, read from its JSON. The shapes are defined in crates/core/src/api.rs and
// crates/protocol/src/wire.rs.

data class Account(
    val signedIn: Boolean = false,
    val email: String = "",
    val name: String? = null,
    val picture: String? = null,
    val deviceKey: String = "",
    val authURL: String = "",
    val error: String? = null,
    /** The account's own iroh relay; null while its devices use Motile's. */
    val relay: String? = null,
) {
    constructor(json: JSON) : this(
        signedIn = json.bool("signed_in"),
        email = json.obj("user")?.string("email") ?: "",
        name = json.obj("user")?.optionalString("name"),
        picture = json.obj("user")?.optionalString("picture"),
        deviceKey = json.string("device_key"),
        authURL = json.string("auth_url"),
        error = json.optionalString("error"),
        relay = json.optionalString("relay"),
    )
}

enum class Agent(val raw: String) {
    Claude("claude"), Codex("codex"), Antigravity("antigravity"), OpenCode("opencode");

    val title: String
        get() = when (this) {
            Claude -> "Claude Code"
            Codex -> "Codex"
            Antigravity -> "Antigravity"
            OpenCode -> "OpenCode"
        }

    /** Its accounts sign in to any number of providers, one by one, and not once. */
    val signsInToProviders: Boolean get() = this == OpenCode

    companion object {
        fun of(raw: String?): Agent? = entries.firstOrNull { it.raw == raw }

        /** The agents the gateway serves. Google allows Antigravity only through its own sign-in, and OpenCode signs in to providers of its own. */
        val throughGateway = listOf(Claude, Codex)
    }
}

/** What a server's writer writes. */
enum class WriterPurpose(val raw: String) {
    Text("text"), Dictation("dictation"), Ask("ask")
}

/** The model and effort a server's writer runs, each automatic when null. */
data class WriterPick(val model: String? = null, val effort: String? = null) {
    constructor(json: JSON) : this(json.optionalString("model"), json.optionalString("effort"))
}

data class ModelInfo(
    val id: String,
    val name: String,
    /** The name without its maker, for the model picker. */
    val shortName: String,
    val agent: Agent,
    /** The account whose agent lists it. Empty from a server that lists models for an agent as a whole. */
    val account: String,
    val efforts: List<String>,
    /** The effort the agent runs it at when the thread doesn't pick one. Missing when the server couldn't learn it. */
    val defaultEffort: String?,
    /** The context windows it runs with, the smallest first. Empty when it has one. */
    val contexts: List<ModelContext> = emptyList(),
    /** Who serves it, by name, for an agent that runs the models of several providers: OpenCode. */
    val provider: String? = null,
) {
    constructor(json: JSON, shortNames: JSON?) : this(
        id = json.string("id"),
        name = json.string("name"),
        shortName = shortNames?.optionalString(json.string("id")) ?: json.string("name"),
        agent = Agent.of(json.string("agent")) ?: Agent.Claude,
        account = json.string("account"),
        efforts = json.strings("efforts"),
        defaultEffort = json.optionalString("default_effort"),
        contexts = json.objects("contexts").map(::ModelContext),
        provider = json.optionalString("provider"),
    )

    /** The name with its provider's, for a list of models without a section for each. Antigravity runs Claude's models too. */
    val nameWithProvider: String get() = listOfNotNull(name, provider ?: agent.title.takeIf { agent == Agent.Antigravity }).joinToString(" · ")

    /** One the server doesn't list, of which only what runs it says anything. */
    constructor(unlisted: String, name: String, agent: Agent, account: String, effort: String?) : this(
        id = unlisted, name = name, shortName = name, agent = agent, account = account, efforts = listOfNotNull(effort), defaultEffort = effort,
    )

    /** Whether `id` names it, under its own id or one of its context windows'. */
    fun named(id: String?): Boolean = this.id == id || contexts.any { it.model == id }

    /** The context window `id` asks for, or the one it runs with by default. */
    fun context(id: String?): ModelContext? = contexts.firstOrNull { it.model == id } ?: contexts.firstOrNull { it.isDefault }

    /** What the effort menu offers: the efforts, with the agent's own default as "" ahead of them only when the server couldn't say which one that is. */
    val effortChoices: List<String>
        get() = if (efforts.isEmpty() || defaultEffort != null) efforts else listOf("") + efforts

    /** What a writer can run it at: its efforts but ultracode, which plans with agents. */
    val writerEfforts: List<String>
        get() = efforts.filter { it != "ultracode" }

    fun runs(under: AgentAccount): Boolean = agent == under.agent && (account.isEmpty() || account == under.id)
}

/** A context window a model runs with, and the model id that asks for it. */
data class ModelContext(
    /** "200k", "1M". */
    val label: String,
    val model: String,
    val isDefault: Boolean,
) {
    constructor(json: JSON) : this(json.string("label"), json.string("model"), json.bool("default"))
}

/** One of an agent's accounts on a server: the folder its CLI keeps the sign-in in. */
data class AgentAccount(
    val id: String,
    val agent: Agent,
    val name: String,
    /** `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_HOME` or `XDG_DATA_HOME`. Empty for the agent's usual folder, which one account of each agent can use. */
    val folder: String,
    /** A Codex account that keeps only its sign-in in `folder` and shares the rest, its sessions too, with `~/.codex`. */
    val sharesSessions: Boolean,
    val variables: List<Variable>,
    /** Who is signed in, as the agent's CLI last said. */
    val email: String?,
    val plan: String?,
    /** The server's account for the account's gateway, which serves its turns from the gateway's accounts. It can't be edited or removed. */
    val gateway: Boolean = false,
    /** The one of the gateway's accounts its threads are pinned to, which only agents pick. */
    val pin: String? = null,
    /** Its sign-in stopped working, and nothing works until it is signed in again. */
    val signInAgain: Boolean = false,
) {
    data class Variable(
        val name: String,
        /** Empty for a sensitive one: its value stays on the server, which keeps it when it is saved without one. */
        val value: String,
        val sensitive: Boolean,
    )

    constructor(json: JSON) : this(
        id = json.string("id"),
        agent = Agent.of(json.string("agent")) ?: Agent.Claude,
        name = json.string("name"),
        folder = json.string("folder"),
        sharesSessions = json.bool("shares_sessions"),
        variables = json.objects("variables").map { Variable(it.string("name"), it.string("value"), it.bool("sensitive")) },
        email = json.optionalString("email"),
        plan = json.optionalString("plan"),
        gateway = json.bool("gateway"),
        pin = json.optionalString("pin"),
        signInAgain = json.bool("sign_in_again"),
    )

    val json: Map<String, Any?>
        get() = mapOf(
            "id" to id, "agent" to agent.raw, "name" to name, "folder" to folder, "shares_sessions" to sharesSessions,
            "variables" to variables.map { mapOf("name" to it.name, "value" to it.value, "sensitive" to it.sensitive) },
        )

    /** "ada@example.com · Max", or the providers OpenCode is signed in to. */
    val signedInAs: String? get() = who(email, plan)

    /** The variable the account's folder is given to its agent as. */
    val folderVariable: String
        get() = when (agent) {
            Agent.Claude -> "CLAUDE_CONFIG_DIR"
            Agent.Codex -> "CODEX_HOME"
            Agent.Antigravity -> "GEMINI_HOME"
            Agent.OpenCode -> "XDG_DATA_HOME"
        }

    /** The folder the agent's CLI uses when the account gives it none. */
    val usualFolder: String
        get() = when (agent) {
            Agent.Claude -> "~/.claude"
            Agent.Codex -> "~/.codex"
            Agent.Antigravity -> "~/.gemini"
            Agent.OpenCode -> "~/.local/share"
        }

    /** The folder the name suggests, as `~/.claude-personal`, with a number when another account keeps that one. */
    fun suggestedFolder(besides: List<AgentAccount>): String {
        if (name.isBlank()) return ""
        val words = name.lowercase().split(Regex("[^a-z0-9]+")).filter { it.isNotEmpty() }
        val base = "${if (agent == Agent.OpenCode) "~/.opencode" else usualFolder}-${if (words.isEmpty()) "account" else words.joinToString("-")}"
        val taken = besides.map { it.folder }.toSet()
        return generateSequence(1) { it + 1 }.map { if (it == 1) base else "$base-$it" }.first { it !in taken }
    }

    /** What signs the account in, run on its server. */
    val signInCommand: String
        get() {
            val prefix = if (folder.isEmpty()) "" else "$folderVariable=$folder "
            return when (agent) {
                Agent.Claude -> prefix + "claude auth login"
                Agent.Codex -> prefix + "codex login"
                Agent.Antigravity -> if (folder.isEmpty()) "agy acp --login" else "agy acp --login --gemini-dir $folder"
                Agent.OpenCode -> prefix + "opencode auth login"
            }
        }

    companion object {
        fun who(email: String?, plan: String?): String? {
            if (email.isNullOrEmpty()) return null
            return listOfNotNull(email, plan?.takeIf { it.isNotEmpty() }).joinToString(" · ")
        }

        /** A new account of `agent`, until the server keeps it. */
        fun new(agent: Agent) = AgentAccount("", agent, "", "", false, emptyList(), null, null)
    }
}

data class Server(
    val id: String,
    val name: String,
    /** The name cut short, for the places a long name crowds. */
    val shortName: String,
    val platform: String,
    /** The server was removed from the account. Its threads are the copies the account's other servers keep, to read and to go on with on another server. */
    val removed: Boolean,
    /** It is being deleted completely. */
    val deleting: Boolean = false,
    /** It is off some of the time, as a machine that sleeps. */
    val sometimesOff: Boolean = false,
    /** The icon it is shown with: the one chosen for it, else `detectedIcon`. */
    val icon: ServerIcon = ServerIcon.Server,
    /** The icon its machine says it is. */
    val detectedIcon: ServerIcon = ServerIcon.Server,
    /** What its machine has, once it has said. */
    val machine: Machine? = null,
    /** The version the other servers keep an update to for it, until it is back. */
    val queuedUpdate: String? = null,
    val state: State,
    val error: String?,
    /** "relay" or "direct". */
    val path: String?,
    /** Since when this client has lost its connection to it, in seconds since 1970; none for one it hasn't reached since it started. */
    val offlineSince: Double? = null,
    val home: String,
    /** The version of the server's program. */
    val version: String,
    val protocolVersion: Int,
    val models: List<ModelInfo>,
    /** What its writers run: titles, commit messages and pull requests, and dictations' cleanup. */
    val textWriter: WriterPick,
    val dictationWriter: WriterPick,
    val askWriter: WriterPick,
    /** It takes an effort for its writers and a writer for dictations. */
    val picksWriters: Boolean,
    val doneOnMerge: Boolean,
    val cleanMergedWorktrees: WorktreeCleanup,
    val pullDefaultBranch: Boolean,
    val continueAfterLimits: Boolean,
    /** It installs each new release by itself; null for a server too old to. */
    val autoUpdate: Boolean? = null,
    /** Its agents answer the system's dialogs themselves; null for a server too old to. */
    val answerDialogs: Boolean? = null,
    /** It allows what agents with full access still ask for; null for a server too old to. */
    val autoApprove: Boolean? = null,
    val continueAfterRestarts: Boolean,
    /** Which account of its agent its threads take by themselves: a new thread the one with the most room, and a thread whose account reached its usage limit too. */
    val picksAccountForNewThreads: Boolean = false,
    val switchesAccountsAtLimits: Boolean = false,
    /** How the writer there is told to name branches, and what that is until it is changed. */
    val branchInstructions: String,
    val defaultBranchInstructions: String,
    /** It ends the names of the branches it makes with random characters; null from a server too old to. */
    val randomBranchSuffix: Boolean? = null,
    /** The agents installed on the server, with their versions. */
    val agents: Map<Agent, String>,
    /** Every agent the server knows, installed or not, with its newest release and its update. */
    val agentReleases: List<AgentRelease> = emptyList(),
    /** The agents' accounts, the default ones first. */
    val agentAccounts: List<AgentAccount>,
    /** The account a new thread is better off starting on, by account id and model id. */
    val roomierAccounts: Map<String, Map<String, String>>,
    /** The shorter names of its models, and those of the models its threads and bots run that it doesn't list, by model id. */
    val shortModelNames: Map<String, String> = emptyMap(),
    /** What each agent account has used of its limits, by account id. */
    val accountLimits: Map<String, List<LimitsReport.Window>> = emptyMap(),
    /** The limit resets of each account that holds some, by account id. */
    val accountResets: Map<String, LimitResets> = emptyMap(),
    /** The name of the gateway's account whose limits a Gateway account's are, by account id. */
    val nextAccounts: Map<String, String> = emptyMap(),
    /** Its agents' accounts' ids, the one a new thread would start on first. */
    val accountsByRoom: List<String> = emptyList(),
    /** Whether the server has ever told us about itself. */
    val known: Boolean,
    /** The update the server is putting in place, as it last said. */
    val update: ServerUpdate?,
    /** How its copies of the account's other servers' threads stand. */
    val sync: ServerSync? = null,
    /** Null for a server that can't give its agents its screen. */
    val computerUse: ComputerUseStatus? = null,
    /** Null for a server that can't show its screen. */
    val screen: ScreenAvailability? = null,
    /** What its Screen tab shows in place of the picture: what its screen still needs. */
    val screenSetup: ScreenSetup? = null,
    /** Null unless it is a Mac whose program lacks Full Disk Access. */
    val fullDiskAccess: FullDiskAccessNotice? = null,
    /** It keeps terminals for its threads. */
    val terminals: Boolean = false,
    /** Where new projects and clones go; none from a server that puts them in ~/projects. */
    val projectsFolder: String? = null,
    /** The servers its bots and threads reach, and those that reach it. */
    val access: ServerAccess = ServerAccess(),
    /** A removed server's bots, which a connected server can take over. */
    val copiedBots: List<CopiedBot> = emptyList(),
    /** The connected servers that can take them over, by id. */
    val botTakers: List<String> = emptyList(),
) {
    /** Where new projects and clones go, with its home as `~`. */
    val shownProjectsFolder: String get() = projectsFolder?.let { shortenedFolder(it, home) } ?: "~/projects"

    /** What a server's machine has, a fact each. */
    data class Machine(
        /** "macOS 27.2". */
        val os: String,
        val mark: ServerStats.Row.Mark?,
        /** "12 cores". */
        val cores: String,
        /** "16 GB". */
        val memory: String,
    ) {
        constructor(json: JSON) : this(
            os = json.string("os"),
            mark = ServerStats.Row.Mark.entries.firstOrNull { it.raw == json.optionalString("mark") },
            cores = json.string("cores"),
            memory = json.string("memory"),
        )
    }

    enum class State(val raw: String) {
        Connecting("connecting"), Connected("connected"), Disconnected("disconnected"), Refused("refused"),

        /** It is sometimes off and can't be reached now, which is nothing to warn about. */
        Off("off"),

        /** It runs a newer Motile than this client can read: the client has to be updated. */
        ClientOutdated("client_outdated"),

        /** It runs an older Motile than this client can read: it has to be updated. */
        ServerOutdated("server_outdated");

        companion object {
            fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Connecting
        }
    }

    /** It and this client can't read each other until one of them is updated. */
    val isIncompatible: Boolean get() = state == State.ClientOutdated || state == State.ServerOutdated

    fun release(of: Agent): AgentRelease? = agentReleases.firstOrNull { it.agent == of }

    /** The installed agents a newer release is out for, which the server can update. */
    val agentsBehind: List<AgentRelease>
        get() = agentReleases.filter { it.behind && it.updateCommand != null }

    /** Whether threads there can move between accounts and agents. */
    val switchesAccounts: Boolean get() = protocolVersion >= 19

    /** Whether it signs its agents' accounts in for the client. */
    val signsInAccounts: Boolean get() = protocolVersion >= 31

    /** Whether it signs the agent's accounts in for the client: Claude Code's, then Codex's, then Antigravity's, then OpenCode's. */
    fun signsIn(agent: Agent): Boolean = when (agent) {
        Agent.Claude -> signsInAccounts
        Agent.Codex -> protocolVersion >= 42
        Agent.Antigravity -> protocolVersion >= 52
        Agent.OpenCode -> protocolVersion >= 65
    }

    /** Whether the server keeps where the user moves its threads in the sidebar. */
    val movesThreads: Boolean get() = protocolVersion >= 21

    /** Whether it answers what is asked in the command panel. */
    val answersPanel: Boolean get() = protocolVersion >= 70

    /** Whether its threads can be snoozed. */
    val snoozes: Boolean get() = protocolVersion >= 38

    /** It forks threads and merges the forks back. */
    val forks: Boolean get() = protocolVersion >= 68

    /** Whether the server asks its agents for their models when asked to. */
    val refreshesModels: Boolean get() = protocolVersion >= 23

    /** Whether it picks the account for new threads and switches accounts at usage limits itself. */
    val keepsAccountSwitching: Boolean get() = protocolVersion >= 61

    /** Whether its branches are named the server's own way: by its instructions, with the random suffix. */
    val namesBranchesByDefault: Boolean get() = branchInstructions == defaultBranchInstructions && randomBranchSuffix != false

    /** Whether the server can keep its projects' folders pulled on their default branch. */
    val pullsDefaultBranch: Boolean get() = protocolVersion >= 25

    /** What the server can do with a worktree once its pull request merges. */
    val worktreeCleanups: List<WorktreeCleanup>
        get() = if (protocolVersion >= 47) WorktreeCleanup.entries else listOf(WorktreeCleanup.Off, WorktreeCleanup.Delete)

    /** The agent's accounts a person picks from: all but those pinned to one of the gateway's accounts, which only agents pick. */
    fun accounts(of: Agent): List<AgentAccount> = agentAccounts.filter { it.agent == of && it.pin == null }

    /** Whether the account is its agent's default: the first of its agent's accounts. */
    fun isDefault(account: AgentAccount): Boolean = accounts(account.agent).firstOrNull()?.id == account.id

    /** The models its writer runs, each once however many accounts run it, for picking one by its id. */
    val writerModels: List<ModelInfo>
        get() {
            val seen = HashSet<String>()
            return models.filter { seen.add(it.id) }
        }

    /** The account with that id, or the agent's default one. */
    fun account(id: String?, of: Agent): AgentAccount? =
        agentAccounts.firstOrNull { it.agent == of && it.id == id } ?: accounts(of).firstOrNull()

    /** The model a thread or a bot runs, as its account lists it, or by its own name when the server doesn't list it. Null while the server lists none of its agent's. */
    fun running(id: String?, account: String, of: Agent, effort: String?): ModelInfo? {
        val offer = Server.model(id, account = account, among = models.filter { it.agent == of }) ?: return null
        if (offer.named(id)) return offer
        return ModelInfo(unlisted = id ?: "", name = nameOfModel(id, of), agent = of, account = account, effort = effort?.takeIf { it.isNotEmpty() })
    }

    /** The name of a model the server may not list, or its agent's without one. */
    fun nameOfModel(id: String?, agent: Agent): String = id?.let { shortModelNames[it] ?: it } ?: agent.title

    /** The model and account a draft keeps when it moves here from [other]: the model it shows there, when this server runs it too, on the same account if this server has it, or else on [remembered], the one last chosen here. */
    fun keeps(model: String?, account: String?, other: Server, remembered: String?): Pair<String, String>? {
        val shown = Server.model(model, account = account, among = other.models) ?: return null
        val modelID = model?.takeIf { shown.named(it) } ?: shown.id
        val shownAccount = other.account(account, of = shown.agent)
        val kept = accounts(shown.agent).firstOrNull { it.id == shownAccount?.id } ?: this.account(remembered, of = shown.agent) ?: return null
        if (models.none { it.named(modelID) && it.runs(under = kept) }) return null
        return modelID to kept.id
    }

    /** The account and model a new thread starts on, when another account of its agent runs the model and has used clearly less of its limits. */
    fun roomier(than: String?, model: String?): Pair<String, String>? {
        val found = Server.model(model, account = than, among = models) ?: return null
        val account = account(than, of = found.agent) ?: return null
        val roomier = roomierAccounts[account.id]?.get(found.id) ?: return null
        return roomier to found.id
    }

    /**
     * The model's name, with the account's when its agent has more than one. The Gateway account,
     * whose threads the gateway places, has no name of its own to show: the gateway's symbol says it.
     */
    fun label(of: ModelInfo, account: String?): String {
        if (accounts(of.agent).size <= 1) return of.shortName
        val found = account(account, of.agent) ?: return of.shortName
        if (found.gateway && found.pin == null) return of.shortName
        return "${of.shortName} · ${found.name}"
    }

    /** Whether the account runs through the gateway, which the gateway's symbol after its name says. */
    fun runsThroughGateway(account: String?, of: Agent): Boolean = account(account, of)?.gateway ?: false

    /** Whether the account is pinned to one of the gateway's accounts, which a pin after the gateway's symbol says. */
    fun runsPinned(account: String?, of: Agent): Boolean = account(account, of)?.let { it.gateway && it.pin != null } ?: false

    companion object {
        /** The first protocol whose servers keep updates for the servers that are off. */
        const val QUEUED_UPDATES_PROTOCOL = 50

        operator fun invoke(json: JSON): Server {
            val info = json.obj("info")
            val version = info?.string("version") ?: ""
            val releases = (info?.objects("agents") ?: emptyList()).mapNotNull(AgentRelease::of)
            val accounts = (info?.objects("agent_accounts") ?: emptyList()).map(::AgentAccount)
            val settings = info?.obj("pull_request_settings")
            val continues = info?.obj("continue_settings")
            val naming = info?.obj("branch_instructions")
            val writers = info?.obj("writers")
            return Server(
                id = json.string("id"),
                name = json.string("name"),
                shortName = json.string("short_name"),
                platform = json.string("platform"),
                removed = json.bool("removed"),
                deleting = json.bool("deleting"),
                sometimesOff = json.bool("sometimes_off"),
                icon = ServerIcon.of(json.string("icon")),
                detectedIcon = ServerIcon.of(json.string("detected_icon")),
                machine = json.obj("machine")?.let(::Machine),
                queuedUpdate = json.optionalString("queued_update"),
                state = State.of(json.string("state")),
                error = json.optionalString("error"),
                path = json.optionalString("path"),
                offlineSince = json.optionalDouble("offline_since"),
                home = info?.string("home") ?: "",
                version = version,
                protocolVersion = info?.int("protocol") ?: 0,
                models = (info?.objects("models") ?: emptyList()).map { ModelInfo(it, json.obj("short_model_names")) },
                textWriter = writers?.obj("text")?.let(::WriterPick) ?: WriterPick(info?.optionalString("text_model")),
                dictationWriter = writers?.obj("dictation")?.let(::WriterPick) ?: WriterPick(),
                askWriter = writers?.obj("ask")?.let(::WriterPick) ?: WriterPick(),
                picksWriters = writers != null,
                doneOnMerge = settings?.bool("done_on_merge") ?: false,
                cleanMergedWorktrees = WorktreeCleanup.of(settings?.optionalString("clean_merged_worktrees")),
                pullDefaultBranch = settings?.bool("pull_default_branch") ?: false,
                continueAfterLimits = continues?.bool("after_limits") ?: false,
                autoUpdate = info?.optionalBool("auto_update"),
                answerDialogs = info?.optionalBool("answer_dialogs"),
                autoApprove = info?.optionalBool("auto_approve"),
                continueAfterRestarts = continues?.bool("after_restarts") ?: false,
                picksAccountForNewThreads = info?.obj("account_switching")?.bool("new_threads") ?: false,
                switchesAccountsAtLimits = info?.obj("account_switching")?.bool("at_limits") ?: false,
                branchInstructions = naming?.string("text") ?: "",
                defaultBranchInstructions = naming?.string("default") ?: "",
                randomBranchSuffix = naming?.optionalBool("random_suffix"),
                agents = releases.mapNotNull { release -> release.version?.let { release.agent to it } }.toMap(),
                agentReleases = releases,
                // A server from before accounts runs only Claude Code and Codex.
                agentAccounts = accounts.ifEmpty { listOf(Agent.Claude, Agent.Codex).map(::defaultAccount) },
                shortModelNames = json.stringMap("short_model_names"),
                roomierAccounts = json.obj("roomier_accounts")?.let { byAccount -> byAccount.keys.associateWith(byAccount::stringMap) } ?: emptyMap(),
                accountLimits = json.obj("account_limits")?.let { byAccount ->
                    byAccount.keys.associateWith { id -> byAccount.objects(id).map(LimitsReport::Window) }
                } ?: emptyMap(),
                accountResets = json.obj("account_resets")?.let { byAccount ->
                    byAccount.keys.mapNotNull { id -> byAccount.obj(id)?.let { id to LimitResets(it) } }.toMap()
                } ?: emptyMap(),
                nextAccounts = json.stringMap("next_accounts"),
                accountsByRoom = json.strings("accounts_by_room"),
                known = info != null,
                update = info?.obj("update")?.let { ServerUpdate(it, version) },
                sync = json.obj("sync")?.let(::ServerSync),
                computerUse = json.obj("computer_use")?.let(::ComputerUseStatus),
                screen = info?.obj("screen")?.let(ScreenAvailability::of),
                screenSetup = json.obj("screen_setup")?.let(::ScreenSetup),
                fullDiskAccess = json.obj("full_disk_access")?.let(FullDiskAccessNotice::of),
                terminals = info?.bool("terminals") ?: false,
                projectsFolder = info?.optionalString("projects_folder"),
                access = json.obj("access")?.let(ServerAccess::of) ?: ServerAccess(),
                copiedBots = json.objects("copied_bots").map(::CopiedBot),
                botTakers = json.strings("bot_takers"),
            )
        }

        /** The account a server from before accounts has for each agent. */
        private fun defaultAccount(agent: Agent) = AgentAccount.new(agent).copy(id = agent.raw, name = "Default")

        /** The model with that id as the account lists it, or else the first one offered: of the account's agent, as another agent can have a model of the same id. */
        fun model(id: String?, account: String?, among: List<ModelInfo>): ModelInfo? {
            val agent = among.firstOrNull { it.account == account }?.agent
            val offered = among.filter { agent == null || it.agent == agent }
            val named = offered.filter { it.named(id) }
            val listedByAccount = { model: ModelInfo -> model.account.isEmpty() || model.account == account }
            return named.firstOrNull(listedByAccount) ?: named.firstOrNull() ?: offered.firstOrNull(listedByAccount) ?: offered.firstOrNull()
        }
    }
}

/** A bot of a removed server, kept by the account's other servers until one takes it over. */
data class CopiedBot(val id: String, val name: String, val shape: BotShape, val color: BotColor) {
    constructor(json: JSON) : this(
        json.string("id"), json.string("name"),
        BotShape.of(json.obj("face")?.optionalString("shape")) ?: BotShape.Circle, BotColor.of(json.obj("face")?.optionalString("color")) ?: BotColor.Blue,
    )
}

/** Whether a server's agents can see and use the apps on its screen, and how that stands. */
data class ComputerUseStatus(
    val enabled: Boolean,
    /** What it needs before the agents can use it. */
    val problem: String?,
    /** The button that opens the page the problem names, on the server. */
    val opens: OpenSettings? = null,
) {
    constructor(json: JSON) : this(json.bool("enabled"), json.optionalString("problem"), json.obj("opens")?.let(::OpenSettings))
}

/** A button that has a Mac server open a page of System Settings, for whoever is at it. */
data class OpenSettings(val pane: String, val label: String) {
    constructor(json: JSON) : this(json.string("pane"), json.string("label"))
}

/** What a Mac server says while its program lacks Full Disk Access. */
data class FullDiskAccessNotice(val message: String, val opens: OpenSettings) {
    companion object {
        fun of(json: JSON): FullDiskAccessNotice? {
            val opens = json.obj("opens") ?: return null
            return FullDiskAccessNotice(json.string("message"), OpenSettings(opens))
        }
    }
}

/** The servers a server controls, itself first, and those that control it, with each list's names on a line. */
data class ServerAccess(
    val controls: List<Linked> = emptyList(),
    val controlsTitle: String = "",
    val controlsText: String = "",
    val controlledBy: List<Linked> = emptyList(),
    val controlledByTitle: String = "",
    val controlledByText: String = "",
) {
    data class Linked(val id: String, val name: String, val icon: ServerIcon)

    companion object {
        fun of(json: JSON): ServerAccess {
            fun linked(name: String) = json.objects(name).map { Linked(it.string("id"), it.string("name"), ServerIcon.of(it.string("icon"))) }
            return ServerAccess(
                linked("controls"), json.string("controls_title"), json.string("controls_text"),
                linked("controlled_by"), json.string("controlled_by_title"), json.string("controlled_by_text"),
            )
        }
    }
}

/** What the Screen tab shows in place of the picture: what the server's screen still needs. */
data class ScreenSetup(
    val message: String,
    /** What to run on the server, to copy. */
    val command: String?,
    /** The button that turns computer use on shows. */
    val turnsOn: Boolean,
    /** Its screen is on its way. */
    val starting: Boolean,
    /** The button that opens the page the message names, on the server. */
    val opens: OpenSettings? = null,
) {
    constructor(json: JSON) : this(
        json.string("message"),
        json.optionalString("command"),
        json.bool("turns_on"),
        json.bool("starting"),
        json.obj("opens")?.let(::OpenSettings),
    )
}

/** Whether a server can show its screen, and what keeps it from it. */
sealed interface ScreenAvailability {
    /** `lockScreen` when a Mac's lock screen can be shown and unlocked too. */
    data class Ready(val lockScreen: Boolean) : ScreenAvailability
    /** The macOS permissions its program still needs, which its `ScreenSetup` names. */
    data object NeedsPermissions : ScreenAvailability
    data class Unavailable(val message: String) : ScreenAvailability

    companion object {
        fun of(json: JSON): ScreenAvailability {
            val state = json.obj("state") ?: EmptyJSON
            return when (state.string("state")) {
                "ready" -> Ready(state.bool("lock_screen"))
                "needs_permissions" -> NeedsPermissions
                "unavailable" -> Unavailable(state.string("message"))
                else -> Unavailable("Update Motile to see this server's screen.")
            }
        }
    }
}

/** What a server keeps of the account's other servers' threads, as the core says it. */
data class ServerSync(
    val state: State,
    /** "Synced", "Syncing · 48%", "Couldn't sync from vibe". */
    val text: String,
    /** Why the last round couldn't copy to it. */
    val error: String?,
    /** When a round last left its copies whole. */
    val syncedAt: Double?,
) {
    constructor(json: JSON) : this(
        State.of(json.string("state")),
        json.string("text"),
        json.optionalString("error"),
        json.optionalDouble("synced_at"),
    )

    enum class State(val raw: String) {
        Synced("synced"), Copying("copying"), Waiting("waiting"), Failed("failed"), Off("off");

        companion object {
            fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Off
        }
    }
}

/** The account's S3 bucket, which every server backs up to and syncs through. */
/** The settings every server of the account has on, those linked later too. */
data class AllServers(
    /** Some server can keep them; servers too old to don't. */
    val available: Boolean = false,
    val continueAfterLimits: Boolean = false,
    val continueAfterRestarts: Boolean = false,
    val pickAccountForNewThreads: Boolean = false,
    val switchAccountsAtLimits: Boolean = false,
    val computerUse: Boolean = false,
    val answerDialogs: Boolean = false,
    val autoApprove: Boolean = false,
    val autoUpdate: Boolean = false,
) {
    constructor(json: JSON) : this(
        json.bool("available"),
        json.bool("continue_after_limits"),
        json.bool("continue_after_restarts"),
        json.bool("pick_account_for_new_threads"),
        json.bool("switch_accounts_at_limits"),
        json.bool("computer_use"),
        json.bool("answer_dialogs"),
        json.bool("auto_approve"),
        json.bool("auto_update"),
    )
}

data class Backup(
    /** Null while there is no backup. Its secret is empty unless this device keeps the keys. */
    val bucket: BackupBucket? = null,
    /** "motile on 4f1c.r2.cloudflarestorage.com", or what a backup does while there is none. */
    val description: String = "",
    /** This device keeps the keys and gives them to a server that has none. */
    val saved: Boolean = false,
) {
    constructor(json: JSON) : this(json.obj("bucket")?.let(::BackupBucket), json.string("description"), json.bool("saved"))
}

data class BackupBucket(
    /** Empty for AWS itself. */
    val endpoint: String,
    val region: String,
    val bucket: String,
    val accessKey: String,
    val secretKey: String,
) {
    constructor(json: JSON) : this(
        json.string("endpoint"),
        json.string("region"),
        json.string("bucket"),
        json.string("access_key"),
        json.string("secret_key"),
    )

    val json: Map<String, String>
        get() = mapOf("endpoint" to endpoint, "region" to region, "bucket" to bucket, "access_key" to accessKey, "secret_key" to secretKey)
}

data class ServerUpdate(
    /** The version it had when the update began. */
    val from: String,
    /** How much of the download has arrived, when the server knows how much there is. */
    val fraction: Double? = null,
    /** The new version is installed, and the server starts it once its agents have finished. */
    val waiting: Boolean = false,
    /** The new version is installed and the server is starting it. */
    val restarting: Boolean = false,
) {
    constructor(json: JSON, from: String) : this(
        from = from,
        fraction = json.optionalDouble("percent")?.let { it / 100 },
        waiting = json.string("state") == "waiting",
        restarting = json.string("state") == "restarting",
    )
}

/** When an updated server restarts while its agents work. */
enum class RestartWhen(val raw: String) {
    /** Once no agent works. */
    Idle("idle"),
    /** At once: the agents are stopped and their threads continue after the restart. */
    Now("now"),
}

/** A branch of a project's repository. */
data class Branch(
    val name: String,
    val current: Boolean,
    /** The one the remote starts new work from. */
    val isDefault: Boolean,
    /** Only on the remote so far. */
    val remote: Boolean,
) {
    val id: String get() = name

    constructor(json: JSON) : this(json.string("name"), json.bool("current"), json.bool("default"), json.bool("remote"))
}

data class GitStatus(
    /** `null` when no branch is checked out. */
    val branch: String?,
    /** The checked-out branch is the one the remote starts new work from. */
    val isDefault: Boolean,
    /** The branch new work starts from. `null` from a server that doesn't say yet. */
    val defaultBranch: String?,
    /** The checked-out branch has a commit a worktree can start from. */
    val hasCommit: Boolean,
    val remote: Boolean,
    val added: Int,
    val removed: Int,
    val pullRequest: PullRequest?,
) {
    constructor(json: JSON) : this(
        branch = json.optionalString("branch"),
        isDefault = json.bool("default"),
        defaultBranch = json.optionalString("default_branch"),
        hasCommit = !json.bool("no_commit"),
        remote = json.bool("remote"),
        added = json.int("added"),
        removed = json.int("removed"),
        pullRequest = json.obj("pull_request")?.let(::PullRequest),
    )
}

data class PullRequest(val number: Int, val title: String, val url: String, val state: State) {
    enum class State {
        Open, Draft, Merged,
        /** Closed without being merged. */
        Closed;

        val symbol: Symbol
            get() = when (this) {
                Open -> Symbol.GitPullRequest
                Draft -> Symbol.GitPullRequestDraft
                Merged -> Symbol.GitMerge
                Closed -> Symbol.GitPullRequestClosed
            }
    }

    constructor(json: JSON) : this(
        number = json.int("number"),
        title = json.string("title"),
        url = json.string("url"),
        state = when {
            json.bool("merged") -> State.Merged
            json.bool("closed") -> State.Closed
            json.bool("draft") -> State.Draft
            else -> State.Open
        },
    )
}

/** The git button of a project, as the core worked it out: what it does when clicked, the menu behind it and what is said under the menu. */
data class GitControl(val quick: GitQuick, val menu: List<GitMenuItem>, val warning: String?) {
    constructor(json: JSON) : this(
        quick = GitQuick(json.obj("quick") ?: EmptyJSON),
        menu = json.objects("menu").map(::GitMenuItem),
        warning = json.optionalString("warning"),
    )
}

/** The symbol of a git action, as the server spells it: "commit_push". */
object GitSymbol {
    fun symbol(action: String?): Symbol = when (action) {
        "pull" -> Symbol.CloudDownload
        "push", "commit_push", "commit_push_pr" -> Symbol.CloudUpload
        "create_pr" -> Symbol.GitPullRequestCreate
        else -> Symbol.GitCommitHorizontal
    }
}

/** What the button does: an action, or opening the pull request at `url`. With neither it is off, and `hint` says why. */
data class GitQuick(
    val label: String,
    /** Said before the label: "Merged". */
    val state: String?,
    val action: String?,
    val url: String?,
    val hint: String?,
    val confirm: GitConfirm?,
    /** The pull request the button opens, for its symbol and its title. */
    val pullRequest: PullRequest?,
) {
    constructor(json: JSON) : this(
        label = json.string("label"),
        state = json.optionalString("state"),
        action = json.optionalString("action"),
        url = json.optionalString("url"),
        hint = json.optionalString("hint"),
        confirm = json.obj("confirm")?.let(::GitConfirm),
        pullRequest = json.obj("pull_request")?.let(::PullRequest),
    )

    val title: String get() = state?.let { "$it $label" } ?: label
}

data class GitMenuItem(
    val label: String,
    val action: String,
    /** Why it can't run now. */
    val reason: String?,
    val confirm: GitConfirm?,
) {
    val id: String get() = action

    constructor(json: JSON) : this(
        json.string("label"), json.string("action"), json.optionalString("reason"), json.obj("confirm")?.let(::GitConfirm),
    )
}

/** Asked before an action that pushes from the default branch. */
data class GitConfirm(val title: String, val description: String, val proceed: String, val branchOff: String) {
    constructor(json: JSON) : this(json.string("title"), json.string("description"), json.string("proceed"), json.string("branch_off"))
}

enum class GitStage(val raw: String) {
    Message("message"),
    Commit("commit"),
    Push("push"),
    PullRequestText("pull_request_text"),
    PullRequest("pull_request"),
    Pull("pull"),
    Merge("merge"),
    AutoMerge("auto_merge"),
    UpdateBranch("update_branch"),
    Close("close"),
    Reopen("reopen"),
    Revert("revert"),
    /** A stage of a newer server. */
    Unknown("unknown");

    val label: String
        get() = when (this) {
            Message -> "Writing Commit"
            Commit -> "Committing"
            Push -> "Pushing"
            PullRequestText -> "Writing PR"
            PullRequest -> "Creating PR"
            Pull -> "Pulling"
            Merge -> "Merging PR"
            AutoMerge -> "Setting Auto-Merge"
            UpdateBranch -> "Updating Branch"
            Close -> "Closing PR"
            Reopen -> "Reopening PR"
            Revert -> "Reverting PR"
            Unknown -> "Working"
        }

    companion object {
        fun of(raw: String): GitStage = entries.firstOrNull { it.raw == raw } ?: Unknown
    }
}

/**
 * What a git action or a project add did, or why it couldn't, or an alert of another thread, shown at the top of the
 * thread until it is dismissed. A git toast belongs to its checkout; a project's and an alert's show anywhere.
 */
data class Toast(
    val checkoutID: String? = null,
    /** The server that can't be reached, whose toast shows over its threads until it is back. */
    val serverID: String? = null,
    val title: String,
    val description: String? = null,
    val failed: Boolean = false,
    /** Still under way, like a clone. */
    val pending: Boolean = false,
    /** The pull request to open. */
    val url: String? = null,
    /** The action that follows, like a push after a commit. */
    val next: String? = null,
    /** The project to open a thread in. */
    val projectID: String? = null,
    /** The thread that started, to open. */
    val threadID: String? = null,
    /** The repository to clone again into a free folder. */
    val cloneAgain: CloneAgain? = null,
    /** The alert whose thread it opens. */
    val alert: AlertToast? = null,
    /** Tells apart two toasts that read alike, so that one going away by itself leaves the other. */
    val stamp: Long = System.nanoTime(),
) {
    val nextLabel: String?
        get() = when (next) {
            "push" -> "Push"
            "create_pr" -> "Create PR"
            else -> null
        }
}

/** What a shortcut did that nothing else on screen shows, said for a moment under the toast. */
sealed interface Notice {
    data class Theme(val appearance: Appearance) : Notice
    data class Copied(val title: String) : Notice
}

/** The repository a toast offers to clone again, into the folder named. */
data class CloneAgain(val repo: String, val serverID: String, val folder: String)

/** A new project's or a clone's folder that is taken: by the project `projectID` when it says, and `freeName` is free beside it. */
data class ProjectTaken(val serverID: String, val path: String, val projectID: String?, val freeName: String) {
    val name: String get() = ServerPath.name(path)

    fun message(home: String): String {
        val shown = shortenedFolder(path, home)
        return if (projectID == null) "$shown already exists." else "$shown is already a project."
    }

    companion object {
        /** The server's answer, when it says the folder is taken. */
        fun of(answer: JSON, serverID: String): ProjectTaken? {
            if (answer.string("type") != "project_taken") return null
            return ProjectTaken(serverID, answer.string("path"), answer.optionalString("project_id"), answer.string("free_name"))
        }
    }
}

/** The thread an alert's toast is about, and where it is. */
data class AlertToast(val kind: AlertKind, val link: ThreadLink, val project: String, val serverName: String)

/** An action that waits for the user to say where it should happen. */
data class PendingGit(
    val project: Project,
    val action: String,
    val confirm: GitConfirm,
    val message: String? = null,
    val paths: List<String> = emptyList(),
) {
    val id: String get() = "${project.id}:$action"
}

/** A file with changes that aren't committed. */
data class ChangedFile(val path: String, val change: String, val added: Int, val removed: Int) {
    val id: String get() = path

    constructor(json: JSON) : this(json.string("path"), json.string("change"), json.int("added"), json.int("removed"))
}

/** A git worktree of a project, made for the thread whose `cwd` it is. */
data class Worktree(val path: String, val branch: String?, val git: GitStatus?, val gitControl: GitControl?)

data class Project(
    val id: String,
    val serverID: String,
    val path: String,
    val name: String,
    val branch: String?,
    /** What its server last read from git there. */
    val git: GitStatus?,
    /** The git button for its repository. */
    val gitControl: GitControl?,
    /** The worktree of the thread the project is seen from, when it works in one. */
    val worktree: Worktree?,
    val worktrees: List<Worktree>,
    /** The shell script that runs in every new worktree. */
    val setup: String?,
    /** The icon as a file on this device, once the core has fetched it. */
    val iconPath: String?,
    /** Its server's "No project": each of its threads works in a folder of its own. */
    val noProject: Boolean,
    /** The same on every server that has the project, which a picker lists once. */
    val key: String,
    val createdAt: Double,
) {
    /** Names the folder git works in for it: its worktree, or the project's folder. */
    val checkoutID: String get() = "$id:${worktree?.path ?: path}"

    /** The pull request that was opened for the thread, or the one of its worktree's branch. The project's own folder is shared by its threads, so its branch says nothing of one. */
    fun pullRequest(of: ThreadInfo): PullRequest? = of.pullRequest ?: worktrees.firstOrNull { it.path == of.cwd }?.git?.pullRequest

    /** The project as the thread works in it: with the branch and the git state of its worktree, when it has one. */
    fun seen(from: ThreadInfo): Project {
        val worktree = worktrees.firstOrNull { it.path == from.cwd } ?: return this
        return copy(worktree = worktree, branch = worktree.branch, git = worktree.git, gitControl = worktree.gitControl)
    }

    companion object {
        const val NO_PROJECT_KEY = "no-project"

        operator fun invoke(json: JSON, serverID: String): Project {
            val controls = json.obj("worktree_controls")
            return Project(
                id = json.string("id"),
                serverID = serverID,
                path = json.string("path"),
                name = json.string("name"),
                branch = json.optionalString("branch"),
                git = json.obj("git")?.let(::GitStatus),
                gitControl = json.obj("git_control")?.let(::GitControl),
                worktree = null,
                worktrees = json.objects("worktrees").map { worktree ->
                    val path = worktree.string("path")
                    Worktree(path, worktree.optionalString("branch"), worktree.obj("git")?.let(::GitStatus), controls?.obj(path)?.let(::GitControl))
                },
                setup = json.optionalString("setup"),
                iconPath = json.optionalString("icon_path"),
                noProject = json.bool("no_project"),
                key = json.string("key"),
                createdAt = json.double("created_at"),
            )
        }

        /** How a new thread's headline reads with the project picked: "Let’s build in motile", or "Let’s build without a project". */
        fun headline(project: Project?): Pair<String, String> = when {
            project == null -> "Let’s build in" to "a project"
            project.noProject -> "Let’s build" to "without a project"
            else -> "Let’s build in" to project.name
        }
    }
}

/** The projects every word of the query is found in, by name or path, whatever the case. */
fun List<Project>.matching(query: String): List<Project> {
    val words = query.split(Regex("\\s+")).filter { it.isNotEmpty() }
    if (words.isEmpty()) return this
    return filter { project -> words.all { project.name.contains(it, ignoreCase = true) || project.path.contains(it, ignoreCase = true) } }
}

enum class Access(val raw: String) {
    Supervised("supervised"),
    AcceptEdits("accept_edits"),
    Auto("auto"),
    Full("full");

    val label: String
        get() = when (this) {
            Supervised -> "Supervised"
            AcceptEdits -> "Auto-Accept Edits"
            Auto -> "Auto"
            Full -> "Full Access"
        }

    val detail: String
        get() = when (this) {
            Supervised -> "Ask before commands and file changes."
            AcceptEdits -> "Approve edits, ask before the rest."
            Auto -> "The agent approves routine actions itself."
            Full -> "Run commands and edits without asking."
        }

    val symbol: Symbol
        get() = when (this) {
            Supervised -> Symbol.Lock
            AcceptEdits -> Symbol.PencilLine
            Auto -> Symbol.Sparkles
            Full -> Symbol.ShieldOff
        }

    companion object {
        fun of(raw: String?): Access? = entries.firstOrNull { it.raw == raw }
    }
}

/** What a turn runs with. [model] is null for the agent's own default, [effort] for the model's. */
data class RunSettings(val agent: Agent, val account: String, val model: String?, val effort: String?) {
    val json: Map<String, Any?> get() = buildMap {
        put("agent", agent.raw)
        put("agent_account", account)
        model?.let { put("model", it) }
        effort?.let { put("effort", it) }
    }

    companion object {
        operator fun invoke(json: JSON): RunSettings {
            val agent = Agent.of(json.string("agent")) ?: Agent.Claude
            val account = json.optionalString("agent_account")?.takeIf { it.isNotEmpty() } ?: agent.raw
            return RunSettings(agent, account, json.optionalString("model"), json.optionalString("effort"))
        }
    }
}

/** What the user picked for a thread's next message, which is what changes the thread. [switchesTo] is the model the message switches it to, unless only the effort or the like differs. */
data class ThreadPick(val settings: RunSettings, val switchesTo: HandoffEnd?) {
    constructor(json: JSON) : this(RunSettings(json), json.obj("switches_to")?.let(::HandoffEnd))
}

/** A model with its account, as where a thread switches models names each. */
data class HandoffEnd(
    val agent: Agent,
    val label: String,
    val account: String?,
    /** The account runs through the gateway, which its symbol after the label says. */
    val gateway: Boolean,
    /** The account is pinned to one of the gateway's, which a pin after the gateway's symbol says. */
    val pinned: Boolean,
) {
    constructor(json: JSON?) : this(
        Agent.of(json?.string("agent")) ?: Agent.Claude, json?.string("label") ?: "", json?.optionalString("account"),
        json?.bool("gateway") ?: false, json?.bool("pinned") ?: false,
    )
}

data class ThreadInfo(
    val id: String,
    val serverID: String,
    val title: String,
    val projectID: String,
    val cwd: String,
    val agent: Agent,
    /** The id of the agent's account the thread works with. */
    val agentAccount: String,
    val model: String?,
    val effort: String?,
    /** What its next message runs with, when that differs from what it runs with now. */
    val pick: ThreadPick? = null,
    val access: Access,
    val createdAt: Double,
    val updatedAt: Double,
    val archivedAt: Double?,
    /** It is snoozed until then. */
    val snoozedUntil: Double? = null,
    /** It woke from a snooze by itself since the user last looked at it. */
    val woke: Boolean = false,
    /** The part of the sidebar it is listed in. */
    val section: ThreadSection = ThreadSection.Active,
    /** Where the sidebar lists it among the active threads, the highest first: when it was created, last finished, or came back from the archive or a snooze, until the user moves it. */
    val position: Double,
    /** Where the sidebar lists it among the working threads, the highest first: when it was created, until the user moves it. */
    val workingPosition: Double,
    val running: Boolean,
    /** The turn is over, but the agent still watches something it left running. */
    val monitoring: Boolean,
    val needsApproval: Boolean,
    /** What the tool call that waits for the user asks of them. */
    val asking: Ask?,
    /** How many agents the thread's agent has started that still work. */
    val agents: Int,
    val turnEndedAt: Double?,
    /** What the turn that runs, or else the last one, ran with. */
    val lastRun: RunSettings? = null,
    /** The pull request that was opened for it or linked to it. */
    val pullRequest: PullRequest?,
    /** Its agent is told what happens on its pull request. */
    val watching: Boolean,
    /** What a commit, a push or the like that was started from it is at. */
    val gitStage: GitStage?,
    /** Its server was asked to delete it and hasn't yet. */
    val deleting: Boolean = false,
    /** Why the agent stopped before it finished, until it works again. */
    val interruption: Interruption?,
    val unread: Boolean,
    /** The thread whose agent started this one, or that the user asked about in it. The sidebar lists only threads without one. */
    val parentID: String? = null,
    /** It is a side chat of its parent: the user asks about the parent in it, beside it. */
    val side: Boolean = false,
    /** How the agents its agent started are doing, theirs too. */
    val children: ThreadChildren? = null,
    /** The ids of its terminals its server keeps, in the order they were opened. */
    val terminals: List<String> = emptyList(),
    /** It moved on to another server, or came from one. */
    val moved: MovedThread? = null,
    /** Where it goes, until it is there. */
    val moving: MovingThread? = null,
    /** It moved on to another server and is kept here to read: it has no composer. */
    val readOnly: Boolean = false,
    /** Its server is out of reach: this is how it was when the client last reached it. */
    val outOfReach: Boolean = false,
    /** It holds so many of the user's messages that deleting it asks for words to be typed. */
    val long: Boolean = false,
    /** Its replies can be forked. */
    val forks: Boolean = false,
    /** The thread it was forked from, while it has something new to merge back there. */
    val mergesInto: String? = null,
    /** The system dialogs open on its server's screen that may hold up its agent's commands. */
    val dialogs: List<ScreenDialog> = emptyList(),
    /** What its agent works towards, or how that ended until the user puts it away. */
    val goal: ThreadGoal? = null,
    /** The id of the server group it was started from. */
    val serverGroup: String? = null,
) {
    val isArchived: Boolean get() = archivedAt != null

    /** Neither archived nor snoozed. */
    val isAwake: Boolean get() = section == ThreadSection.Active || section == ThreadSection.Working

    val runs: RunSettings get() = RunSettings(agent, agentAccount, model, effort)

    /** What its last turn ran with, or its first will. */
    val ran: RunSettings get() = lastRun ?: runs

    /** What the user's next message runs with, which its composer shows. */
    val next: RunSettings get() = pick?.settings ?: runs

    /** The agent's process is still there, working or monitoring. */
    val busy: Boolean get() = running || monitoring

    /** Whether it can be forked from its last reply. */
    val canFork: Boolean get() = forks && !running && !deleting

    /** It works, or an agent it started does. */
    val working: Boolean get() = running || (children?.running ?: 0) > 0

    /** Its goal is neither met nor given up. */
    val pursuesGoal: Boolean get() = goal?.state == ThreadGoal.State.Active

    /** Its agent ended its turn, and the agents it started work on. */
    val waitsOnAgents: Boolean get() = !running && (children?.running ?: 0) > 0

    /** Its agent's process is still there, the agents it started work or it goes to another server, so it can't be archived yet. */
    val unfinished: Boolean get() = busy || waitsOnAgents || moving != null

    /** What it, or else an agent it started, waits for the user to answer. */
    val waitsFor: Ask? get() = asking ?: Ask.Dialog.takeIf { dialogs.isNotEmpty() } ?: children?.waiting?.firstOrNull()?.ask

    val monitoringSince: Double get() = turnEndedAt ?: updatedAt

    /** The thread it is a side chat of. */
    val sideChatOf: String? get() = parentID.takeIf { side }

    /** The sidebar lists it: no agent started it, on this server or another, and it isn't a side chat. */
    val inSidebar: Boolean get() = parentID == null

    /** The section it is listed in once it is neither archived nor snoozed. A side chat that works keeps it working. */
    val awakeSection: ThreadSection
        get() = if ((unfinished || children?.sideChatsWork == true) && waitsFor == null && !outOfReach) ThreadSection.Working else ThreadSection.Active

    /** What its list is in order of, the highest first: when it was archived, how soon it wakes, or else its position. Active threads keep their place when something happens in them. */
    val listedAt: Double
        get() = when (section) {
            ThreadSection.Archived, ThreadSection.Sleeping -> archivedAt ?: 0.0
            ThreadSection.Snoozed -> -(snoozedUntil ?: 0.0)
            ThreadSection.Active -> position
            ThreadSection.Working -> workingPosition
        }

    companion object {
        /** The ids of the threads listed after the one with `id`. */
        fun following(id: String?, listed: List<ThreadInfo>): List<String> {
            val index = listed.indexOfFirst { it.id == id }
            return if (index < 0) emptyList() else listed.drop(index + 1).map { it.id }
        }

        operator fun invoke(json: JSON): ThreadInfo {
            val agent = Agent.of(json.string("agent")) ?: Agent.Claude
            val createdAt = json.double("created_at")
            // A server from before positions lists its threads by when they were created.
            val position = json.double("position").takeIf { it > 0 } ?: createdAt
            val workingPosition = json.double("working_position")
            val needsApproval = json.bool("needs_approval")
            return ThreadInfo(
                id = json.string("id"),
                serverID = json.string("server_id"),
                title = json.string("title"),
                projectID = json.string("project_id"),
                cwd = json.string("cwd"),
                agent = agent,
                agentAccount = json.optionalString("agent_account")?.takeIf { it.isNotEmpty() } ?: agent.raw,
                model = json.optionalString("model"),
                effort = json.optionalString("effort"),
                access = Access.of(json.string("access")) ?: Access.Full,
                createdAt = createdAt,
                updatedAt = json.double("updated_at"),
                archivedAt = json.optionalDouble("done_at"),
                snoozedUntil = json.optionalDouble("snoozed_until"),
                woke = json.bool("woke"),
                section = ThreadSection.of(json.string("section")),
                position = position,
                workingPosition = if (workingPosition > 0) workingPosition else createdAt,
                running = json.bool("running"),
                monitoring = json.bool("monitoring"),
                needsApproval = needsApproval,
                // A server from before `asking` only says that something waits.
                asking = if (needsApproval) Ask.of(json.string("asking")) ?: Ask.Approval else null,
                agents = json.int("agents"),
                turnEndedAt = json.optionalDouble("turn_ended_at"),
                pick = json.obj("pick")?.let { ThreadPick(it) },
                lastRun = json.obj("last_run")?.let { RunSettings(it) },
                pullRequest = json.obj("pull_request")?.let(::PullRequest),
                watching = json.bool("watching"),
                gitStage = json.optionalString("git_stage")?.let(GitStage::of),
                deleting = json.bool("deleting"),
                interruption = json.obj("interruption")?.let(Interruption::of),
                unread = json.bool("unread"),
                parentID = json.obj("parent")?.optionalString("thread_id"),
                side = json.obj("parent")?.bool("side") == true,
                children = json.obj("children")?.let(::ThreadChildren),
                terminals = json.strings("terminals"),
                moved = MovedThread.of(json.obj("moved")),
                moving = json.obj("moving_to")?.let(::MovingThread),
                readOnly = json.bool("read_only"),
                outOfReach = json.bool("out_of_reach"),
                long = json.bool("long"),
                forks = json.bool("forks"),
                mergesInto = json.optionalString("merges_into"),
                dialogs = json.objects("dialogs").map(::ScreenDialog),
                goal = json.obj("goal_shown")?.let(ThreadGoal::of),
                serverGroup = json.optionalString("server_group"),
            )
        }

        /** Whether `one` is listed before `other`: by `listedAt`, then by id, the highest first. */
        fun listed(one: ThreadInfo, other: ThreadInfo): Boolean =
            one.listedAt > other.listedAt || (one.listedAt == other.listedAt && one.id > other.id)

        /** The order of `listed`, for sorting. */
        val order = Comparator<ThreadInfo> { one, other ->
            when {
                listed(one, other) -> -1
                listed(other, one) -> 1
                else -> 0
            }
        }
    }
}

/** Where the thread is, or would go, in a list in the order of `ThreadInfo.listed`. */
fun List<ThreadInfo>.place(of: ThreadInfo): Int {
    var low = 0
    var high = size
    while (low < high) {
        val middle = (low + high) / 2
        if (ThreadInfo.listed(this[middle], of)) low = middle + 1 else high = middle
    }
    return low
}

fun List<ThreadInfo>.indexOfListed(thread: ThreadInfo): Int? {
    val place = place(thread)
    return if (place < size && this[place].id == thread.id) place else null
}

/** Moves a thread in the sidebar's lists only when its place there changed. One that isn't `inSidebar`, as a thread that gains a parent, leaves them. */
fun relist(before: ThreadInfo?, after: ThreadInfo?, changeList: (ThreadSection, (MutableList<ThreadInfo>) -> Unit) -> Unit) {
    val before = before?.takeIf { it.inSidebar }
    val thread = after?.takeIf { it.inSidebar }
    if (before != null && thread != null && before.section == thread.section && before.listedAt == thread.listedAt) {
        changeList(thread.section) { list -> list.indexOfListed(before)?.let { list[it] = thread } }
        return
    }
    if (before != null) changeList(before.section) { list -> list.indexOfListed(before)?.let { list.removeAt(it) } }
    if (thread != null) changeList(thread.section) { list -> list.add(list.place(thread), thread) }
}

/** The part of the sidebar a thread is listed in. */
enum class ThreadSection(val raw: String) {
    Active("active"), Working("working"), Snoozed("snoozed"), Archived("archived"),

    /** The bots and group chats that rest. No thread is ever in it. */
    Sleeping("sleeping");

    val title: String
        get() = when (this) {
            Active -> "Active"
            Working -> "Working"
            Snoozed -> "Snoozed"
            Archived -> "Archived"
            Sleeping -> "Resting"
        }

    /** None for the active threads, which are the sidebar's own. */
    val symbol: Symbol?
        get() = when (this) {
            Active -> null
            Working -> Symbol.CircleDashed
            Snoozed -> Symbol.AlarmClock
            Archived -> Symbol.Archive
            Sleeping -> Symbol.Moon
        }

    companion object {
        fun of(raw: String?): ThreadSection = entries.firstOrNull { it.raw == raw } ?: Active
    }
}

/** What a tool call that waits for the user asks of them. */
enum class Ask(val raw: String) {
    Approval("approval"), Question("question"), Plan("plan"),

    /** A dialog on the server's screen, which only the client's user can answer. */
    Dialog("dialog");

    val word: String
        get() = when (this) {
            Approval -> "Approval"
            Question -> "Question"
            Plan -> "Plan"
            Dialog -> "Dialog"
        }

    /** What a thread is said to do while it waits. */
    val phrase: String
        get() = when (this) {
            Approval -> "needs approval"
            Question -> "has a question"
            Plan -> "has a plan"
            Dialog -> "waits on a dialog"
        }

    val symbol: Symbol
        get() = when (this) {
            Approval -> Symbol.Shield
            Question -> Symbol.MessageCircleQuestionMark
            Plan -> Symbol.ClipboardList
            Dialog -> Symbol.AppWindow
        }

    /** What the transcript says while the agent waits for it. */
    val waiting: String
        get() = when (this) {
            Approval -> "Waiting for your approval"
            Question -> "Waiting for your answer"
            Plan -> "Waiting for you to review the plan"
            Dialog -> "Waiting on a dialog on the screen"
        }

    companion object {
        fun of(raw: String): Ask? = entries.firstOrNull { it.raw == raw }
    }
}

/** The goal a thread's agent works towards, in the core's words. */
data class ThreadGoal(
    val state: State,
    val title: String,
    /** The goal on one line, or why it can't be met. */
    val text: String,
    /** All of the goal, and what the last check found. */
    val detail: String,
    val action: String,
    val actionHelp: String,
    /** What clearing it does, which the user is asked about first. Null once it ended. */
    val consequence: String?,
) {
    enum class State(val raw: String) { Active("active"), Met("met"), Failed("failed") }

    companion object {
        fun of(json: JSON): ThreadGoal? {
            val state = State.entries.find { it.raw == json.string("state") } ?: return null
            return ThreadGoal(
                state, title = json.string("title"), text = json.string("text"), detail = json.string("detail"),
                action = json.string("action"), actionHelp = json.string("action_help"), consequence = json.optionalString("consequence"),
            )
        }
    }
}

/** A system dialog on a server's screen, such as the keychain asking for a password. */
data class ScreenDialog(
    val id: String,
    val kind: Kind,
    /** What it says, when the server could read it. */
    val text: String?,
    /** Where it is, in parts of the screen's width and height from its top left corner. */
    val area: ScreenArea,
) {
    enum class Kind(val raw: String) {
        Password("password"), TouchId("touch_id"), Permission("permission"), Alert("alert"), Other("other");

        companion object {
            fun of(raw: String): Kind = entries.firstOrNull { it.raw == raw } ?: Other
        }
    }

    constructor(json: JSON) : this(
        id = json.string("id"),
        kind = Kind.of(json.string("kind")),
        text = json.optionalString("text"),
        area = json.obj("area")?.let(::ScreenArea) ?: ScreenArea(0.0, 0.0, 0.0, 0.0),
    )
}

/** A part of a screen, in parts of its width and height from its top left corner. */
data class ScreenArea(val x: Double, val y: Double, val width: Double, val height: Double) {
    constructor(json: JSON) : this(json.double("x"), json.double("y"), json.double("width"), json.double("height"))
}

/** Why a thread's agent stopped before it finished. */
sealed interface Interruption {
    /** The agent reached its usage limit. `resetsAt` is when it resets, when the agent said; with `continues` the thread goes on by itself then. */
    data class Limit(val resetsAt: Double?, val continues: Boolean) : Interruption

    /** The server restarted while the agent worked. */
    data object Restart : Interruption

    /** What a thread's status says of it. */
    val word: String
        get() = when (this) {
            is Limit -> "Limited"
            Restart -> "Interrupted"
        }

    val title: String
        get() = when (this) {
            is Limit -> "Usage limit reached"
            Restart -> "Interrupted"
        }

    val symbol: Symbol
        get() = when (this) {
            is Limit -> Symbol.Clock
            Restart -> Symbol.RefreshCw
        }

    /** When the thread goes on, or what it waits for to be continued. */
    fun detail(now: Double = Time.now()): String = when (this) {
        Restart -> "Server restarted before agent finished"
        is Limit -> when {
            resetsAt == null -> "Reset time unknown"
            resetsAt > now -> if (continues) "Continues at ${Time.stamp(resetsAt)}" else "Resets at ${Time.stamp(resetsAt)}"
            continues -> "Continues in a moment"
            else -> "The limit has reset"
        }
    }

    companion object {
        fun of(json: JSON): Interruption? = when (json.string("kind")) {
            "limit" -> Limit(json.optionalDouble("resets_at"), json.bool("continues"))
            "restart" -> Restart
            else -> null
        }
    }
}

data class Activity(
    val running: Boolean = false,
    val monitoring: Boolean = false,
    val thinking: Boolean = false,
    /** The agent is making its conversation shorter to go on with it. */
    val compacting: Boolean = false,
    /** When the compaction that runs began. Null from a server too old to say. */
    val compactingSince: Double? = null,
    /** How many agents it has started that still work. */
    val agents: Int = 0,
    val startedAt: Double? = null,
    /** The tool calls the running turn waits with until they are allowed or refused. */
    val approvals: List<Approval> = emptyList(),
    /** The messages that wait for the agent to take them. */
    val queued: List<QueuedMessage> = emptyList(),
    val context: ContextFill? = null,
    /** Its server is out of reach: this is what the agent did when the client last reached it. */
    val outOfReach: Boolean = false,
) {
    val busy: Boolean get() = running || monitoring

    /** When what the working line names began: the compaction while one runs, and otherwise the turn. */
    val workingSince: Double? get() = if (compacting) compactingSince else startedAt

    /** The agent at work on a message sent to it, until its server says how it is. Null when it works already or can't be reached. */
    fun startedBySending(): Activity? {
        if (running || outOfReach) return null
        return copy(running = true, startedAt = Time.now())
    }

    /** The message that started the agent is taken back: it rests again, unless its server said how it is since. */
    fun restingIfStill(started: Activity?): Activity {
        if (this != started) return this
        return copy(running = false, startedAt = null)
    }

    companion object {
        /** What the thread list says the agent does, until the thread's server says more. */
        fun of(thread: ThreadInfo) = Activity(running = thread.running, monitoring = thread.monitoring, outOfReach = thread.outOfReach)

        fun of(json: JSON, waiting: List<JSON>, context: JSON? = null, outOfReach: Boolean = false) = Activity(
            outOfReach = outOfReach,
            running = json.bool("running"),
            monitoring = json.bool("monitoring"),
            thinking = json.bool("thinking"),
            compacting = json.bool("compacting"),
            compactingSince = json.optionalDouble("compacting_since"),
            agents = json.int("agents"),
            startedAt = json.optionalDouble("started_at"),
            approvals = waiting.map(::Approval),
            // What the agent is told of the agents it started isn't the user's to send or take back.
            queued = json.objects("queued").filter { it.obj("notice") == null }.map(::QueuedMessage),
            context = context?.let(::ContextFill),
        )

        /** What is shown between sending a first message and the server saying the turn runs. */
        val starting: Activity get() = Activity(running = true, startedAt = Time.now())
    }
}

/** How much of its context window the thread's agent session takes. */
data class ContextFill(
    /** "22.7K". */
    val tokens: String,
    /** "200K", when the window is known. */
    val window: String?,
    /** Between 0 and 100, when the window is known. */
    val usedPercent: Double?,
    /** "11%", "<1%", when the window is known. */
    val used: String?,
    val tone: LimitsReport.Window.Tone,
) {
    constructor(json: JSON) : this(
        tokens = json.string("tokens"),
        window = json.optionalString("window"),
        usedPercent = json.optionalDouble("used_percent"),
        used = json.optionalString("used"),
        tone = LimitsReport.Window.Tone.entries.firstOrNull { it.raw == json.string("tone") } ?: LimitsReport.Window.Tone.Success,
    )

    companion object {
        /** A thread whose agent has no session yet: an empty bar. */
        val empty = ContextFill("Empty until first reply", null, 0.0, null, LimitsReport.Window.Tone.Success)
    }
}

/** The agents a thread's agent started, and theirs, as the thread shows them. */
data class ThreadChildren(
    val running: Int,
    /** The agents of the first few that work, whose avatars stand side by side. */
    val working: List<Agent>,
    /** Those that wait for the user, the one that has waited longest first. */
    val waiting: List<Waiting>,
    /** "Run greet.py needs your approval", "2 agents need you". */
    val waitingText: String?,
    /** "1 agent", "3 agents", which the agents strip says "working" after. */
    val runningCount: String?,
    /** "1 agent working", "3 agents working", while they work. */
    val runningText: String?,
    /** "Stop 1 agent?", "Stop 3 agents?", while they work. */
    val stopQuestion: String?,
    /** A side chat of the thread works. Its agents aren't the thread's. */
    val sideChatsWork: Boolean = false,
) {
    data class Waiting(val threadID: String, val title: String, val ask: Ask)

    constructor(json: JSON) : this(
        running = json.int("running"),
        working = json.strings("working").mapNotNull { Agent.of(it) },
        waiting = json.objects("waiting").map {
            Waiting(it.string("thread_id"), it.string("title"), Ask.of(it.string("ask")) ?: Ask.Approval)
        },
        waitingText = json.optionalString("waiting_text"),
        runningCount = json.optionalString("running_count"),
        runningText = json.optionalString("running_text"),
        stopQuestion = json.optionalString("stop_question"),
        sideChatsWork = json.bool("side_chats_work"),
    )
}

/** How an agent's CLI stands on a server: its version, its newest release and what updates it. */
data class AgentRelease(
    val agent: Agent,
    /** Null when it isn't installed there. */
    val version: String?,
    val latest: String?,
    /** What updates it, or installs it when it isn't installed. Null when the server can't tell how it was installed, or is too old to update agents. */
    val updateCommand: String?,
    val update: Update?,
) {
    sealed interface Update {
        data object Running : Update
        data class Failed(val message: String) : Update
    }

    /** Whether a newer release is out than the one installed. */
    val behind: Boolean
        get() = version?.let { Version.isOlder(it, than = latest) } ?: false

    val updating: Boolean get() = update == Update.Running

    val failure: String? get() = (update as? Update.Failed)?.message

    companion object {
        fun of(json: JSON): AgentRelease? {
            val agent = Agent.of(json.string("agent")) ?: return null
            return AgentRelease(
                agent = agent,
                version = json.optionalString("version"),
                latest = json.optionalString("latest"),
                updateCommand = json.optionalString("update_command"),
                update = json.obj("update")?.let { update ->
                    if (update.string("state") == "failed") Update.Failed(update.string("message")) else Update.Running
                },
            )
        }
    }
}

/** A stop that asks first, since it ends the agents the thread started. */
data class StopQuestion(val threadID: String, val question: String)

/** Clearing a goal the agent hasn't reached, which asks first. */
data class ClearGoalQuestion(val threadID: String, val consequence: String)

/** A program asks to run `command` in its thread's folder. */
data class UiConfirm(val threadID: String, val rowID: String, val callID: Long, val command: String)

/** How an agent is doing, which the dot on its avatar shows. */
enum class AgentState(val raw: String) {
    /** `Limited`: it reached its account's usage limit, and waits for the limit to reset. */
    Working("working"), Waiting("waiting"), Limited("limited"), Done("done"), Failed("failed"), Stopped("stopped");

    /** Its word is in its colour: one that is done or works says so quietly. */
    val flagged: Boolean get() = this == Waiting || this == Limited || this == Failed || this == Stopped

    companion object {
        fun of(raw: String?) = entries.firstOrNull { it.raw == raw } ?: Done
    }
}

/** An agent the thread's agent started. What it did is a transcript of its own, or a thread of its own when it was started through your server. */
data class AgentInfo(
    /** The tool call that started it. */
    val id: String,
    /** The agent that started it, when the thread's own didn't. */
    val parent: String?,
    val title: String,
    val kind: String?,
    val status: ToolStatus,
    val state: AgentState,
    /** Whether it is listed under the previous agents: it and every agent of its family ended. */
    val previous: Boolean,
    /** "Working", "Needs approval", "Failed". */
    val label: String,
    /** What it is doing now, or what it reported once it has ended. */
    val detail: String,
    val startedAt: Double,
    val durationMs: Int?,
    /** How much of its context it takes. */
    val tokens: Int?,
    /** What it has spent, when it was started through your server. */
    val costUSD: Double? = null,
    /** The thread it works in, when it was started through your server. */
    val threadID: String? = null,
    /** The agent it runs as, whose logo it shows, when that is known. */
    val agent: Agent? = null,
    /** The model's short name, "Opus 5.5". */
    val model: String? = null,
    /** The account's name, when its agent has more than one. */
    val account: String? = null,
    /** It runs through the account's gateway. */
    val gateway: Boolean = false,
    /** It is pinned to the gateway's account it names. */
    val pinned: Boolean = false,
    /** The other server its thread is on, and that server's name. */
    val serverID: String? = null,
    val server: String? = null,
    /** The bot that answered what it was asked, whose face it shows and whose chat it opens. */
    val bot: GroupFace? = null,
) {
    constructor(json: JSON) : this(
        id = json.string("id"),
        parent = json.optionalString("parent"),
        title = json.string("title"),
        kind = json.optionalString("kind"),
        status = ToolStatus.of(json.string("status")),
        state = AgentState.of(json.string("state")),
        previous = json.bool("previous"),
        label = json.string("label"),
        detail = json.string("detail"),
        startedAt = json.double("started_at"),
        durationMs = json.optionalInt("duration_ms"),
        tokens = json.optionalInt("tokens"),
        costUSD = json.optionalDouble("cost_usd"),
        threadID = json.optionalString("thread_id"),
        agent = Agent.of(json.optionalString("agent")),
        model = json.optionalString("model"),
        account = json.optionalString("account"),
        gateway = json.bool("gateway"),
        pinned = json.bool("pinned"),
        serverID = json.optionalString("server_id"),
        server = json.optionalString("server"),
        bot = json.obj("bot")?.let(GroupFace::of),
    )

    val working: Boolean get() = status == ToolStatus.Running

    /** "21K context · $4.2", as far as each is known. */
    val usage: String?
        get() {
            val parts = listOfNotNull(tokens?.let { "${it.toLong().abbreviated} context" }, costUSD?.let(::cost))
            return if (parts.isEmpty()) null else parts.joinToString(" · ")
        }
}

/** How a tool call went. */
enum class ToolStatus(val raw: String) {
    Running("running"), Succeeded("succeeded"), Failed("failed");

    companion object {
        fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Succeeded
    }
}

/** A message sent while the agent was working. The transcript shows it as its last rows until the agent takes it. */
data class QueuedMessage(
    val id: String,
    val text: String,
    /** The files attached to it, as paths on the server. */
    val attachments: List<String>,
    /** The images and videos among them, by their path. */
    val media: Map<String, AttachedFile>,
    /** What the user picked to answer it. */
    val runsWith: RunSettings? = null,
) {
    constructor(json: JSON) : this(
        id = json.string("id"),
        runsWith = json.obj("runs_with")?.let { RunSettings(it) },
        text = json.string("text"),
        attachments = json.strings("attachments"),
        media = json.objects("media").filter { !it.bool("file") }.reversed().associate { media ->
            media.string("src") to AttachedFile("", media.string("id"), media.bool("video"), media.optionalString("poster"))
        },
    )
}

/** A message on its way to its server, as the core's outbox keeps it until the server has it. A thread's first message has the draft it was written in, whose id the thread takes. */
data class OutgoingMessage(
    val id: String,
    val serverID: String,
    val threadID: String,
    val startsThread: Boolean,
    val text: String,
    val paths: List<String>,
    /** The attachments as the client showed them when it was sent. */
    val attachments: List<AttachedFile>,
    val draft: ThreadDraft?,
    /** The thread whose side chat it starts. */
    val sideChatOf: String?,
    val sentAt: Double,
    /** Why it hasn't reached its server yet. */
    val error: String?,
) {
    constructor(json: JSON) : this(
        id = json.string("id"),
        serverID = json.string("server_id"),
        threadID = json.string("thread_id"),
        startsThread = json.obj("new_thread") != null,
        text = json.string("text"),
        paths = json.strings("attachments"),
        attachments = json.obj("shown")?.objects("attachments")?.map(::AttachedFile).orEmpty(),
        draft = json.obj("shown")?.obj("draft")?.let(ThreadDraft::of),
        sideChatOf = json.obj("new_thread")?.optionalString("side_chat_of"),
        sentAt = json.double("sent_at"),
        error = json.optionalString("error"),
    )

    /** What the client keeps with it in the outbox to show it again. */
    companion object {
        fun shown(attachments: List<AttachedFile>, draft: ThreadDraft?): Map<String, Any?> =
            mapOf("attachments" to attachments.map { it.json }, "draft" to draft?.json)
    }
}

/** A file attached to a message, as the transcript shows it. An image or a video names the file the core has it under, and a video the image that stands for it until it plays. Any other `file` the core has is one to download. */
data class AttachedFile(
    val name: String, val media: String?, val video: Boolean, val poster: String?, val file: Boolean = false, val size: Long = 0,
) {
    constructor(json: JSON) : this(
        json.string("name"), json.optionalString("media"), json.bool("video"), json.optionalString("poster"), json.bool("file"), json.long("size"),
    )

    val json: Map<String, Any?> get() = mapOf("name" to name, "media" to media, "video" to video, "poster" to poster, "file" to file, "size" to size)

    /** Shown as a tile with its picture, not by its name. */
    val pictured: Boolean get() = media != null && !file

    /** The image a tile of it shows. */
    val picture: String? get() = if (video) poster else media
}

/** A file in the composer: on its way to the server, or there and ready to be sent. */
data class Attachment(
    val id: String,
    /** Where it is on this device. A file that came back from a queued message is only on its server. */
    val file: File?,
    val name: String,
    val bytes: Long?,
    val video: Boolean,
    /** Shown as a tile with its picture, not by its name. */
    val pictured: Boolean,
    val serverID: String,
    val state: State,
    /** Where it is on the server, once it is there. */
    val path: String? = null,
    val media: String? = null,
    val poster: String? = null,
    /** What it was marked up from, to be marked up again. */
    val markup: SavedMarkup? = null,
) {
    sealed interface State {
        /** Picked, and on its way to a file the client can read, as the photo picker gives it. */
        data object Preparing : State
        data class Uploading(val fraction: Double) : State
        data object Ready : State
        data class Failed(val message: String) : State
    }

    /** The name its marks count it by. The photo picker names a picked one only once it is copied. */
    val markedName: String get() = if (state != State.Preparing) name else if (video) "video.mp4" else "photo.jpg"

    val attached: AttachedFile get() = AttachedFile(name, media, media != null && video, poster)

    val viewed: ViewedMedia?
        get() {
            if (file != null) return ViewedMedia(name, video, ViewedMedia.Source.LocalFile(file), attachment = id)
            return media?.let { ViewedMedia(name, video, ViewedMedia.Source.Media(it), attachment = id) }
        }

    /** Its extension, as "PDF", when it has one. */
    val kind: String? get() = name.lastIndexOf('.').takeIf { it > 0 }?.let { name.substring(it + 1).uppercase() }?.ifEmpty { null }

    fun prepared(file: File): Attachment = copy(file = file, name = file.name, bytes = file.length(), state = State.Uploading(0.0))

    companion object {
        fun preparing(video: Boolean, serverID: String) = Attachment(
            id = UUID.randomUUID().toString(),
            file = null,
            name = if (video) "Video" else "Photo",
            bytes = null,
            video = video,
            pictured = true,
            serverID = serverID,
            state = State.Preparing,
        )

        fun of(file: File, serverID: String): Attachment {
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: ""
            val video = type.startsWith("video/")
            return Attachment(
                id = UUID.randomUUID().toString(),
                file = file,
                name = file.name,
                bytes = file.length().takeIf { file.exists() },
                video = video,
                pictured = video || type.startsWith("image/"),
                serverID = serverID,
                state = State.Uploading(0.0),
            )
        }

        fun of(path: String, shown: AttachedFile?, serverID: String) = Attachment(
            id = UUID.randomUUID().toString(),
            file = null,
            name = ServerPath.name(path),
            bytes = null,
            video = shown?.video == true,
            pictured = shown?.pictured == true,
            serverID = serverID,
            state = State.Ready,
            path = path,
            media = shown?.media,
            poster = shown?.poster,
        )
    }
}

/** An image or a video the viewer shows: a file on this device, or one the core has or fetches. */
data class ViewedMedia(
    val name: String,
    val video: Boolean,
    val source: Source,
    /** The composer's attachment it is, which marking it up replaces. */
    val attachment: String? = null,
    /** The size an SVG opens at, in dp: its row's, which it isn't enlarged past to fit. */
    val drawnSize: Pair<Float, Float>? = null,
    /** Its size in pixels, for the viewer to show its row's picture at at once. */
    val pixels: Pair<Float, Float>? = null,
    /** The row of the open thread it is shown in, for the viewer to offer Show in Chat. */
    val shownIn: ShownIn? = null,
) {
    sealed interface Source {
        data class LocalFile(val file: File) : Source
        data class Media(val id: String) : Source
    }
}

/** Where in the open thread an image or a video is shown: the row, and that row's item. */
data class ShownIn(val item: String, val row: String)

/**
 * What the viewer has open: the images and videos of the composer, of one message or of a whole thread
 * as far as they are loaded, the oldest first, and which of all of them is shown.
 */
data class Viewing(
    val items: List<ViewedMedia>,
    val index: Int,
    /** The thread it was opened from. */
    val threadID: String? = null,
    /** How many there are on either side of `items`, which aren't loaded yet. */
    val older: Int = 0,
    val newer: Int = 0,
    /** The list of the thread's images and videos it goes through, once it does. */
    val list: ThreadMedia.Listed? = null,
) {
    val count: Int get() = older + items.size + newer
    val item: ViewedMedia? get() = itemAt(index)
    /** The places of those that are loaded. */
    val loaded: IntRange get() = older until older + items.size
    /** Whether it goes from the newest to the oldest, as the Media tab shows them. */
    private val newestFirst: Boolean get() = list == ThreadMedia.Listed.Tab
    /** Where the one shown comes as the viewer goes through them. */
    val position: Int get() = positionOf(index)
    /** Whether more are to be loaded before the viewer comes to the last of those that are. */
    val runsOut: Boolean get() = index - loaded.first < FEW && older > 0 || loaded.last - index < FEW && newer > 0

    fun itemAt(place: Int): ViewedMedia? = items.getOrNull(place - older)

    fun positionOf(place: Int): Int = if (newestFirst) count - 1 - place else place

    fun placeAt(position: Int): Int = if (newestFirst) count - 1 - position else position

    /** `step` further through them, around the ends, or as it is while that one isn't loaded. */
    fun stepped(step: Int): Viewing {
        if (count == 0) return this
        val to = placeAt(Math.floorMod(position + step, count))
        return if (to in loaded) copy(index = to) else this
    }

    /**
     * With what the core has loaded of the thread now, staying on what is shown wherever it now is. Once
     * that is gone, it shows what took its place. One that isn't among them stays alone.
     */
    fun taking(media: ThreadMedia, list: ThreadMedia.Listed): Viewing {
        val all = media.items.map { it.viewed }
        val shown = item
        val place = shown?.let { placeOf(it, all, (index - media.older).takeIf { this.list != null }) }
        if (place == null && this.list == null) return this
        val taken = copy(items = all, older = media.older, newer = media.newer, list = list)
        if (place == null) return taken.copy(index = index.coerceIn(media.older, maxOf(media.older, taken.loaded.last)))
        return taken.copy(items = all.toMutableList().also { it[place] = shown }, index = media.older + place)
    }

    companion object {
        private const val FEW = 10
        const val PAGE = 30

        /** The thread's image or video among all of them. */
        fun ofThread(threadID: String, media: ThreadMedia, id: String): Viewing? {
            val place = media.items.indexOfFirst { it.id == id }.takeIf { it >= 0 } ?: return null
            val items = media.items.map { it.viewed }
            return Viewing(items, media.older + place, threadID, media.older, media.newer, ThreadMedia.Listed.Tab)
        }

        /** A message can show the same file twice, so where it was comes first. */
        private fun placeOf(media: ViewedMedia, all: List<ViewedMedia>, near: Int?): Int? {
            fun same(other: ViewedMedia) = other.source == media.source && other.shownIn == media.shownIn
            if (near != null && all.getOrNull(near)?.let(::same) == true) return near
            return all.indexOfFirst(::same).takeIf { it >= 0 }
                ?: all.indexOfFirst { it.source == media.source && it.shownIn?.item == media.shownIn?.item }.takeIf { it >= 0 }
        }
    }
}

/** A tool call the turn waits with until the user has answered it. */
data class Approval(
    val id: String,
    /** What is asked for: the tool, or what to do with a plan. */
    val title: String,
    /** What the tool acts on: the whole command, the file. */
    val target: String,
    /** The target's colours, as the core's `[start, length, palette index]` spans. */
    val targetSpans: IntArray,
    val symbol: Symbol,
    val ask: Ask,
    /** What the buttons that allow and refuse it say. */
    val allowLabel: String,
    val refuseLabel: String,
    /** The questions the agent asks with it; allowing it takes an answer to each. */
    val questions: List<Question>,
    /** The card of an ask the server made: to link its server to another, or to move the thread. */
    val card: AskCard? = null,
) {
    constructor(json: JSON) : this(
        id = json.string("id"),
        title = json.string("title"),
        target = json.string("target"),
        targetSpans = json.ints("spans"),
        symbol = toolSymbol(json.string("icon")),
        ask = Ask.of(json.string("ask")) ?: Ask.Approval,
        allowLabel = json.string("allow"),
        refuseLabel = json.string("refuse"),
        questions = json.objects("questions").map(::Question),
        card = AskCard.of(json.obj("card")),
    )

    override fun equals(other: Any?): Boolean =
        other is Approval && id == other.id && title == other.title && target == other.target && targetSpans.contentEquals(other.targetSpans) &&
            ask == other.ask && allowLabel == other.allowLabel && refuseLabel == other.refuseLabel && questions == other.questions && card == other.card

    override fun hashCode(): Int = id.hashCode()
}

/** The symbol of a tool, by the icon the core names. */
fun toolSymbol(icon: String): Symbol = when (icon) {
    "terminal" -> Symbol.SquareTerminal
    "file" -> Symbol.FileText
    "edit" -> Symbol.Pencil
    "search" -> Symbol.Search
    "web" -> Symbol.Globe
    "agent" -> Symbol.Bot
    "watch" -> Symbol.Eye
    "screen" -> Symbol.Monitor
    "question" -> Symbol.MessageCircleQuestionMark
    "todo" -> Symbol.ListChecks
    else -> Symbol.Wrench
}

data class Question(
    /** A word or two that says what it is about. */
    val header: String,
    val text: String,
    val options: List<Choice>,
    /** More than one option can be chosen. */
    val multiple: Boolean,
) {
    data class Choice(
        val label: String,
        val detail: String,
        /** The agent suggests it. */
        val recommended: Boolean,
    ) {
        val id: String get() = label
    }

    val id: String get() = text

    constructor(json: JSON) : this(
        header = json.string("header"),
        text = json.string("text"),
        options = json.objects("options").map { Choice(it.string("label"), it.string("detail"), it.bool("recommended")) },
        multiple = json.bool("multiple"),
    )
}

/** A command to run on a server's machine, with its colours as the core's `[start, length, palette index]` spans. */
data class InstallCommand(val command: String, val spans: List<Int>) {
    companion object {
        fun of(json: JSON) = InstallCommand(json.string("command"), json.ints("spans").toList())
    }
}

/** The systems a server's install command is written for. */
enum class ServerSystem(val label: String) {
    Unix("Linux & macOS"), Windows("Windows"),
}

data class EnrollToken(
    val command: String,
    val expiresAt: Double,
    /** The command's colours, as the core's `[start, length, palette index]` spans. */
    val spans: IntArray,
    /** The same command for a Windows server, in PowerShell. */
    val windows: InstallCommand? = null,
) {
    constructor(json: JSON) : this(
        json.string("command"),
        json.double("expires_at"),
        json.ints("spans"),
        json.obj("windows")?.let(InstallCommand::of),
    )

    /** The command to run on a server of this system. */
    fun install(system: ServerSystem): InstallCommand =
        windows?.takeIf { system == ServerSystem.Windows } ?: InstallCommand(command, spans.toList())

    fun isExpired(at: Double = Time.now()): Boolean = expiresAt <= at

    /** How long the command still works, as "14:59". */
    fun timeLeft(at: Double = Time.now()): String {
        val seconds = max(0, kotlin.math.ceil(expiresAt - at).toInt())
        return "%d:%02d".format(seconds / 60, seconds % 60)
    }

    override fun equals(other: Any?): Boolean = other is EnrollToken && command == other.command && expiresAt == other.expiresAt

    override fun hashCode(): Int = command.hashCode()
}

enum class GitHubState(val raw: String) {
    Ready("ready"), SignedOut("signed_out"), Missing("missing");

    companion object {
        fun of(raw: String?): GitHubState? = entries.firstOrNull { it.raw == raw }
    }
}

data class Repo(
    /** `owner/name`. */
    val name: String,
    val description: String?,
    val isPrivate: Boolean,
) {
    private val lowercasedName = name.lowercase()
    private val lowercasedRepoName = lowercasedName.substringAfter('/', lowercasedName)
    private val lowercasedDescription = description?.lowercase() ?: ""

    constructor(json: JSON) : this(json.string("name"), json.optionalString("description"), json.bool("private"))

    /** How well it answers a lowercased search, the best at 0: the name after the owner starting with it, then the whole name, then the name holding it, then the description. */
    fun rank(search: String): Int? = when {
        lowercasedRepoName.startsWith(search) -> 0
        lowercasedName.startsWith(search) -> 1
        lowercasedName.contains(search) -> 2
        lowercasedDescription.contains(search) -> 3
        else -> null
    }
}

/** The folders of a server under the path typed in the panel. */
data class FolderListing(
    val path: String,
    val typed: String,
    val parent: String?,
    val folders: List<Folder>,
) {
    data class Folder(
        val name: String,
        val path: String,
        /** What to type to look inside it. */
        val typed: String,
    )

    constructor(json: JSON) : this(
        path = json.string("path"),
        typed = json.string("typed"),
        parent = json.optionalString("parent"),
        folders = json.objects("folders").map { Folder(it.string("name"), it.string("path"), it.string("typed")) },
    )
}

/** An image in a project's folder that can be its icon. */
data class ProjectImage(
    val name: String,
    /** The folder it is in, inside the project's. Empty at its top. */
    val folder: String,
    val path: String,
) {
    constructor(json: JSON) : this(json.string("name"), json.string("folder"), json.string("path"))

    /** Its path inside the project's folder. */
    val inside: String get() = if (folder.isEmpty()) name else "$folder/$name"
}

/** "820", "1.5K", "45.7M", "123B", "1.2T": at most three significant digits. */
val Long.abbreviated: String
    get() {
        val units = listOf("", "K", "M", "B", "T")
        var value = abs(toDouble())
        var unit = 0
        while (value >= 999.5 && unit < units.size - 1) {
            value /= 1000
            unit += 1
        }
        val decimals = if (unit == 0 || value >= 100) 0 else if (value >= 10) 1 else 2
        var digits = "%.${decimals}f".format(java.util.Locale.ROOT, value)
        if (decimals > 0) digits = digits.trimEnd('0').trimEnd('.')
        return (if (this < 0) "-" else "") + digits + units[unit]
    }

val Int.abbreviated: String get() = toLong().abbreviated

private val integers = NumberFormat.getIntegerInstance()

/** "4,262", with the thousands set apart as the user's region does. */
val Int.grouped: String get() = integers.format(this)

/** Its first letter a capital, as what follows a dot starts: "Just now". */
val String.capitalizedFirst: String get() = replaceFirstChar { it.uppercase() }

object Time {
    fun now(): Double = System.currentTimeMillis() / 1000.0

    /** How long until the next whole second, on which every clock that counts seconds ticks, so that they are all redrawn in one frame. */
    fun untilNextSecond(): Long = 1000 - System.currentTimeMillis() % 1000

    /** "now", "5m", "3h", "2d": how long ago, as short as a sidebar needs. */
    fun ago(timestamp: Double, now: Double = now()): String {
        val seconds = max(0.0, now - timestamp)
        return when {
            seconds < 60 -> "now"
            seconds < 3600 -> "${(seconds / 60).toInt()}m"
            seconds < 86400 -> "${(seconds / 3600).toInt()}h"
            else -> "${(seconds / 86400).toInt()}d"
        }
    }

    /** "5m", "3h", "2d": how long until then, rounded up, as short as a sidebar needs. */
    fun left(timestamp: Double, now: Double = now()): String {
        val seconds = max(0.0, timestamp - now)
        return when {
            seconds < 60 -> "now"
            seconds < 3600 -> "${ceil(seconds / 60).toInt()}m"
            seconds < 86400 -> "${ceil(seconds / 3600).toInt()}h"
            else -> "${ceil(seconds / 86400).toInt()}d"
        }
    }

    /** The time of day alone, as a chat's bubble shows when it was sent. */
    fun clock(timestamp: Double): String =
        Instant.ofEpochMilli((timestamp * 1000).toLong()).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))

    /** The time of day, with the date before it when that isn't today. */
    fun stamp(timestamp: Double): String {
        val date = Instant.ofEpochMilli((timestamp * 1000).toLong()).atZone(ZoneId.systemDefault())
        val time = date.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
        if (date.toLocalDate() == LocalDate.now()) return time
        return "${date.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))}, $time"
    }

    /** "850ms", "12s", "3m 05s", "1h 02m". */
    fun duration(milliseconds: Int): String {
        if (milliseconds < 1000) return "${milliseconds}ms"
        val seconds = milliseconds / 1000
        if (seconds < 60) return "${seconds}s"
        return minutes(seconds)
    }

    /** "3m 05s", "1h 02m": the second unit always takes two digits, so a timer doesn't jump. */
    private fun minutes(seconds: Int): String =
        if (seconds < 3600) "${seconds / 60}m ${(seconds % 60).toString().padStart(2, '0')}s"
        else "${seconds / 3600}h ${(seconds % 3600 / 60).toString().padStart(2, '0')}m"

    /** A running timer: "5s", "12m 03s", "1h 03m". */
    fun elapsed(since: Double, now: Double = now()): String {
        val seconds = max(0, (now - since).toInt())
        if (seconds < 60) return "${seconds}s"
        return minutes(seconds)
    }
}

/** What the agents spent on the account's servers in a stretch of time, as the core added it up. */
data class UsageReport(
    /** Only the period's points, while the servers are asked. */
    val loading: Boolean,
    val costUSD: Double,
    val tokens: Long,
    val unpricedTokens: Long,
    val cacheSavingsUSD: Double,
    /** The part that went into writing titles, branch names, commit messages and pull requests. */
    val writingCostUSD: Double,
    val writingTokens: Long,
    /** When each bucket starts, in seconds since 1970. */
    val starts: List<Double>,
    val agents: List<Series>,
    val kinds: List<Line>,
    val models: List<Line>,
    val projects: List<Line>,
    val servers: List<Line>,
    /** The agents' accounts, only when an agent has more than one on a server. */
    val accounts: List<Line>,
) {
    data class Series(val agent: Agent, val costUSD: Double, val tokens: Long, val costPoints: List<Double>, val tokenPoints: List<Double>) {
        val id: Agent get() = agent
    }

    /** A model, a project, a server, an account or a kind of token, and its part of the whole. */
    data class Line(
        val name: String,
        val agent: Agent?,
        /** The server of a server's, a project's or an account's line. */
        val serverID: String?,
        /** The project's server, when more than one server spent. */
        val server: String?,
        val tokens: Long,
        val costUSD: Double?,
        val share: Double,
        /** An account that runs through the gateway, which its symbol after the name says. */
        val gateway: Boolean = false,
    ) {
        val id: String get() = "${agent?.raw ?: ""}/${serverID ?: ""}/$name"
    }

    companion object {
        operator fun invoke(json: JSON): UsageReport {
            val cost = json.double("cost_usd")
            val tokens = json.long("tokens")
            fun line(line: JSON, share: Double?) = Line(
                name = line.string("name"),
                agent = Agent.of(line.optionalString("agent")),
                serverID = line.optionalString("server_id"),
                server = line.optionalString("server"),
                tokens = line.long("tokens"),
                costUSD = line.optionalDouble("cost_usd"),
                share = share ?: line.double("share"),
                gateway = line.bool("gateway"),
            )
            return UsageReport(
                loading = json.bool("loading"),
                costUSD = cost,
                tokens = tokens,
                unpricedTokens = json.long("unpriced_tokens"),
                cacheSavingsUSD = json.double("cache_savings_usd"),
                writingCostUSD = json.double("writing_cost_usd"),
                writingTokens = json.long("writing_tokens"),
                starts = json.numbers("starts"),
                agents = json.objects("agents").map { series ->
                    Series(
                        Agent.of(series.string("agent")) ?: Agent.Claude, series.double("cost_usd"), series.long("tokens"),
                        series.numbers("cost_points"), series.numbers("token_points"),
                    )
                },
                kinds = json.objects("kinds").map { kind ->
                    val share = if (cost > 0) kind.double("cost_usd") / cost else kind.long("tokens").toDouble() / max(tokens, 1L)
                    line(kind, share)
                },
                models = json.objects("models").map { line(it, null) },
                projects = json.objects("projects").map { line(it, null) },
                servers = json.objects("servers").map { line(it, null) },
                accounts = json.objects("accounts").map { line(it, null) },
            )
        }
    }
}

/** The limit resets an account holds, one option for each kind, and who uses one: a server for one of its accounts, or the gateway for one of its own. */
data class LimitResets(
    /** "2 resets". */
    val title: String,
    /** "First expires in 9 days". */
    val detail: String?,
    val options: List<Option>,
    val target: Target,
) {
    data class Option(
        val id: String,
        /** "Weekly reset". */
        val title: String,
        /** "Refills the weekly limit · 2 left · Expires in 9 days". */
        val detail: String,
        val usable: Boolean,
        /** It can only be used at a limit it refills. */
        val atLimit: Boolean,
        /** Why it can't be used now. */
        val note: String?,
        /** "Use a weekly reset?" */
        val question: String,
        /** "Refills the weekly limit now. It spends 1 of the 2 left, and can't be undone." */
        val consequence: String,
    ) {
        constructor(json: JSON) : this(
            id = json.string("id"),
            title = json.string("title"),
            detail = json.string("detail"),
            usable = json.bool("usable"),
            atLimit = json.bool("at_limit"),
            note = json.optionalString("note"),
            question = json.string("question"),
            consequence = json.string("consequence"),
        )
    }

    sealed interface Target {
        val command: Map<String, Any?>

        data class Server(val serverID: String, val accountID: String) : Target {
            override val command get() = mapOf("type" to "server", "server_id" to serverID, "account_id" to accountID)
        }

        data class Gateway(val accountID: String) : Target {
            override val command get() = mapOf("type" to "gateway", "account_id" to accountID)
        }

        companion object {
            fun of(json: JSON): Target = when (json.string("type")) {
                "gateway" -> Gateway(json.string("account_id"))
                else -> Server(json.string("server_id"), json.string("account_id"))
            }
        }
    }

    constructor(json: JSON) : this(
        title = json.string("title"),
        detail = json.optionalString("detail"),
        options = json.objects("options").map(LimitResets::Option),
        target = Target.of(json.obj("target") ?: EmptyJSON),
    )
}

/** How much of their plans the agents' accounts have used: a section for each account, a row for each of its windows, and what kept a server from saying. */
data class LimitsReport(
    val sections: List<Section>,
    val notes: List<String>,
) {
    data class Section(
        val agent: Agent,
        /** The account's name on the server. */
        val name: String?,
        /** Who is signed in. */
        val account: String?,
        val plan: String?,
        val serverIDs: List<String>,
        val servers: List<String>,
        val windows: List<Window>,
        /** Why there are no windows. */
        val note: String?,
        /** One of the gateway's accounts. */
        val gateway: Boolean = false,
        val resets: LimitResets? = null,
    ) {
        val id: String get() = "${agent.raw}/${name ?: ""}/${account ?: serverIDs.joinToString(",")}/${note ?: ""}"
    }

    data class Window(
        val label: String,
        /** Between 0 and 100. */
        val usedPercent: Double,
        val used: String,
        val resetsIn: String?,
        val pace: Pace?,
        val tone: Tone,
    ) {
        enum class Pace(val raw: String) { Limited("limited"), Ahead("ahead"), On("on"), Under("under") }
        enum class Tone(val raw: String) { Success("success"), Pending("pending"), Warning("warning") }

        val id: String get() = label

        constructor(json: JSON) : this(
            label = json.string("label"),
            usedPercent = json.double("used_percent"),
            used = json.string("used"),
            resetsIn = json.optionalString("resets_in"),
            pace = Pace.entries.firstOrNull { it.raw == json.optionalString("pace") },
            tone = Tone.entries.firstOrNull { it.raw == json.string("tone") } ?: Tone.Success,
        )
    }

    companion object {
        operator fun invoke(json: JSON) = LimitsReport(
            sections = json.objects("sections").map { section ->
                Section(
                    agent = Agent.of(section.string("agent")) ?: Agent.Claude,
                    name = section.optionalString("name"),
                    account = section.optionalString("account"),
                    plan = section.optionalString("plan"),
                    serverIDs = section.strings("server_ids"),
                    servers = section.strings("servers"),
                    windows = section.objects("windows").map(::Window),
                    note = section.optionalString("note"),
                    gateway = section.bool("gateway"),
                    resets = section.obj("resets")?.let(::LimitResets),
                )
            },
            notes = json.strings("notes"),
        )
    }
}

/** What the servers found in the threads' messages for the sidebar's search, by thread. */
data class MessageSearch(
    val query: String = "",
    /** Some server may still answer. */
    val searching: Boolean = false,
    val matches: Map<String, MessageMatch> = emptyMap(),
    /** The threads found, best first, then what servers that answered later found. */
    val order: List<String> = emptyList(),
    /** The threads, bots and group chats whose names fit, best first. */
    val chats: List<PanelRanking.Row> = emptyList(),
) {
    companion object {
        fun of(json: JSON): MessageSearch {
            val found = json.objects("matches")
            return MessageSearch(
                query = json.string("query"),
                searching = json.bool("searching"),
                matches = found.reversed().associate { it.string("thread_id") to MessageMatch(it) },
                order = found.map { it.string("thread_id") }.distinct(),
                chats = json.objects("chats").map { PanelRanking.Row(it) },
            )
        }
    }
}

/** The message a search found a thread by, in parts that set off what was searched for. */
data class MessageMatch(
    /** The user wrote it, or else the agent. */
    val byUser: Boolean,
    val parts: List<Part>,
    /** The message, which the thread opens at. */
    val itemID: String? = null,
    /** The link that opens the thread at the words, and when they were said or highlighted, when AI found it. */
    val quote: String? = null,
    val passage: Passage? = null,
    val at: Double? = null,
) {
    /** What it is, when the user looked for it rather than for its chat. */
    enum class Passage { Message, Quote, Highlight }

    data class Part(val text: String, val matched: Boolean)

    constructor(json: JSON) : this(
        byUser = json.string("speaker") == "user",
        parts = json.objects("parts").map { Part(it.string("text"), it.bool("matched")) },
        itemID = json.optionalString("item_id"),
        quote = json.optionalString("quote"),
        passage = json.optionalString("passage")?.let { name -> Passage.entries.find { it.name.equals(name, ignoreCase = true) } },
        at = json.optionalDouble("at"),
    )
}

/** A server's machine as its sheet shows it, ready to draw. */
data class ServerStats(
    /** How long the machine has been up: "2d 10h". */
    val uptime: String,
    val rows: List<Row>,
) {
    sealed interface Shown {
        data object Loading : Shown
        data class Showing(val stats: ServerStats) : Shown

        /** The server can't say. */
        data object Unknown : Shown
    }

    /** What a sheet shows before its machine answers, and once it can't: the rows with nothing in them, so that nothing moves when the stats come. */
    data class Placeholders(val loading: ServerStats, val unknown: ServerStats) {
        constructor(event: JSON) : this(ServerStats(event.obj("loading") ?: EmptyJSON), ServerStats(event.obj("unknown") ?: EmptyJSON))
    }

    data class Row(
        val kind: Kind,
        val label: String,
        /** "2 cores", or the total. */
        val detail: String?,
        /** What is used of the total. */
        val used: String?,
        val value: String,
        /** The newest last. */
        val bars: List<Bar>,
        val fill: Bar?,
        /** The system whose mark goes before the value. */
        val mark: Mark?,
    ) {
        enum class Kind(val raw: String) { Cpu("cpu"), Memory("memory"), Download("download"), Upload("upload"), Disk("disk"), Os("os") }

        enum class Mark(val raw: String) { Macos("macos"), Ubuntu("ubuntu"), Debian("debian"), Fedora("fedora"), CentOS("centos"), RedHat("rhel"), RockyLinux("rocky"), AlmaLinux("alma"), ArchLinux("arch"), OpenSUSE("opensuse"), AlpineLinux("alpine"), NixOS("nixos"), Windows("windows"), Linux("linux") }

        constructor(json: JSON) : this(
            kind = Kind.entries.firstOrNull { it.raw == json.string("kind") } ?: Kind.Cpu,
            label = json.string("label"),
            detail = json.optionalString("detail"),
            used = json.optionalString("used"),
            value = json.string("value"),
            bars = json.objects("bars").map(::Bar),
            fill = json.obj("fill")?.let(::Bar),
            mark = Mark.entries.firstOrNull { it.raw == json.optionalString("mark") },
        )
    }

    /** How tall a bar is, or how full a meter, from 0 to 1, and its colour. */
    data class Bar(val height: Double, val tone: LimitsReport.Window.Tone) {
        constructor(json: JSON) : this(
            height = json.double("height"),
            tone = LimitsReport.Window.Tone.entries.firstOrNull { it.raw == json.string("tone") } ?: LimitsReport.Window.Tone.Success,
        )
    }

    constructor(json: JSON) : this(uptime = json.string("uptime"), rows = json.objects("rows").map(::Row))

    companion object {
        /** What a `server_stats` event says: the stats, or that they can't be shown. */
        fun shown(event: JSON): Shown = event.obj("stats")?.let { Shown.Showing(ServerStats(it)) } ?: Shown.Unknown
    }
}

/** What becomes of a thread's worktree once its pull request merges. */
enum class WorktreeCleanup(val wire: String, val title: String) {
    Off("off", "Off"),
    BuildFiles("build_files", "Build Files Only"),
    Delete("delete", "Whole Worktree");

    companion object {
        fun of(wire: String?): WorktreeCleanup = entries.firstOrNull { it.wire == wire } ?: Off
    }
}
