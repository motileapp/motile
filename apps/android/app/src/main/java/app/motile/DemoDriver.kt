package app.motile

import android.os.Handler
import android.os.Looper
import androidx.compose.ui.layout.boundsInWindow
import app.motile.core.Access
import app.motile.core.AgentAccount
import app.motile.core.Agent
import app.motile.core.ChipQuote
import app.motile.core.MentionedModel
import app.motile.core.ModelMention
import app.motile.core.ComposerScope
import app.motile.core.CustomSnooze
import app.motile.core.DictationModel
import app.motile.core.TranscriptModel
import app.motile.core.VoiceTarget
import app.motile.core.CoreError
import app.motile.core.AppStore
import app.motile.core.Appearance
import app.motile.core.InstallCommand
import app.motile.core.LinksCanvas
import app.motile.core.LinksFrame
import app.motile.core.json
import app.motile.core.openQuote
import app.motile.core.quote
import app.motile.core.reply
import app.motile.core.runRoutine
import app.motile.core.PanelPage
import app.motile.core.Selection
import app.motile.core.SettingsEntry
import app.motile.core.SettingsSection
import app.motile.core.SkillMenuKey
import app.motile.core.skillKey
import app.motile.core.UsageModel
import app.motile.core.addToMessage
import app.motile.core.jsonOf
import app.motile.core.showInChat
import app.motile.layout.LocalDrawerHolder
import app.motile.notifications.Pushes
import app.motile.panel.PanelTab
import app.motile.platform.Platform
import app.motile.transcript.RowModel
import java.io.File
import java.util.concurrent.Executors
import app.motile.core.closePage
import app.motile.core.openPage
import app.motile.core.openNewBot
import app.motile.core.openNewGroup
import app.motile.core.openBotSettings
import app.motile.core.openGroupSettings
import app.motile.core.NewBot
import app.motile.core.NewGroup
import app.motile.core.createBot
import app.motile.core.createGroup
import app.motile.core.botServers
import app.motile.core.groupServers
import app.motile.core.groupableBots
import app.motile.core.openRoutineForm
import app.motile.core.closeRoutineForm
import app.motile.core.highlight
import app.motile.core.open
import app.motile.core.remove

/**
 * Drives the client without a finger, for looking at it in the emulator: `MOTILE_DEMO_SCRIPT`
 * names a file of steps, one a line, that is read again whenever it grows. scripts/do.sh writes
 * them; the steps are those of DemoDriverIOS.
 *
 *     sidebar open | sidebar close      shows or hides the sidebar
 *     thread <title>                    opens the thread with that title
 *     bot <name>, groupchat <title>     opens the bot's or the group chat's chat whose name has it
 *     page <slug>|close                 opens the open bot's page, or closes it and a program's page open over the screen
 *     member <name>                     opens the sheet of the bot an @mention's chip names
 *     makebot <name>, makegroup         makes a bot, or a group chat of the first server's first three bots
 *     new                               starts a new thread
 *     continue                          goes on from the open thread of an unlinked server
 *     type <text>                       writes in the composer
 *     send                              sends what is written
 *     switch <model id>                 picks the model for the next message
 *     unqueue                           takes the last queued message back into the composer
 *     dictation press|start|download|dismiss|stop|send|skip|cancel|remove  presses the microphone, or what dictation offers
 *     dictation server|device           sends what is dictated to the first server, or this device
 *     dictation hold|release            holds the microphone down, or lets it go
 *     dictation hold send|stop|cancel   moves the finger holding it to where letting go does that
 *     panel diff|files|agents|media|routines|pages|memory|members|close   opens a tab of the panel, or closes the panel
 *     panel full screen|exit full screen  shows the server's screen over the whole screen, or leaves it
 *     agent <n>                         opens the nth agent of the agents tab, counting from 0
 *     child                             opens the first agent's thread that waits for the user
 *     parent                            goes back from an agent to the thread that started it
 *     group                             opens or closes the first row of agents started together
 *     dialog                            opens the server's screen on the open thread's dialog
 *     dismiss                           dismisses the dialogs open on the open thread's server's screen
 *     goal clear|confirm                asks to clear the open thread's goal, or puts away one that ended; clears it
 *     click <x> <y>                     clicks the server's screen there, in parts of its width and height
 *     note                              opens or closes the last line of the server's in the transcript
 *     file <path>                       opens a file in the panel
 *     stats <server>                    opens the sheet of what the server with that short name does
 *     update by hand                    fails the first server's update as one that can't install it itself
 *     ask <question>                    asks AI in the command panel
 *     change <path>                     opens what the latest turn changed in a file
 *     code find [text]|next|previous|close   opens the code view's find with the text, or moves through what it found, or closes it
 *     sheet commands|projects|settings|usage|server|thread|new bot|new group|bot|group|routine|close
 *     settings <section>|search <text>|pick <group>|sign-in <number>|close
 *     appearance light|dark|system
 *     usage activity|cost|tokens|limits  picks a tab of the usage sheet: cost and tokens are Spend
 *     answer <allow|refuse>             answers the first approval
 *     answer link both|one_way|refuse   answers the first approval's link card
 *     answer move allow|refuse          answers the first approval's move card
 *     move sheet | move <server>        opens the sheet that moves the open thread, or moves it to the server with that short name
 *     links card|full                   opens Settings > Servers at the links, as a card or over the whole screen
 *     links press <x> <y> [<x> <y>…] [hold]   a finger through points of the canvas, lifted at the end unless held
 *     links direction <a> <b> <way>     links two servers by their short names: a_to_b, both, b_to_a or off
 *     links select <a> <b>              selects the link of two servers, which shows its bar
 *     links tool pointer|cut            picks the canvas's tool
 *     links <command>                   any other command of the canvas without fields: link_all, unlink_all, arrange, fit, undo…
 *     gateway sign-in claude|codex      starts signing an account in on the gateway
 *     gateway code <code>               finishes Claude's sign-in with the code
 *     mcp add [search]|activity|call    has the MCP Gateway page add an MCP server, open its activity or its latest call
 *     mcp unfold|try|rename|key|remove <name>   has it do that to the MCP server with that name
 *     view [composer]                   opens the thread's images, or the composer's, in the viewer
 *     gallery [show|add] <n>            opens the nth of the media tab in the viewer, shows it in the chat or adds it to the message
 *     markup start|tool <tool>|ink <ink>|draw <x y x y…>|note <text>|keep|done|cancel
 *                                       marks up the image the viewer shows; draw goes through shares of it
 *     branches                          opens the branch picker in the thread's settings
 *     top                               scrolls the transcript to its start
 *     focus | blur                      gives the composer the keyboard, or takes it away
 *     keys <text>                       types in the composer where its cursor is, as a keyboard does
 *     skill up|down|pick|dismiss        presses a key of the skills' menu
 *     search [text]                     gives the front field the keyboard, and types in it
 *     access <supervised|…>             sets how much the agent may do without asking
 *     slide <label> <share>             drags the program's slider with that label to a share of its track
 *     press <label>                     presses the program's button, or a transcript row's, with that label
 *     push alert <thread> <kind> [sealed]   handles an alert pushed through Firebase, as PushService does
 *     push work <sealed>…               handles what the agents do, pushed in sealed parts
 */
object DemoDriver {
    private val main = Handler(Looper.getMainLooper())
    private val reader = Executors.newSingleThreadScheduledExecutor()
    private var done = 0

    fun startIfRequested(store: AppStore, environment: Map<String, String>) {
        environment["MOTILE_DEMO_SIGN_IN"]?.let { signIn(it, store) }
        val script = environment["MOTILE_DEMO_SCRIPT"] ?: return
        DemoHooks.programFrames = mutableMapOf()
        DemoHooks.rowButtons = mutableMapOf()
        reader.scheduleWithFixedDelay({
            val steps = runCatching { File(script).readLines() }.getOrNull()?.filter { it.isNotEmpty() } ?: return@scheduleWithFixedDelay
            if (steps.size <= done) return@scheduleWithFixedDelay
            val fresh = steps.drop(done)
            done = steps.size
            main.post { fresh.forEach { run(it, store) } }
        }, 250, 250, java.util.concurrent.TimeUnit.MILLISECONDS)
    }

    /** Signs in on an auth server with the dev login, once the core has said who it is. */
    private fun signIn(email: String, store: AppStore) {
        if (!store.ready) {
            main.postDelayed({ signIn(email, store) }, 200)
            return
        }
        if (store.account.signedIn) return
        store.devSignIn(email)
    }

    /** Where the latest program of the open thread laid out the node with the label, in the window's pixels. */
    private fun programBounds(store: AppStore, label: String): androidx.compose.ui.geometry.Rect? {
        val row = store.transcript.rows.lastOrNull { it.kind is RowModel.Kind.Ui } ?: return null
        return DemoHooks.programFrames?.get(row.id)?.bounds(label)
    }

    /** Where a transcript row laid out its button with the words, in the window's pixels. */
    private fun rowButtonBounds(words: String): androidx.compose.ui.geometry.Rect? =
        DemoHooks.rowButtons?.get(words)?.takeIf { it.isAttached }?.boundsInWindow()

    /** A finger put down at `from`, moved to `to` in steps, and lifted, as a drag or, in place, a tap. */
    private fun drag(from: Float, to: Float, y: Float) {
        val start = android.os.SystemClock.uptimeMillis()
        val steps = if (from == to) 0 else 10
        fun touch(action: Int, at: Int) {
            val x = from + (to - from) * at / maxOf(steps, 1)
            val event = android.view.MotionEvent.obtain(start, start + at * 16L, action, x, y, 0)
            main.postDelayed({
                DemoHooks.touch?.invoke(event)
                event.recycle()
            }, at * 16L)
        }
        touch(android.view.MotionEvent.ACTION_DOWN, 0)
        for (at in 1..steps) touch(android.view.MotionEvent.ACTION_MOVE, at)
        touch(android.view.MotionEvent.ACTION_UP, steps + 1)
    }

    /** What is done with dictation: see `dictation` above. */
    private fun dictationStep(step: String, store: AppStore) {
        val dictation = store.dictation
        when (step) {
            "press" -> dictation.pressed(ComposerScope.Main)
            "start" -> dictation.target?.let { dictation.choose(it, ComposerScope.Main) }
            "download" -> dictation.download()
            "dismiss" -> dictation.offered = null
            "stop" -> dictation.stop()
            "send" -> dictation.stop(send = true)
            "skip" -> dictation.skipCleanup()
            "cancel" -> dictation.cancel()
            "remove" -> dictation.removeModel()
            "hold" -> dictation.micPressed(ComposerScope.Main)
            "hold send" -> dictation.micMoved(DictationModel.Hold.Send)
            "hold stop" -> dictation.micMoved(DictationModel.Hold.Stop)
            "hold cancel" -> dictation.micMoved(DictationModel.Hold.Cancel)
            "release" -> dictation.micReleased()
            "server" -> store.servers.firstOrNull()?.let { dictation.setTarget(VoiceTarget.Server(it.id)) }
            "device" -> dictation.setTarget(VoiceTarget.Device)
        }
    }

    /** What is done in the side chat the panel shows: `type <text>`, `send`, `add` to the thread's
     *  next message, `cite <words>` of its last reply that says them, `reply` to its last reply,
     *  `follow reply` or `follow quote` as in the thread, or `open <title>` of one of the thread's side chats. */
    private fun sideChatStep(step: String, store: AppStore) {
        val verb = step.substringBefore(' ')
        val rest = step.substringAfter(' ', "")
        if (verb == "open") {
            val thread = store.selectedThread ?: return
            val sideChat = store.sideChatsOf(thread.id).firstOrNull { it.title.contains(rest, ignoreCase = true) } ?: return
            return store.openSideChat(sideChat.id)
        }
        val id = store.sideChats.transcript.threadID ?: return
        val scope = ComposerScope.SideChat(id)
        when (verb) {
            "type" -> store.setDraft(rest, scope)
            "send" -> store.send(scope)
            "cite" -> store.quote(rest, proseRow(rest, store.sideChats.transcript)?.id ?: return, scope)
            "reply" -> store.reply(lastTurnEnd(store.sideChats.transcript)?.id ?: return, scope)
            "follow" -> store.openQuote(lastQuote(store.sideChats.transcript, reply = rest == "reply") ?: return)
            "add" -> {
                val parent = store.anyThread(id)?.parentID ?: return
                store.sideChats.addToChat(id, parent) {
                    store.rightPanel.isOpen = false
                    store.focusComposer()
                }
            }
        }
    }

    /** The last reply that says the words. */
    private fun proseRow(words: String, transcript: TranscriptModel): RowModel? = transcript.rows.lastOrNull { row ->
        (row.kind as? RowModel.Kind.Prose)?.content?.source?.text?.contains(words, ignoreCase = true) == true
    }

    private fun lastTurnEnd(transcript: TranscriptModel): RowModel? = transcript.rows.lastOrNull { it.kind is RowModel.Kind.TurnEnd }

    /** The last quote's chip a message of the user's shows, or the last answer's. */
    private fun lastQuote(transcript: TranscriptModel, reply: Boolean): ChipQuote? = transcript.rows.asReversed().firstNotNullOfOrNull { row ->
        (row.kind as? RowModel.Kind.User)?.text?.skills?.firstNotNullOfOrNull { span -> span.quote?.takeIf { it.reply == reply } }
    }

    /** What is done on the links canvas: see `links` above. */
    private fun linksStep(step: String, store: AppStore) {
        val words = step.split(' ').filter { it.isNotEmpty() }
        fun key(name: String?) = store.servers.firstOrNull { it.shortName == name }?.id
        if (words.firstOrNull() == "card" || words.firstOrNull() == "full") {
            store.openSettings(SettingsSection.Servers, "links")
            main.postDelayed({ DemoHooks.links?.fullScreen = words.first() == "full" }, 500)
            return
        }
        val canvas = DemoHooks.links ?: return
        when (words.firstOrNull()) {
            "press" -> {
                val hold = words.last() == "hold"
                val points = words.drop(1).filter { it != "hold" }.mapNotNull { it.toFloatOrNull() }.chunked(2).filter { it.size == 2 }
                points.forEachIndexed { index, (x, y) ->
                    main.postDelayed({
                        val time = LinksCanvas.now()
                        canvas.pointer(if (index == 0) "down" else "move", x, y, touch = true, time = time)
                        if (index == points.lastIndex && !hold) canvas.pointer("up", x, y, touch = true, time = time)
                    }, index * 60L)
                }
            }
            "direction" -> {
                val (a, b) = key(words.getOrNull(1)) to key(words.getOrNull(2))
                canvas.command(LinksFrame.setDirection(a ?: return, b ?: return, words.getOrNull(3) ?: return))
            }
            "select" -> canvas.command(json("name" to "select_link", "a" to (key(words.getOrNull(1)) ?: return), "b" to (key(words.getOrNull(2)) ?: return)))
            "tool" -> canvas.command(json("name" to "tool", "tool" to (words.getOrNull(1) ?: return)))
            null -> return
            else -> canvas.command(json("name" to words.first()))
        }
    }

    private fun run(step: String, store: AppStore) {
        val verb = step.substringBefore(' ')
        val rest = step.substringAfter(' ', "")
        when (verb) {
            "sidebar" -> LocalDrawerHolder.drawer?.isOpen = rest == "open"
            "thread" -> {
                val thread = (store.threads.values + store.startedThreads.values).firstOrNull { it.title.contains(rest, ignoreCase = true) } ?: return
                store.select(Selection.Thread(thread.id))
            }
            "bot" -> {
                val bot = store.bots.values.firstOrNull { it.name.contains(rest, ignoreCase = true) } ?: return
                store.select(Selection.Thread(bot.chatID))
            }
            "groupchat" -> {
                val group = store.groups.values.firstOrNull { it.title.contains(rest, ignoreCase = true) } ?: return
                store.select(Selection.Thread(group.chatID))
            }
            "page" -> {
                if (rest == "close") {
                    store.closeExpandedPage()
                    return store.closePage()
                }
                store.openPage(rest, store.selectedBot ?: return)
            }
            "makebot" -> store.createBot(NewBot(name = rest, serverID = store.botServers.firstOrNull()?.id))
            "makegroup" -> {
                val serverID = store.groupServers.firstOrNull()?.id ?: return
                store.newGroup = NewGroup(serverID, members = store.groupableBots(serverID).take(3).map { it.id })
                store.createGroup()
            }
            "model" -> {
                // Opens a model's sheet, as its chip in a message does: "model claude opus".
                val words = rest.split(" ", limit = 2)
                val agent = Agent.entries.firstOrNull { it.raw == words.first() }
                val server = store.servers.firstOrNull()
                store.mentionedModel = if (words.size == 2 && agent != null && server != null) {
                    MentionedModel(ModelMention(agent, words[1], "@${words[1]}"), server.id)
                } else null
            }
            "details" -> {
                store.chipBotID = null
                store.detailsGroupID = null
                store.detailsThreadID = null
                store.bots.values.firstOrNull { it.name == rest }?.let { store.chipBotID = it.id; return }
                store.groups.values.firstOrNull { it.title == rest }?.let { store.detailsGroupID = it.id; return }
                store.detailsThreadID = store.allThreads.firstOrNull { it.title == rest }?.id
            }
            "member" -> store.chipBotID = store.bots.values.firstOrNull { it.name.contains(rest, ignoreCase = true) }?.id
            "new" -> store.startNewThread(store.composerProject ?: store.projects.firstOrNull())
            "continue" -> store.continueOnAnotherServer()
            "type" -> store.draft = rest
            "attach" -> store.attach(rest.split(' ').map { File(it) })
            "send" -> store.send()
            "stop" -> store.stop()
            "dictation" -> dictationStep(rest, store)
            "agent" -> {
                val agent = rest.toIntOrNull()?.let { store.agents.getOrNull(it) } ?: return
                val thread = agent.threadID
                if (thread != null) store.openStartedThread(thread) else store.rightPanel.showAgent(agent.id)
            }
            "side" -> sideChatStep(rest, store)
            "child" -> {
                val waiting = store.selectedThread?.children?.waiting?.firstOrNull() ?: return
                store.openStartedThread(waiting.threadID)
            }
            "parent" -> {
                if (store.shownAgent != null) return store.rightPanel.showAgents()
                val parent = store.parentThread ?: return
                store.openStartedThread(parent.id)
            }
            "group" -> {
                val threadID = store.transcript.threadID ?: return
                val row = store.transcript.rows.firstOrNull { it.kind is RowModel.Kind.Agents } ?: return
                store.core.send("toggle_row", mapOf("thread_id" to threadID, "row_id" to row.id))
            }
            "quote" -> store.quote(rest, proseRow(rest, store.transcript)?.id ?: return)
            "reply" -> store.reply(lastTurnEnd(store.transcript)?.id ?: return)
            // From the last reply, or from the first one that says the words.
            "fork" -> {
                if (rest.isEmpty()) return store.selectedThread?.takeIf { it.canFork }?.let { store.forks.fork(it) } ?: Unit
                val rows = store.transcript.rows
                val said = rows.indexOfFirst { (it.kind as? RowModel.Kind.Prose)?.content?.source?.text?.contains(rest, ignoreCase = true) == true }
                val end = rows.drop(said.coerceAtLeast(0)).firstOrNull { it.kind is RowModel.Kind.TurnEnd } ?: return
                store.forks.fork(store.selectedThread ?: return, end.itemID)
            }
            "merge" -> store.selectedThread?.let { store.forks.mergeBack(it) }
            // "follow reply" opens the last answer's chip, "follow quote" the last quote's.
            "follow" -> store.openQuote(lastQuote(store.transcript, reply = rest == "reply") ?: return)
            "panel" -> when (rest) {
                "diff" -> store.rightPanel.showDiff()
                "files" -> store.rightPanel.open(PanelTab.Files)
                "agents" -> store.rightPanel.open(PanelTab.Agents)
                "media" -> store.rightPanel.open(PanelTab.Media)
                "highlights" -> store.rightPanel.open(PanelTab.Highlights)
                "screen" -> store.rightPanel.open(PanelTab.Screen)
                "routines" -> store.rightPanel.open(PanelTab.Routines)
                "pages" -> store.rightPanel.open(PanelTab.Pages)
                "memory" -> store.rightPanel.open(PanelTab.Memory)
                "members" -> store.rightPanel.open(PanelTab.Members)
                "full screen" -> store.screen.fullScreen = store.panelTarget?.screenID
                "exit full screen" -> store.screen.fullScreen = null
                "pull request" -> store.rightPanel.open(PanelTab.PullRequest)
                "pull requests" -> store.rightPanel.open(PanelTab.PullRequests)
                "linear" -> store.rightPanel.open(PanelTab.Linear)
                "ricrac" -> store.rightPanel.open(PanelTab.Ricrac)
                "side chat" -> store.sideChats.start()
                "max" -> store.rightPanel.toggleMaximized()
                "open" -> store.rightPanel.isOpen = true
                "back" -> store.rightPanel.showFiles()
                "tap files" -> store.rightPanel.activate(PanelTab.Files)
                "tap memory" -> store.rightPanel.activate(PanelTab.Memory)
                else -> store.rightPanel.isOpen = false
            }
            "dialog" -> {
                val thread = store.selectedThread ?: return
                val dialog = thread.dialogs.firstOrNull() ?: return
                store.openScreen(dialog, thread)
            }
            "dismiss" -> store.selectedThread?.let(store::dismissDialogs)
            "goal" -> {
                val thread = store.selectedThread ?: return
                if (rest != "confirm") return store.clearGoal(thread)
                store.clearingGoal = null
                store.clearGoalNow(thread.id)
            }
            "click" -> {
                // A click on the screen at parts of its width and height: "click 0.6 0.56".
                val place = rest.split(" ").mapNotNull { it.toDoubleOrNull() }
                val screenID = store.panelTarget?.screenID ?: return
                if (place.size != 2) return
                for (buttons in listOf(1, 0)) {
                    store.screen.input(screenID, mapOf("type" to "pointer", "x" to place[0], "y" to place[1], "buttons" to buttons))
                }
            }
            // Opens one of the bot's routines to change it: "edit Look for new invoices".
            "edit" -> {
                val bot = store.selectedBot ?: return
                store.openRoutineForm(bot, bot.routines.firstOrNull { it.name == rest } ?: return)
            }
            // Runs one of the bot's routines now, as its Run Now does: "run Watch the deploy log".
            "run" -> {
                val bot = store.selectedBot ?: return
                store.runRoutine(bot.routines.firstOrNull { it.name == rest } ?: return, bot)
            }
            "note" -> {
                val threadID = store.transcript.threadID ?: return
                val row = store.transcript.rows.lastOrNull { it.kind is RowModel.Kind.ServerNote } ?: return
                store.core.send("toggle_row", mapOf("thread_id" to threadID, "row_id" to row.id))
            }
            "file" -> store.rightPanel.open(PanelTab.File(rest))
            "folder" -> store.rightPanel.content.toggleFolder(rest)
            "chip" -> store.rightPanel.openFile(rest, null, null)
            "stats" -> store.statsServerID = store.servers.firstOrNull { it.shortName == rest }?.id
            "update" -> {
                if (rest != "by hand") return
                val server = store.servers.firstOrNull() ?: return
                val install = InstallCommand("curl -fsSL https://motile.app/i | sh", listOf(0, 4, 5, 5, 5, 4, 11, 20, 3, 32, 1, 2, 34, 2, 5))
                store.updateFailed(server.id, CoreError("${server.shortName} can't install updates by itself. Run this on its machine, as the user the server runs as. From then on it updates itself.", install = install))
            }
            "issue" -> {
                // "issue motile issue-1 ENG-1": the workspace, the issue's id and its identifier.
                val named = rest.split(' ')
                if (named.size != 3) return
                store.rightPanel.open(PanelTab.LinearIssue(named[0], named[1], named[2]))
            }
            "ricrac-issue" -> {
                val named = rest.split(' ')
                if (named.size != 3) return
                store.rightPanel.open(PanelTab.RicracIssue(named[0], named[1], named[2]))
            }
            "code" -> {
                val find = DemoHooks.codeFind ?: return
                when (rest.substringBefore(' ')) {
                    "find" -> {
                        find.open()
                        rest.substringAfter(' ', "").takeIf { it.isNotEmpty() }?.let { find.query = it }
                    }
                    "next" -> find.step(back = false)
                    "previous" -> find.step(back = true)
                    "close" -> find.close()
                }
            }
            "change" -> {
                val turn = store.rightPanel.turns.lastOrNull() ?: return
                store.rightPanel.showChange(turn.id, rest)
            }
            "ask" -> store.openPanel(PanelPage.Ask(rest))
            "sheet" -> when (rest) {
                "commands" -> store.openPanel(PanelPage.Commands)
                "projects" -> store.openPanel(PanelPage.Projects)
                "threads" -> store.openPanel(PanelPage.Threads)
                "files" -> store.openPanel(PanelPage.Files)
                "contents" -> store.openPanel(PanelPage.Contents)
                "appearance" -> store.openPanel(PanelPage.Appearance)
                "add" -> store.addProject()
                "settings" -> store.openSettings()
                "usage" -> store.openUsage()
                "server" -> store.showsAddServer = true
                "icon" -> {
                    val project = store.projects.firstOrNull { !it.noProject } ?: return
                    store.openPanel(PanelPage.Icon(project.id))
                }
                "thread" -> store.openThreadSettings()
                "snooze" -> store.selectedThread?.let { store.openPanel(PanelPage.Snooze(CustomSnooze(listOf(it.id), fromSidebar = false))) }
                "new bot" -> store.openNewBot()
                "new group" -> store.openNewGroup()
                "bot" -> store.selectedBot?.let { store.openBotSettings(it) }
                // As Bot Settings' Delete Bot does: it asks for the words.
                "delete bot" -> store.deletingBot = store.selectedBot
                "group" -> store.selectedGroup?.let { store.openGroupSettings(it) }
                "routine" -> store.selectedBot?.let { store.openRoutineForm(it) }
                "commit" -> {
                    val project = store.gitProject ?: return
                    val item = project.gitControl?.menu?.firstOrNull { it.action == "commit" } ?: return
                    store.chooseGit(item, project)
                }
                else -> {
                    store.closePanel()
                    store.closeSettings()
                    store.showsUsage = false
                    store.showsAddServer = false
                    store.showsThreadSettings = false
                    store.committingProject = null
                    store.statsServerID = null
                    store.chipServerGroup = null
                    store.chipBotID = null
                    store.detailsThreadID = null
                    store.detailsGroupID = null
                    store.newBot = null
                    store.editingBotID = null
                    store.closeRoutineForm()
                    store.newGroup = null
                    store.editingGroupID = null
                    store.mentionedModel = null
                }
            }
            "settings" -> {
                val action = rest.substringBefore(' ')
                val text = rest.substringAfter(' ', "")
                when (action) {
                    "close" -> store.closeSettings()
                    "search" -> store.settingsQuery = text
                    "pick" -> {
                        val entry = SettingsEntry.all.firstOrNull { it.id == text } ?: return
                        store.openFoundSetting(entry)
                    }
                    "sign-in" -> store.open(store.signIns.getOrNull((text.toIntOrNull() ?: return) - 1) ?: return)
                    else -> store.openSettings(SettingsSection.entries.firstOrNull { it.raw == action } ?: return)
                }
            }
            "usage" -> UsageModel.Measure.entries.firstOrNull { it.raw == rest }?.let { store.usage.showSpend(it) }
                ?: run { store.usage.tab = UsageModel.Tab.entries.firstOrNull { it.raw == rest } ?: return }
            "appearance" -> Appearance.choose(Appearance.of(rest))
            "answer" -> {
                val approval = store.activity.approvals.firstOrNull() ?: return
                val words = rest.split(' ')
                when (words.first()) {
                    "link" -> store.answerLink(approval, words.getOrNull(1)?.takeIf { it != "refuse" })
                    "move" -> store.answerMove(approval, allow = words.getOrNull(1) == "allow")
                    else -> store.answer(approval, allow = rest == "allow")
                }
            }
            "move" -> {
                val thread = store.selectedThread ?: return
                if (rest == "sheet") {
                    store.chooseMove(thread)
                    return
                }
                val server = store.servers.firstOrNull { it.shortName == rest } ?: return
                store.moveThread(thread, server.id) { error -> error?.let(store::alert) }
            }
            "links" -> linksStep(rest, store)
            "done" -> store.toggleArchived()
            "swipe" -> store.swipeStep = store.allThreads.firstOrNull { it.title == rest }?.id
            "expand" -> store.expandStep = rest
            "collapse" -> store.expandStep = "-$rest"
            "mcp" -> store.mcpStep = rest
            "gateway" -> {
                val argument = rest.substringAfter(' ', "")
                when (rest.substringBefore(' ')) {
                    "sign-in" -> store.gateway.signIn(Agent.of(argument) ?: Agent.Claude)
                    "sign-in-again" -> store.gateway.view.accounts.firstOrNull()?.let { store.gateway.signIn(it.agent, it.id) }
                    "code" -> store.gateway.finishSignIn(argument)
                }
            }
            "tmpaccount" -> {
                val server = store.servers.firstOrNull() ?: return
                val account = AgentAccount.new(Agent.Claude).copy(name = rest, folder = "/tmp/claude-${rest.lowercase()}-9de1015d")
                store.saveAgentAccount(account, server) {}
            }
            "tmpeffort" -> store.setEffort(if (rest == "default") "" else rest)
            "tmpwork" -> {
                val choice = store.composerChoices(ComposerScope.Main).firstOrNull { it.account.name == "Work" } ?: return
                val model = choice.models.firstOrNull { it.id == store.composerModel?.id } ?: choice.models.firstOrNull() ?: return
                store.setModel(model, choice.account)
            }
            "top" -> DemoHooks.scrollTranscriptToTop?.invoke()
            "focus" -> DemoHooks.focusComposer?.invoke()
            "search" -> DemoHooks.search?.invoke(rest)
            "keys" -> {
                DemoHooks.focusComposer?.invoke()
                DemoHooks.typeInComposer?.invoke(rest)
            }
            "skill" -> {
                val keys = mapOf("up" to SkillMenuKey.Up, "down" to SkillMenuKey.Down, "pick" to SkillMenuKey.Pick, "dismiss" to SkillMenuKey.Dismiss)
                keys[rest]?.let { store.skillKey(it) }
            }
            "blur" -> Platform.endEditing()
            "switch" -> for (choice in store.composerChoices(ComposerScope.Main)) {
                val model = choice.models.firstOrNull { it.id == rest } ?: continue
                store.setModel(model, choice.account)
                break
            }
            "unqueue" -> store.activity.queued.lastOrNull()?.let { store.takeBack(it.id) }
            "access" -> store.setAccess(Access.of(rest) ?: Access.Full)
            "view" -> {
                val shown = if (rest == "composer") store.attachments.mapNotNull { it.viewed } else store.transcript.rows.mapNotNull { it.mediaShown }
                store.view(shown, 0)
            }
            "gallery" -> {
                val threadID = store.transcript.threadID ?: return
                val media = store.threadMedia[threadID] ?: return
                val shown = media.items.asReversed().getOrNull(rest.substringAfterLast(' ').toIntOrNull() ?: return) ?: return
                when (rest.substringBefore(' ')) {
                    "show" -> store.showInChat(shown.viewed)
                    "add" -> store.addToMessage(shown.media, shown.name)
                    else -> store.viewThreadMedia(threadID, shown.id)
                }
            }
            "highlights" -> {
                // "highlights show 0", "highlights reply 0", "highlights remove 0", by their order in the Highlights tab.
                val threadID = store.transcript.threadID ?: return
                val highlight = store.threadHighlights[threadID]?.highlights?.getOrNull(rest.substringAfterLast(' ').toIntOrNull() ?: return) ?: return
                when (rest.substringBefore(' ')) {
                    "show" -> store.showInChat(highlight, threadID)
                    "reply" -> store.reply(highlight, threadID)
                    "remove" -> store.remove(highlight, threadID)
                }
            }
            "highlight" -> {
                // "highlight the deploy is out" highlights the words in the last reply that has them.
                val row = store.transcript.rows.lastOrNull { (it.kind as? RowModel.Kind.Prose)?.content?.source?.text?.contains(rest) == true } ?: return
                store.highlight(rest, 0, row.id)
            }
            "markup" -> DemoHooks.markup?.invoke(rest)
            "branches" -> {
                val project = store.composerProject ?: return
                store.openThreadSettings()
                store.showBranches(project)
            }
            "slide" -> {
                val share = rest.substringAfterLast(' ').toFloatOrNull() ?: return
                val track = programBounds(store, rest.substringBeforeLast(' ')) ?: return
                val y = track.bottom - 8 * android.content.res.Resources.getSystem().displayMetrics.density
                drag(track.left + track.width / 2, track.left + track.width * share, y)
            }
            "press" -> {
                val button = programBounds(store, rest) ?: rowButtonBounds(rest) ?: return
                drag(button.center.x, button.center.x, button.center.y)
            }
            "push" -> {
                val words = rest.split(' ')
                val data = when (words.first()) {
                    "alert" -> mapOf("motile" to "alert", "thread" to words.getOrElse(1) { "" }, "kind" to words.getOrElse(2) { "" }, "sealed" to words.getOrElse(3) { "" })
                    "work" -> mapOf("motile" to "work", "parts" to jsonOf(words.drop(1)).toString())
                    else -> return
                }
                Pushes.later { Pushes.received(Platform.context, data) }
            }
            "steers" -> store.changeSteers(rest == "on")
            "drop" -> store.dropTargeted = rest == "on"
        }
    }
}
