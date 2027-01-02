package app.motile.core

import app.motile.bot.BotFacts
import app.motile.composer.ChipRange
import app.motile.composer.SkillChip
import app.motile.platform.Symbol
import app.motile.settings.actionTitle
import app.motile.settings.failureWarning
import app.motile.settings.needsSignIn
import app.motile.settings.settingsDescription
import app.motile.settings.signInLabel
import app.motile.settings.signInWarning
import app.motile.settings.versionText
import app.motile.transcript.AgentContent
import app.motile.transcript.LiveTurn
import app.motile.transcript.MessageAvatar
import app.motile.transcript.ProseSource
import app.motile.transcript.RowModel
import app.motile.transcript.TextMarks
import app.motile.theme.Theme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Locale

class ModelsTest {
    private fun thread(id: String, position: Double, section: String = "active", doneAt: Double? = null, snoozedUntil: Double? = null) = ThreadInfo(
        json(
            "id" to id, "server_id" to "s", "title" to id, "project_id" to "p", "cwd" to "/", "agent" to "claude",
            "access" to "full", "created_at" to 1.0, "updated_at" to 1.0, "position" to position, "done_at" to doneAt,
            "snoozed_until" to snoozedUntil, "section" to section,
        ),
    )

    @Test
    fun numbersAreAbbreviatedToThreeDigits() {
        assertEquals("820", 820L.abbreviated)
        assertEquals("1.5K", 1500L.abbreviated)
        assertEquals("45.7M", 45_700_000L.abbreviated)
        assertEquals("1M", 999_999L.abbreviated)
        assertEquals("-2K", (-2000L).abbreviated)
    }

    @Test
    fun durationsReadAsShortAsTheyCan() {
        assertEquals("850ms", Time.duration(850))
        assertEquals("12s", Time.duration(12_000))
        assertEquals("3m 05s", Time.duration(185_000))
        assertEquals("12m 30s", Time.duration(750_000))
        assertEquals("1h 02m", Time.duration(3_720_000))
        assertEquals("now", Time.ago(100.0, now = 130.0))
        assertEquals("5m", Time.ago(0.0, now = 300.0))
        assertEquals("2d", Time.ago(0.0, now = 2 * 86400.0 + 5))
    }

    @Test
    fun theWorkingLineCountsFromTheCompactionWhileOneRuns() {
        val since = { more: Array<Pair<String, Any?>> ->
            Activity.of(json("running" to true, "started_at" to 10.0, *more), emptyList()).workingSince
        }
        assertEquals(10.0, since(arrayOf()))
        assertEquals(50.0, since(arrayOf("compacting" to true, "compacting_since" to 50.0)))
        assertNull("the turn's time isn't the compaction's on a server too old to say", since(arrayOf("compacting" to true)))
    }

    @Test
    fun aRunningTurnsFoldSaysHowLongAndAtWhichCall() {
        val label = { more: Array<Pair<String, Any?>> -> LiveTurn(json("words" to "Working", *more)).label(now = 22.0) }
        assertEquals("Working for 12s · Running make", label(arrayOf("since" to 10.0, "now" to "Running make")))
        assertEquals("Working for 12s", label(arrayOf("since" to 10.0)))
        assertEquals("Working…", label(arrayOf()))
        assertEquals("Waiting for your approval", LiveTurn(json("words" to "Waiting for your approval", "waits" to true)).label(now = 22.0))
    }

    /** Opus 5.6 took the place of Opus 5.5 in Claude Code, while Antigravity still lists it. */
    private val renewed = Server(
        json(
            "id" to "s", "name" to "studio", "state" to "connected",
            "short_model_names" to mapOf("claude-opus-5-5" to "Opus 5.5", "claude-opus-5-6" to "Opus 5.6"),
            "info" to mapOf(
                "protocol" to 64,
                "agent_accounts" to listOf("antigravity", "claude").map { mapOf("id" to it, "agent" to it, "name" to it) },
                "models" to listOf(
                    mapOf("id" to "claude-opus-5-5", "name" to "Claude Opus 5.5", "agent" to "antigravity", "account" to "antigravity"),
                    mapOf("id" to "claude-opus-5-6", "name" to "Claude Opus 5.6", "agent" to "claude", "account" to "claude", "efforts" to listOf("low", "high")),
                ),
            ),
        ),
    )

    @Test
    fun aThreadShowsTheModelItRunsWhenItsServerDoesntListIt() {
        fun running(id: String?) = renewed.running(id, "claude", Agent.Claude, effort = "high")
        assertEquals("Opus 5.6", running("claude-opus-5-6")?.shortName)
        assertEquals("Opus 5.5", running("claude-opus-5-5")?.shortName)
        assertEquals(listOf("high"), running("claude-opus-5-5")?.effortChoices)
        assertEquals("Claude Code", running(null)?.shortName)
        assertNull(renewed.running("gpt-6.2-sol", "codex", Agent.Codex, effort = null))
    }

    @Test
    fun aThreadSaysWhatItsLastTurnRanWithAndANewOneWhatItsFirstWill() {
        val set = arrayOf("id" to "t", "agent" to "codex", "agent_account" to "codex", "model" to "gpt-6.2-sol")
        assertEquals(RunSettings(Agent.Codex, "codex", "gpt-6.2-sol", null), ThreadInfo(json(*set)).ran)
        val run = mapOf("agent" to "claude", "agent_account" to "work", "model" to "claude-opus-5-5", "effort" to "high")
        assertEquals(RunSettings(Agent.Claude, "work", "claude-opus-5-5", "high"), ThreadInfo(json(*set, "last_run" to run)).ran)
    }

    @Test
    fun aDraftStaysWithItsAgentWhenItsModelIsOnlyAnothersNow() {
        assertEquals("claude-opus-5-6", Server.model("claude-opus-5-5", "claude", renewed.models)?.id)
        assertEquals("claude-opus-5-5", Server.model("claude-opus-5-5", "antigravity", renewed.models)?.id)
    }

    @Test
    fun versionsCompareNumberByNumber() {
        assertTrue(Version.isOlder("0.1.9", "0.1.10"))
        assertFalse(Version.isOlder("0.2.0", "0.1.99"))
        assertFalse(Version.isOlder("1.0", "1.0.0"))
        assertFalse(Version.isOlder("1.0", null))
    }

    @Test
    fun threadsAreListedHighestFirstAndPlacedWhereTheyBelong() {
        val listed = listOf(thread("c", 3.0), thread("b", 2.0), thread("a", 1.0))
        assertEquals(listOf("c", "b", "a"), listed.shuffled().sortedWith(ThreadInfo.order).map { it.id })
        assertEquals(1, listed.place(thread("x", 2.5)))
        assertEquals(3, listed.place(thread("x", 0.5)))
        assertEquals(1, listed.indexOfListed(listed[1]))
        assertNull(listed.indexOfListed(thread("x", 2.5)))
    }

    @Test
    fun anArchivedThreadIsListedByWhenItWasArchivedAndASnoozedOneBySoonestWake() {
        val archived = thread("d", 1.0, section = "archived", doneAt = 50.0)
        assertTrue(archived.isArchived)
        assertEquals(ThreadSection.Archived, archived.section)
        assertEquals(50.0, archived.listedAt, 0.0)
        val soon = thread("s", 1.0, section = "snoozed", snoozedUntil = 100.0)
        val later = thread("l", 1.0, section = "snoozed", snoozedUntil = 200.0)
        assertTrue(ThreadInfo.listed(soon, later))
    }

    @Test
    fun aDraftPreviewIsItsFirstLineOrItsAttachments() {
        assertEquals("Fix the bug", AppStore.preview("\n Fix the bug\nand more", emptyList()))
        assertEquals("2 attachments", AppStore.preview("  ", listOf("a.png", "b.png")))
        assertEquals("1 attachment", AppStore.preview("", listOf("a.png")))
        assertNull(AppStore.preview("", emptyList()))
    }

    @Test
    fun anAttachedFileItsServerKeptIsOfferedToDownloadNotPictured() {
        val shot = AttachedFile(json("name" to "shot.png", "media" to "abc.png", "size" to 10))
        val notes = AttachedFile(json("name" to "notes.txt", "media" to "bcd.txt", "file" to true, "size" to 5))
        assertTrue(shot.pictured)
        assertFalse(notes.pictured)
        assertEquals(5L, notes.size)
        assertFalse(Attachment.of("/up/2/notes.txt", notes, "s").pictured)
        assertFalse(Attachment.of("/up/3/old.txt", AttachedFile("old.txt", null, false, null), "s").pictured)

        val media = listOf(json("id" to "abc.png", "src" to "/up/1/shot.png"), json("id" to "bcd.txt", "src" to "/up/2/notes.txt", "file" to true))
        val queued = QueuedMessage(json("id" to "q", "text" to "", "attachments" to listOf("/up/1/shot.png", "/up/2/notes.txt"), "media" to media))
        assertEquals(setOf("/up/1/shot.png"), queued.media.keys)
    }

    @Test
    fun anAccountsFolderComesFromItsNameAndAvoidsTakenOnes() {
        val taken = AgentAccount.new(Agent.Claude).copy(folder = "~/.claude-work")
        val account = AgentAccount.new(Agent.Claude).copy(name = "Work")
        assertEquals("~/.claude-work-2", account.suggestedFolder(listOf(taken)))
        assertEquals("CLAUDE_CONFIG_DIR=~/.x claude auth login", account.copy(folder = "~/.x").signInCommand)
    }

    @Test
    fun anAntigravityAccountKeepsItsSignInInAGeminiFolder() {
        val account = AgentAccount(json("id" to "work", "agent" to "antigravity", "name" to "Work", "folder" to ""))
        assertEquals(Agent.Antigravity, account.agent)
        assertEquals("~/.gemini-work", account.suggestedFolder(emptyList()))
        assertEquals("agy acp --login", account.signInCommand)
        assertEquals("agy acp --login --gemini-dir ~/.gemini-work", account.copy(folder = "~/.gemini-work").signInCommand)
        val server = { protocol: Int -> Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("protocol" to protocol))) }
        assertEquals(listOf(true, false), listOf(52, 51).map { server(it).signsIn(Agent.Antigravity) })
    }

    @Test
    fun anOpenCodeAccountKeepsItsSignInsInADataFolder() {
        val account = AgentAccount(json("id" to "p", "agent" to "opencode", "name" to "Personal", "folder" to "", "email" to "OpenAI, OpenRouter", "plan" to ""))
        assertEquals(Agent.OpenCode, account.agent)
        assertEquals("OpenAI, OpenRouter", account.signedInAs)
        assertEquals("~/.local/share", account.usualFolder)
        assertEquals("~/.opencode-personal", account.suggestedFolder(emptyList()))
        assertEquals("opencode auth login", account.signInCommand)
        assertEquals("XDG_DATA_HOME=~/.opencode-personal opencode auth login", account.copy(folder = "~/.opencode-personal").signInCommand)
        val server = { protocol: Int -> Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("protocol" to protocol))) }
        assertEquals(listOf(true, false), listOf(65, 64).map { server(it).signsIn(Agent.OpenCode) })
    }

    @Test
    fun anAccountWhoseSignInStoppedWorkingAsksToSignInAgain() {
        val account = AgentAccount(json("id" to "work", "agent" to "claude", "name" to "Work", "folder" to "", "email" to "a@b.c"))
        assertEquals(listOf(false, null, "Sign In Again"), listOf(account.needsSignIn, account.signInWarning, account.signInLabel))
        for (email in listOf("a@b.c", null)) {
            val stopped = account.copy(email = email, signInAgain = true)
            assertEquals(listOf(true, "Sign in again", "Sign In Again"), listOf(stopped.needsSignIn, stopped.signInWarning, stopped.signInLabel))
        }
        val never = account.copy(email = null)
        assertEquals(listOf(true, "Not signed in", "Sign In"), listOf(never.needsSignIn, never.signInWarning, never.signInLabel))
    }

    @Test
    fun aSignInOpensItsPage() {
        val signIns = listOf("providers", "agent_gateway", "mcp_gateway").map { NeededSignIn(json("id" to it, "page" to it)) }
        assertEquals(listOf(SettingsSection.Accounts, SettingsSection.AgentGateway, SettingsSection.McpGateway), signIns.map { it.section })
        assertEquals(listOf(null, "1 sign-in stopped working", "2 sign-ins stopped working"), (0..2).map { signIns.take(it).summary })
    }

    @Test
    fun modelsOfSeveralProvidersAreListedByProviderUnderEachAccount() {
        fun model(id: String, agent: String, account: String, provider: String? = null) =
            mapOf("id" to id, "name" to "GPT-5", "agent" to agent, "account" to account, "provider" to provider)
        fun account(id: String, agent: String, name: String) = mapOf("id" to id, "agent" to agent, "name" to name)
        val info = mapOf(
            "protocol" to 65,
            "agent_accounts" to listOf(account("codex", "codex", "Default"), account("home", "opencode", "Home"), account("work", "opencode", "Work")),
            "models" to listOf(
                model("gpt-5", "codex", "codex"),
                model("openai/gpt-5", "opencode", "home", "OpenAI"),
                model("openrouter/openai/gpt-5", "opencode", "home", "OpenRouter"),
                model("openrouter/openai/gpt-5:free", "opencode", "home", "OpenRouter"),
                model("openai/gpt-5", "opencode", "work", "OpenAI"),
                model("gemini-4-neon", "antigravity", "antigravity"),
            ),
        )
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to info))
        val choices = AppStore.modelChoices(server, server.models)
        assertEquals(
            listOf("Codex" to null, "OpenAI" to "Home", "OpenRouter" to "Home", "OpenAI" to "Work"),
            choices.map { it.title to it.name },
        )
        assertEquals(listOf(1, 1, 2, 1), choices.map { it.models.size })
        assertEquals(choices.size, choices.map { it.id }.toSet().size)
        assertEquals(listOf("GPT-5", "GPT-5 · OpenAI", "GPT-5 · OpenRouter", "GPT-5 · OpenRouter", "GPT-5 · Antigravity"), server.writerModels.map { it.nameWithProvider })
    }

    @Test
    fun reposRankByTheNameAfterTheOwnerFirst() {
        val repo = Repo("motileapp/motile", "The command center", false)
        assertEquals(0, repo.rank("mot"))
        assertEquals(1, repo.rank("motilea"))
        assertEquals(3, repo.rank("command"))
        assertNull(repo.rank("zzz"))
    }

    @Test
    fun projectsAreFoundByEveryWordInTheirNameOrPath() {
        fun project(name: String, path: String) =
            Project(json("id" to name, "name" to name, "path" to path, "no_project" to false, "key" to name, "created_at" to 0.0), "s")
        val projects = listOf(project("motile", "/Users/yekta/projects/motile"), project("Notes", "/srv/notes"))
        assertEquals(projects, projects.matching("  "))
        assertEquals(listOf("motile"), projects.matching("YEKTA mot").map { it.name })
        assertEquals(listOf("Notes"), projects.matching("srv notes").map { it.name })
        assertTrue(projects.matching("motile srv").isEmpty())
    }

    @Test
    fun aMemoryFileIsNamedAndDescribedByItsKind() {
        fun file(path: String, kind: String, bytes: Int = 10, lines: Int = 1, by: String? = null) = MemoryFile(
            json("path" to path, "kind" to kind, "bytes" to bytes, "lines" to lines, "preview" to "", "changed_at" to 0.0, "by" to by),
        )
        val locale = Locale.getDefault()
        Locale.setDefault(Locale.US)
        try {
            assertEquals("December 2026", file("memory/journal/2026-12.md", "journal").name)
        } finally {
            Locale.setDefault(locale)
        }
        assertEquals("MEMORY.md", file("MEMORY.md", "index").name)
        assertEquals("trips.md", file("memory/trips.md", "topic").name)
        assertEquals("2026-13.md", file("memory/journal/2026-13.md", "journal").name)
        assertEquals("14 lines · 2h ago · You", file("MEMORY.md", "index", lines = 14, by = "You").detail(now = 2 * 3600.0))
        assertEquals("1 line · Just now", file("memory/trips.md", "topic").detail(now = 30.0))
        assertEquals("3 entries · 5m ago", file("memory/journal/2026-12.md", "journal", lines = 3).detail(now = 300.0))
        assertEquals("1 entry · 2d ago", file("memory/journal/2026-11.md", "journal").detail(now = 2 * 86400.0))
        assertEquals("Empty", file("memory/trips.md", "topic", bytes = 0, lines = 0, by = "You").detail(now = 300.0))
    }

    @Test
    fun aMemoryLinkOpensTheFileItNames() {
        assertEquals("memory/deploys.md", MemoryFile.pathOf("motile-memory:memory/deploys.md"))
        assertNull(MemoryFile.pathOf("https://motile.app"))
        assertNull(MemoryFile.pathOf("motile-memory:"))
        assertEquals("memory/my notes.md", MemoryFile.pathOf("motile-memory:memory/my%20notes.md"))
        assertEquals("memory/50%25 done.md", MemoryFile.pathOf("motile-memory:memory/50%2525%20done.md"))
        assertEquals("memory/c++.md", MemoryFile.pathOf("motile-memory:memory/c++.md"))
        assertEquals(MemoryFile.Kind.Topic, MemoryFile.of("memory/deploys.md").kind)
        assertEquals(MemoryFile.Kind.Journal, MemoryFile.of("memory/journal/2026-12.md").kind)
        val index = MemoryFile.of("MEMORY.md")
        assertEquals(MemoryFile.Kind.Index, index.kind)
        assertEquals("", index.preview)
        assertEquals(0, index.bytes)
    }

    @Test
    fun aJournalMonthOffersItsEarlierEntriesAPageAtATime() {
        assertEquals("Show 1 earlier entry", MemoryFile.showEarlier(1))
        assertEquals("Show 37 earlier entries", MemoryFile.showEarlier(37))
        assertEquals("Show 100 earlier entries", MemoryFile.showEarlier(250))
    }

    @Test
    fun aBotThatMonitorsIsBusyButNotRunning() {
        val bot = BotInfo.of(json("id" to "b", "running" to false, "monitoring" to true))
        assertEquals("Monitoring", BotFacts.state(bot))
        assertEquals(ChatSection.Working, bot.resting(null).section)
        assertEquals("Idle", BotFacts.state(BotInfo.of(json("id" to "b"))))
    }

    @Test
    fun aBotKeepsWhenItsMemoryLastChanged() {
        assertEquals(1765700000.5, BotInfo.of(json("id" to "b", "memory_changed_at" to 1765700000.5)).memoryChangedAt, 0.0)
        assertEquals(0.0, BotInfo.of(json("id" to "b")).memoryChangedAt, 0.0)
    }

    @Test
    fun aServerReadsItsInfoAndFallsBackToDefaultAccounts() {
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("version" to "0.1.2", "protocol" to 25)))
        assertEquals(Server.State.Connected, server.state)
        assertTrue(server.pullsDefaultBranch)
        assertFalse(server.signsInAccounts)
        assertEquals(listOf("claude", "codex"), server.agentAccounts.map { it.id })
        assertEquals("Default", server.account(null, Agent.Codex)?.name)
        assertFalse(server.removed)
    }

    @Test
    fun aServerReadsItsAgentsReleasesAndWhatTheirRowsSay() {
        val agents = listOf(
            mapOf("agent" to "codex", "version" to "0.176.0", "latest" to "0.177.3", "update_command" to "npm i -g @openai/codex"),
            mapOf("agent" to "claude", "version" to "2.1.284", "latest" to "2.1.284", "update_command" to "claude update"),
            mapOf("agent" to "antigravity", "update_command" to "install", "update" to mapOf("state" to "failed", "message" to "no network")),
        )
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("agents" to agents)))
        assertEquals(mapOf(Agent.Codex to "0.176.0", Agent.Claude to "2.1.284"), server.agents)
        assertEquals(listOf(Agent.Codex), server.agentsBehind.map { it.agent })
        val codex = server.release(Agent.Codex)!!
        assertEquals("v0.176.0 · v0.177.3 is available", codex.settingsDescription)
        assertEquals("Update", codex.actionTitle)
        assertEquals("Updating to v0.177.3", codex.copy(update = AgentRelease.Update.Running).settingsDescription)
        assertEquals("v0.176.0 · v0.177.3 is available. Update it the way you installed it.", codex.copy(updateCommand = null).settingsDescription)
        assertNull(codex.copy(updateCommand = null).actionTitle)
        val claude = server.release(Agent.Claude)!!
        assertEquals("v2.1.284 · Up to date", claude.settingsDescription)
        assertNull(claude.actionTitle)
        val antigravity = server.release(Agent.Antigravity)!!
        assertEquals("Not installed", antigravity.settingsDescription)
        assertEquals("no network", antigravity.failure)
        assertEquals("Try Again", antigravity.actionTitle)
        assertEquals("Install failed", antigravity.failureWarning)
        assertEquals("Install", antigravity.copy(update = null).actionTitle)
        assertEquals("Installing", antigravity.copy(update = AgentRelease.Update.Running).settingsDescription)
    }

    @Test
    fun theGatewaySaysItsVersionAndWhetherANewerOneIsOut() {
        val gateway = GatewayView(version = "0.1.267")
        assertNull(GatewayView().versionText("0.1.268"))
        assertEquals("v0.1.267", gateway.versionText(null))
        assertEquals("v0.1.267 · Up to date", gateway.versionText("0.1.267"))
        assertEquals("v0.1.267 · v0.1.268 is available", gateway.versionText("0.1.268"))
        assertTrue(gateway.behind("0.1.268"))
        assertFalse(gateway.behind("0.1.267"))
    }

    @Test
    fun aServerSaysWhereItsNewProjectsGoWithItsHomeAsTilde() {
        val server = { info: Map<String, Any?> -> Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to info)) }
        assertEquals("~/.motile/projects", server(mapOf("home" to "/home/me", "projects_folder" to "/home/me/.motile/projects")).shownProjectsFolder)
        assertEquals("/srv/projects", server(mapOf("home" to "/home/me", "projects_folder" to "/srv/projects")).shownProjectsFolder)
        assertEquals("~/projects", server(mapOf("home" to "/home/me")).shownProjectsFolder)
    }

    @Test
    fun aTakenFolderSaysWhetherItIsAProject() {
        val answer = { projectID: String? -> json("type" to "project_taken", "path" to "/home/me/.motile/projects/app", "project_id" to projectID, "free_name" to "app-2") }
        val project = ProjectTaken.of(answer("p1"), "s")!!
        assertEquals(ProjectTaken("s", "/home/me/.motile/projects/app", "p1", "app-2"), project)
        assertEquals("app", project.name)
        assertEquals("~/.motile/projects/app is already a project.", project.message("/home/me"))
        assertEquals("~/.motile/projects/app already exists.", ProjectTaken.of(answer(null), "s")!!.message("/home/me"))
        assertNull(ProjectTaken.of(json("type" to "project_added", "project_id" to "p1"), "s"))
    }

    @Test
    fun aServerReadsItsWritersAndAnOlderOnesTextModel() {
        val writers = mapOf("text" to mapOf("model" to "opus", "effort" to "high"), "dictation" to emptyMap<String, Any>(), "ask" to mapOf("effort" to "low"))
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("writers" to writers, "text_model" to "old")))
        assertTrue(server.picksWriters)
        assertEquals(WriterPick("opus", "high"), server.textWriter)
        assertEquals(WriterPick(), server.dictationWriter)
        assertEquals(WriterPick(null, "low"), server.askWriter)
        val older = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("text_model" to "opus")))
        assertFalse(older.picksWriters)
        assertEquals(WriterPick("opus"), older.textWriter)
        assertEquals(WriterPick(), older.askWriter)
    }

    @Test
    fun aServerReadsTheRoomierAccountsANewThreadStartsOn() {
        val info = mapOf(
            "protocol" to 31,
            "agent_accounts" to listOf(
                mapOf("id" to "claude", "agent" to "claude", "name" to "Yekta"),
                mapOf("id" to "work", "agent" to "claude", "name" to "Work"),
            ),
            "models" to listOf(mapOf("id" to "opus", "name" to "Opus 5.5", "agent" to "claude")),
        )
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to info, "roomier_accounts" to mapOf("claude" to mapOf("opus" to "work"))))
        assertEquals(mapOf("claude" to mapOf("opus" to "work")), server.roomierAccounts)
        assertEquals("work" to "opus", server.roomier(than = null, model = "opus"))
        assertNull(server.roomier(than = "work", model = "opus"))
    }

    @Test
    fun aDraftKeepsItsModelOnAnotherServerThatRunsIt() {
        fun server(accounts: List<String>, models: List<String>) = Server(
            json(
                "id" to "s", "name" to "studio", "state" to "connected",
                "info" to mapOf(
                    "protocol" to 31,
                    "agent_accounts" to accounts.map { mapOf("id" to it, "agent" to "claude", "name" to it) },
                    "models" to models.map { mapOf("id" to it, "name" to it, "agent" to "claude") },
                ),
            ),
        )
        val mini = server(listOf("claude", "work"), listOf("opus", "sonnet"))
        val book = server(listOf("claude", "home"), listOf("haiku", "sonnet"))
        assertEquals("sonnet" to "claude", book.keeps("sonnet", "claude", mini, null))
        assertEquals("sonnet" to "home", book.keeps("sonnet", "work", mini, "home"))
        assertEquals("sonnet" to "claude", book.keeps("sonnet", "work", mini, null))
        assertNull(book.keeps("opus", "claude", mini, null))
        assertNull(book.keeps(null, null, mini, null))
        assertNull(mini.keeps(null, null, book, null))
        assertEquals("sonnet" to "claude", mini.keeps("sonnet", null, book, null))
    }

    @Test
    fun anAgentsDefaultAccountIsItsFirstWhateverItsId() {
        val info = mapOf(
            "protocol" to 31,
            "agent_accounts" to listOf(
                mapOf("id" to "work", "agent" to "claude", "name" to "Work"),
                mapOf("id" to "claude", "agent" to "claude", "name" to "Yekta"),
                mapOf("id" to "home", "agent" to "codex", "name" to "Home"),
            ),
        )
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to info))
        assertEquals(listOf(true, false, true), server.agentAccounts.map(server::isDefault))
        assertEquals("work", server.account(null, Agent.Claude)?.id)
        assertEquals("work", server.account("gone", Agent.Claude)?.id)
        assertEquals("claude", server.account("claude", Agent.Claude)?.id)
    }

    @Test
    fun theGatewayAccountLeavesItsNameToTheSymbol() {
        val info = mapOf(
            "protocol" to 31,
            "agent_accounts" to listOf(
                mapOf("id" to "work", "agent" to "claude", "name" to "Work"),
                mapOf("id" to "gateway", "agent" to "claude", "name" to "Gateway", "gateway" to true),
                mapOf("id" to "seat", "agent" to "claude", "name" to "Seat", "gateway" to true, "pin" to "a"),
            ),
            "models" to listOf(mapOf("id" to "opus", "name" to "Opus 5.5", "agent" to "claude")),
        )
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to info))
        val opus = server.models.first()
        assertEquals("Opus 5.5 · Work", server.label(opus, "work"))
        assertEquals("Opus 5.5", server.label(opus, "gateway"))
        assertEquals("Opus 5.5 · Seat", server.label(opus, "seat"))
        assertEquals(listOf(false, true, true), listOf("work", "gateway", "seat").map { server.runsThroughGateway(it, Agent.Claude) })
        assertEquals(listOf(false, false, true), listOf("work", "gateway", "seat").map { server.runsPinned(it, Agent.Claude) })
    }

    @Test
    fun aProgramShowsItsSourceAndAnUnknownRowKeepsItsPlace() {
        val program = RowModel.parse(json("id" to "a/1", "item" to "a", "kind" to "ui", "source" to "root = Col([])", "complete" to true, "tree" to null))
        assertEquals("root = Col([])", (program?.kind as? RowModel.Kind.Ui)?.content?.code?.code)
        val unknown = RowModel.parse(json("id" to "a/2", "item" to "a", "kind" to "hologram"))
        assertEquals(RowModel.Kind.Unknown, unknown?.kind)
    }

    @Test
    fun aThreadWaitsForWhatTheAgentsItStartedWaitFor() {
        val waiting = mapOf("thread_id" to "c", "title" to "Run greet.py", "ask" to "question")
        val children = mapOf("running" to 2, "waiting" to listOf(waiting), "waiting_text" to "Run greet.py has a question")
        val base = thread("p", 1.0)
        val parent = ThreadInfo(json("id" to "p", "server_id" to "s", "agent" to "claude", "children" to children))
        assertTrue(parent.working)
        assertEquals(Ask.Question, parent.waitsFor)
        assertEquals("c", parent.children?.waiting?.first()?.threadID)
        assertFalse(base.working)
        assertNull(base.waitsFor)
        val child = ThreadInfo(json("id" to "c", "server_id" to "s", "agent" to "claude", "parent" to mapOf("thread_id" to "p")))
        assertEquals("p", child.parentID)
    }

    private fun startedThere(id: String, position: Double) = ThreadInfo(
        json(
            "id" to id, "server_id" to "s", "agent" to "claude", "created_at" to 1.0, "position" to position, "section" to "active",
            "parent" to mapOf("thread_id" to "p", "server" to "ymini2"),
        ),
    )

    private fun relisted(lists: MutableMap<ThreadSection, MutableList<ThreadInfo>>, before: ThreadInfo?, after: ThreadInfo?) =
        relist(before, after) { section, change -> change(lists.getOrPut(section) { mutableListOf() }) }

    @Test
    fun aThreadAnAgentOfAnotherServerStartedIsNotInTheSidebar() {
        assertTrue(thread("mine", 1.0).inSidebar)
        assertFalse(startedThere("there", 1.0).inSidebar)
    }

    @Test
    fun aListedThreadThatGainsAParentLeavesTheList() {
        val (first, second) = thread("first", 2.0) to thread("second", 1.0)
        val lists = mutableMapOf(ThreadSection.Active to mutableListOf(first, second))
        relisted(lists, second, startedThere("second", 1.0))
        assertEquals(listOf("first"), lists[ThreadSection.Active]?.map { it.id })
    }

    @Test
    fun aThreadThatArrivesWithAParentIsNeverListed() {
        val lists = mutableMapOf<ThreadSection, MutableList<ThreadInfo>>()
        val started = startedThere("there", 1.0)
        relisted(lists, null, started)
        relisted(lists, started, null)
        assertTrue(lists[ThreadSection.Active].orEmpty().isEmpty())
    }

    @Test
    fun aSideChatIsItsParentsAndKeepsItWorkingWithoutBeingOneOfItsAgents() {
        val sideChat = ThreadInfo(json("id" to "s", "server_id" to "s", "agent" to "claude", "parent" to mapOf("thread_id" to "p", "side" to true)))
        assertEquals("p", sideChat.parentID)
        assertEquals("p", sideChat.sideChatOf)
        val started = ThreadInfo(json("id" to "c", "server_id" to "s", "agent" to "claude", "parent" to mapOf("thread_id" to "p")))
        assertNull(started.sideChatOf)
        val parent = ThreadInfo(json("id" to "p", "server_id" to "s", "agent" to "claude", "children" to mapOf("running" to 0, "side_chats_work" to true)))
        assertEquals(ThreadSection.Working, parent.awakeSection)
        assertFalse(parent.working)
    }

    @Test
    fun aMessagesThreadLinksAreChipsThatOpenTheirThreads() {
        val link = "[Why clamp](motile://thread/s1/t1)"
        val chips = listOf(
            mapOf("start" to 0, "len" to 7, "name" to "review", "label" to "Review"),
            mapOf("start" to 8, "len" to link.length, "name" to "t1", "label" to "Why clamp", "thread" to mapOf("url" to "motile://thread/s1/t1", "written" to link)),
        )
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to "\$review $link", "skills" to chips))?.kind as? RowModel.Kind.User
        val spans = user?.text?.skills.orEmpty()
        assertEquals(listOf(ChipKind.Skill, ChipKind.Thread), spans.map { it.kind })
        assertEquals(listOf(null, "motile://thread/s1/t1"), spans.map { it.url })
        assertTrue(SkillSpan.mayBeIn("see $link"))
        assertFalse(SkillSpan.mayBeIn("see motile.app"))
    }

    @Test
    fun copyingAMessageGivesItsChipsAsWrittenAndItsParagraphsABlankLineApart() {
        val text = "@Ledger look at \$review\n\nthen ship"
        val chips = listOf(
            mapOf("start" to 0, "len" to 7, "name" to "ledger", "label" to "Ledger", "member" to mapOf("bot_id" to "b1", "name" to "Ledger", "color" to "blue")),
            mapOf("start" to 16, "len" to 7, "name" to "review", "label" to "Review"),
        )
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to text, "skills" to chips))?.kind as? RowModel.Kind.User
        val styled = user!!.text.styled.get(Theme.palette)
        val gap = styled.text.indexOf("\n\n")
        val first = styled.subSequence(0, gap)
        val second = styled.subSequence(gap + 2, styled.length)
        assertEquals(text, TextMarks.copied(listOf(first, second), "\n\n"))
        assertEquals("@Ledger look at \$review", TextMarks.copied(listOf(styled.subSequence(2, gap)), "\n\n"))
        assertEquals("then", TextMarks.copied(listOf(styled.subSequence(gap + 2, gap + 6)), "\n\n"))
        val member = user.text.skills.first().mention as MemberMention
        assertEquals(ChipKind.Member, user.text.skills.first().kind)
        assertEquals("@Ledger", member.written)
        assertEquals(member, ChipMention.ofMark(member.mark))
    }

    @Test
    fun aServerAMessageNamesIsAChipWithItsIconThatKeepsItsLink() {
        val link = "[studio](motile://server/ab12)"
        val chip = mapOf(
            "start" to 10, "len" to link.length, "name" to "ab12", "label" to "studio",
            "server" to mapOf("id" to "ab12", "icon" to "mac-studio", "written" to link),
        )
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to "Run it on $link", "skills" to listOf(chip)))?.kind as? RowModel.Kind.User
        val span = user?.text?.skills.orEmpty().single()
        val server = ServerMention("ab12", "mac-studio", link)
        assertEquals(ChipKind.Server, span.kind)
        assertEquals(server, span.mention)
        assertEquals(link, span.written)
        assertEquals(server, ChipMention.ofMark(server.mark))
        assertEquals(TextMarks.server, TextMarks.of(span.kind))
        assertTrue(SkillSpan.mayBeIn("Run it on $link"))
        assertEquals(server, SkillRow(json("name" to "ab12", "label" to "studio", "server" to chip["server"])).mention)
    }

    @Test
    fun aServerGroupAMessageNamesIsAChipWithItsIconThatKeepsItsLink() {
        val id = "0b9f6c1e-4d2a-4f7e-9a3b-5c8d7e6f1a2b"
        val link = "[Minis](motile://server-group/$id)"
        val named = mapOf("id" to id, "icon" to "group", "written" to link, "group" to true)
        val chip = mapOf("start" to 10, "len" to link.length, "name" to id, "label" to "Minis", "server" to named)
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to "Run it on $link", "skills" to listOf(chip)))?.kind as? RowModel.Kind.User
        val span = user?.text?.skills.orEmpty().single()
        val group = ServerMention(id, "group", link, group = true)
        assertEquals(ChipKind.Server, span.kind)
        assertEquals(group, span.mention)
        assertEquals(Symbol.Group, group.symbol)
        assertEquals("motile://server-group/$id/group $link", group.mark)
        assertEquals(group, ChipMention.ofMark(group.mark))
        assertTrue(SkillSpan.mayBeIn("Run it on $link"))
        val mini = ServerMention(id, "mac-mini", link, group = true)
        assertEquals(Symbol.MacMini, mini.symbol)
        assertEquals(mini, ChipMention.ofMark(mini.mark))
        assertEquals(mini, SkillRow(json("name" to id, "label" to "Minis", "server" to named + ("icon" to "mac-mini"))).mention)
    }

    @Test
    fun aBotAMessageLinksIsAChipWithItsFaceThatKeepsItsLink() {
        val link = "[Scout](motile://bot/s1/b1)"
        val member = mapOf("bot_id" to "b1", "name" to "Scout", "color" to "bot-blue", "written" to link)
        val chip = mapOf("start" to 4, "len" to link.length, "name" to "b1", "label" to "Scout", "member" to member)
        val asker = mapOf("bot_id" to "b2", "name" to "Ledger", "color" to "bot-green")
        val user = RowModel.parse(
            json("id" to "u", "item" to "u", "kind" to "user", "text" to "Ask $link", "skills" to listOf(chip), "avatar" to "none", "sender_bot" to asker),
        )?.kind as? RowModel.Kind.User
        val span = user?.text?.skills.orEmpty().single()
        val mention = span.mention as MemberMention
        assertEquals(ChipKind.Member, span.kind)
        assertEquals(link, mention.written)
        assertEquals(link, span.written)
        assertTrue(span.isLink)
        assertEquals(mention, ChipMention.ofMark(mention.mark))
        assertTrue(SkillSpan.mayBeIn("Ask $link"))
        assertEquals(mention, SkillRow(json("name" to "b1", "label" to "Scout", "member" to member)).mention)
        assertEquals("b2", user?.senderBot?.botID)
        assertEquals(MessageAvatar.None, user?.avatar)
    }

    @Test
    fun aMessagesQuoteAndReplyLinksAreChipsThatBringTheirRepliesIntoSight() {
        val quoted = "[the clamp keeps](motile://quote/s1/t1/i1)"
        val answered = "[Done, the tests pass](motile://reply/s1/t1/i2)"
        val text = "$quoted why? $answered"
        fun chip(start: Int, written: String, kind: String, item: String) = mapOf(
            "start" to start, "len" to written.length, "name" to item, "label" to "label",
            "quote" to mapOf("kind" to kind, "server_id" to "s1", "thread_id" to "t1", "item_id" to item, "written" to written),
        )
        val chips = listOf(chip(0, quoted, "quote", "i1"), chip(quoted.length + 6, answered, "reply", "i2"))
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to text, "skills" to chips))?.kind as? RowModel.Kind.User
        val spans = user?.text?.skills.orEmpty()
        assertEquals(listOf(ChipKind.Quote, ChipKind.Reply), spans.map { it.kind })
        assertEquals(listOf(quoted, answered), spans.map { it.written })
        assertEquals(ChipQuote(true, "s1", "t1", "i2", answered), spans[1].quote)
        assertEquals(listOf(TextMarks.quote, TextMarks.reply), spans.map { TextMarks.of(it.kind) })
        assertTrue(spans.all { it.kind.isLink })
        assertTrue(SkillSpan.mayBeIn("see $quoted"))
        assertTrue(SkillSpan.mayBeIn("see $answered"))
        assertEquals(RevealLight.Reply, RevealLight.of("reply"))
        assertEquals(RevealLight.Media, RevealLight.of("media"))
        assertNull(RevealLight.of(null))
    }

    @Test
    fun aMessagesMarkOfAnAttachedFileIsAChipOfItsKindThatOpensIt() {
        fun chip(start: Int, written: String, name: String, index: Int, kind: String) = mapOf(
            "start" to start, "len" to written.length, "name" to name, "label" to name,
            "attachment" to mapOf("index" to index, "kind" to kind, "written" to written),
        )
        val chips = listOf(chip(5, "[Image #1]", "a.png", 1, "image"), chip(19, "[File #1]", "notes.txt", 0, "file"))
        val text = "Make [Image #1] as [File #1] says"
        val user = RowModel.parse(json("id" to "u", "item" to "u", "kind" to "user", "text" to text, "skills" to chips))?.kind as? RowModel.Kind.User
        val spans = user?.text?.skills.orEmpty()
        assertEquals(listOf(ChipKind.AttachedImage, ChipKind.AttachedFile), spans.map { it.kind })
        assertEquals(listOf<Int?>(1, 0), spans.map { it.attachment })
        assertEquals(listOf("[Image #1]", "[File #1]"), spans.map { it.written })
        assertEquals(listOf("a.png", "notes.txt"), spans.map { it.label })
        assertTrue("a mark is whole without a space after it", spans[0].ended("[Image #1]", atEnd = false))
        assertTrue(SkillSpan.mayBeIn("like [Video #2]"))
    }

    @Test
    fun theComposersChipsShowInTheMessageSentAsTheCoreReadsThem() {
        val answered = "[Done, the tests pass](motile://reply/s1/t1/i2)"
        val thread = "[Fix it](motile://thread/s1/t1)"
        val reply = ChipRange(0, answered, "i2", "Done", ChipKind.Reply).span
        assertEquals(SkillSpan(0, answered.length, "i2", "Done", ChipKind.Reply, written = answered, quote = ChipQuote(true, "s1", "t1", "i2", answered)), reply)
        val link = ChipRange(5, thread, "t1", "Fix it", ChipKind.Thread).span
        assertEquals("motile://thread/s1/t1", link.url)
        assertNull(link.quote)
        assertEquals(SkillSpan(3, 7, "review", "Review"), ChipRange(3, "\$review", "review", "Review").span)
        assertNull(ChipQuote.of("[words](motile://quote/s1/t1)"))
    }

    @Test
    fun aReplysThreadLinkShowsAsItsChipWithWhatFollowsMovedPastIt() {
        val chip = mapOf("start" to 4, "len" to 6, "name" to "t1", "label" to "Fix it", "thread" to mapOf("url" to "motile://thread/t1"))
        val source = ProseSource(
            json(
                "text" to "See Fix it now.\n", "runs" to listOf(listOf(11, 3, 1)), "links" to emptyList<Any>(),
                "paras" to listOf(mapOf("start" to 0, "len" to 16, "kind" to "body")), "chips" to listOf(chip),
            ),
        )
        val shown = SkillChip.shown("Fix it", ChipKind.Thread)
        val extra = shown.length - 6
        assertEquals("See ${shown} now.\n", source.text)
        assertEquals(listOf(4 to shown.length), source.chips.map { it.start to it.length })
        assertEquals(listOf(11 + extra, 3, 1), source.runs.single().toList())
        assertEquals(16 + extra, source.paras.single().length)
        assertEquals("See Fix it now.\n", source.plain())
        assertEquals(listOf(11 + extra until 14 + extra), source.shown(FoundMarks(listOf(11 until 14), 0))?.ranges)
        assertEquals(11, source.written(11 + extra))
        assertEquals(4, source.written(6))
    }

    @Test
    fun aReplysFileChipOpensItsFileAtItsLinesAndCopiesAsItsPath() {
        val file = mapOf("path" to "src/serve.rs", "line" to 88, "end_line" to 90, "written" to "src/serve.rs#L88-L90")
        val chip = mapOf("start" to 4, "len" to 18, "name" to "src/serve.rs", "label" to "serve.rs · L88–90", "file" to file)
        val source = ProseSource(
            json(
                "text" to "See \u00a0serve.rs · L88–90 now.\n", "runs" to emptyList<Any>(), "links" to emptyList<Any>(),
                "paras" to listOf(mapOf("start" to 0, "len" to 28, "kind" to "body")), "chips" to listOf(chip),
            ),
        )
        val shown = SkillChip.shown("serve.rs · L88–90", ChipKind.File)
        assertEquals("See ${shown} now.\n", source.text)
        val span = source.chips.single()
        assertEquals(ChipKind.File, span.kind)
        assertEquals(ChipFile("src/serve.rs", 88, 90, "src/serve.rs#L88-L90"), span.file)
        assertEquals(TextMarks.file, TextMarks.of(span.kind))
        assertEquals("See src/serve.rs#L88-L90 now.\n", source.plain())
    }

    @Test
    fun aSideChatStartsFromSideOrBtwAtTheStartOfAMessage() {
        assertTrue(SideChats.asks("/side why clamp?"))
        assertTrue(SideChats.asks("  /btw what is next"))
        assertTrue(SideChats.asks("/side"))
        assertTrue(SideChats.asks("\$btw are we done?"))
        assertFalse(SideChats.asks("/sidebar is broken"))
        assertFalse(SideChats.asks("see /side"))
    }

    @Test
    fun aForkStartsFromForkAtTheStartOfAMessage() {
        assertTrue(Forks.asks("/fork"))
        assertTrue(Forks.asks("  /fork try it with a queue"))
        assertTrue(Forks.asks("\$fork and go on"))
        assertFalse(Forks.asks("/forklift is broken"))
        assertFalse(Forks.asks("see /fork"))
    }

    @Test
    fun aThreadForksWhileItRestsAndMergesBackWhileThereIsSomethingNew() {
        val thread = ThreadInfo(json("id" to "f", "forks" to true, "merges_into" to "t"))
        assertTrue(thread.canFork)
        assertEquals("t", thread.mergesInto)
        assertFalse(ThreadInfo(json("id" to "f", "forks" to true, "running" to true)).canFork)
        assertFalse(ThreadInfo(json("id" to "f")).canFork)
    }

    @Test
    fun anAgentsRowSaysWhatItRunsOnThenWhatItDoesOrElseItsWord() {
        fun agent(vararg extra: Pair<String, Any?>) = RowModel.parse(
            json("id" to "t1", "item" to "t1", "kind" to "agent", "title" to "Review", "state" to "waiting", "label" to "Needs approval", "flagged" to true, "started_at" to 1.0, *extra),
        )?.kind as? RowModel.Kind.Agent
        val running = agent("agent" to "codex", "runs_on" to "6.1-Sol · work", "detail" to "Reading a.rs", "thread" to "c", "card" to "last")?.content
        assertEquals("6.1-Sol · work · Reading a.rs", running?.line?.text)
        assertEquals(Agent.Codex, running?.agent)
        assertEquals(AgentState.Waiting, running?.state)
        assertEquals(AgentContent.Card.Last, running?.card)
        assertEquals("c", running?.thread)
        val bare = agent()?.content
        assertEquals("Needs approval", bare?.line?.text)
        assertNull(bare?.card)
        val proxied = agent("runs_on" to "Opus 5.5", "gateway" to true, "detail" to "Reading a.rs")?.content
        assertEquals("Opus 5.5 Gateway · Reading a.rs", proxied?.line?.text)
        assertEquals("Gateway · Needs approval", agent("gateway" to true)?.content?.line?.text)
        val pinned = agent("runs_on" to "Opus 5.5 · org-1@x.com", "gateway" to true, "pinned" to true, "detail" to "Reading a.rs")?.content
        assertEquals("Opus 5.5 Gateway, pinned · org-1@x.com · Reading a.rs", pinned?.line?.text)
    }

    @Test
    fun theQueueLeavesOutWhatTheAgentIsToldOfTheAgentsItStarted() {
        val notice = mapOf("thread_id" to "c", "title" to "Review", "event" to "finished")
        val queued = listOf(mapOf("id" to "1", "text" to "hi"), mapOf("id" to "2", "text" to "Review finished", "notice" to notice))
        val activity = Activity.of(json("queued" to queued), emptyList())
        assertEquals(listOf("1"), activity.queued.map { it.id })
    }
}
