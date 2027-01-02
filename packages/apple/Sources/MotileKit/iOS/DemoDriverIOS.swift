#if os(iOS)
import SwiftUI
import UIKit
import UserNotifications

/// Drives the client without a finger, for looking at it in the simulator: `MOTILE_DEMO_SCRIPT` names
/// a file of steps, one a line, that is read again whenever it changes.
///
///     sidebar open | sidebar close      shows or hides the sidebar
///     thread <title>                    opens the thread with that title
///     rename <title>                    renames the open thread
///     new                               starts a new thread
///     continue                          goes on from the open thread of an unlinked server
///     type <text>                       writes in the composer
///     send                              sends what is written
///     switch <model id>                 picks the model for the next message
///     unqueue                           takes the last queued message back into the composer
///     quote <words>                     quotes the words of the last reply that has them
///     reply                             answers the last turn's reply
///     follow quote|reply                taps the last message's chip of a quote or an answer
///     dictation press|start|download|dismiss|stop|send|cancel|remove  presses the microphone, or what dictation offers
///     dictation hold|hold send|hold stop|hold cancel|release  holds the microphone down, moves the finger, lets go
///     dictation server|device           sends what is dictated to the first server, or this device
///     highlight <words>                 highlights the words in the last reply that has them
///     highlights show|reply|remove <n>  does that with the nth highlight of the Highlights tab, counting from 0
///     panel diff|files|agents|highlights|screen|terminal|close  opens a tab of the panel, or closes the panel
///     panel pip                         shows the server's screen in picture in picture
///     panel full screen|exit full screen  shows the server's screen over the whole screen, or leaves it
///     agent <n>                         opens the nth agent of the agents tab, counting from 0
///     child                             opens the first agent's thread that waits for the user
///     parent                            goes back from an agent to the thread that started it
///     group                             opens or closes the first row of agents started together
///     groupchat <title>                 opens the group chat whose title has it
///     dialog                            opens the server's screen on the open thread's dialog
///     dismiss                           dismisses the dialogs open on the open thread's server's screen
///     goal clear|confirm                asks to clear the open thread's goal, or puts away one that ended; clears it
///     click <x> <y>                     clicks the server's screen there, in parts of its width and height
///     note                              opens or closes the last line of the server's in the transcript
///     file <path>                       opens a file in the panel
///     ask <question>                    asks AI in the command panel
///     chip <label>                      taps the file, model or server chip that says it
///     shell <command>|keyboard          runs a command in the terminal shown, or gives it the keyboard
///     change <path>                     opens what the latest turn changed in a file
///     code find [text]|next|previous|close  opens the code view's find with the text, or moves through what it found, or closes it
///     sheet commands|projects|threads|files|contents|appearance|settings|usage|server|thread|update|close
///     relay <url>|off                   sets the account's relay, or goes back to Motile's
///     settings <section>|search <text>|pick <group>|sign-in <number>|close
///     appearance light|dark|system
///     rotate left|right|portrait        turns the phone to the left, its island then on the left, or the right
///     usage activity|cost|tokens|limits  picks a tab of the usage sheet: cost and tokens are Spend
///     answer <allow|refuse>             answers the first approval
///     answer move <allow|refuse>        answers the first approval's move card
///     gateway sign-in claude|codex        starts signing an account in on the gateway
///     gateway code <code>                 finishes Claude's sign-in with the code
///     view [n]|close                    opens the thread's images in the viewer, at the nth, or closes it
///     zoom <times>                      zooms the viewer's picture to that many times its fitted size
///     pan top|bottom|left|right         drags the viewer's zoomed picture as far as it goes that way
///     branches                          opens the branch picker in the thread's settings
///     top                               scrolls the transcript to its start
///     scroll <points> [seconds]         scrolls the transcript by that much, gliding over the seconds given
///     focus | blur                      gives the composer the keyboard, or takes it away
///     keys <text>                       types in the composer where its cursor is, as a keyboard does
///     skill up|down|pick|dismiss        presses a key of the skills' menu
///     search [text]                     gives the front field the keyboard, and types in it
///     access <supervised|…>             sets how much the agent may do without asking
///     slide <label> <share>             drags the program's slider with that label to a share of its track
///     press <label>                     presses the program's button, or a transcript row's, with that label
///     page close                        puts a program's page open over the screen back in its row
///     notifications quiet               lets Motile notify quietly, without the system's prompt
///     links open|full|close             shows Settings > Servers' links, over the whole screen, or closes them
///     links <step>                      a step of `LinksDemo` on the canvas shown
///     move [server]                     opens the sheet that moves the open thread, on that server
enum DemoDriver {
    private static var watcher: Timer?

    /// Scrolls `scroll` by `by`, eased in and out over `seconds`, as a finger would, or at once.
    private static func glide(_ scroll: UIScrollView, by: Double, seconds: Double) {
        let most = max(0, scroll.contentSize.height - scroll.bounds.height)
        let start = scroll.contentOffset.y
        let move = { (share: Double) in scroll.setContentOffset(CGPoint(x: 0, y: min(most, max(0, start + by * share))), animated: false) }
        guard seconds > 0 else { return move(1) }
        let began = CACurrentMediaTime()
        Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { timer in
            let t = min(1, (CACurrentMediaTime() - began) / seconds)
            move(t < 0.5 ? 2 * t * t : 1 - pow(2 - 2 * t, 2) / 2)
            if t >= 1 { timer.invalidate() }
        }
    }
    private static var done = 0

    static func startIfRequested(store: AppStore, drawer: Drawer) {
        let environment = ProcessInfo.processInfo.environment
        if let email = environment["MOTILE_DEMO_SIGN_IN"] {
            signIn(email, store: store)
        }
        guard let script = environment["MOTILE_DEMO_SCRIPT"] else { return }
        watcher = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { _ in
            guard let text = try? String(contentsOfFile: script, encoding: .utf8) else { return }
            let steps = text.split(separator: "\n").map(String.init)
            guard steps.count > done else { return }
            for step in steps[done...] { run(step, store: store, drawer: drawer) }
            done = steps.count
        }
    }

    /// Signs in on an auth server with the dev login, once the core has said who it is.
    private static func signIn(_ email: String, store: AppStore) {
        guard store.ready else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { signIn(email, store: store) }
            return
        }
        guard !store.account.signedIn else { return }
        store.devSignIn(email: email)
    }

    /// The views of a kind in the key window.
    private static func views<View: UIView>(_ type: View.Type) -> [View] {
        func find(in view: UIView) -> [View] {
            ((view as? View).map { [$0] } ?? []) + view.subviews.flatMap(find)
        }
        let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        return window.map(find) ?? []
    }

    /// The last reply that says the words.
    private static func proseRow(saying words: String, in transcript: TranscriptModel) -> RowModel? {
        transcript.rows.last { row in
            guard case .prose(let text, _) = row.kind else { return false }
            return text.string.localizedCaseInsensitiveContains(words)
        }
    }

    /// The last quote's chip the rows show, or the last answer's.
    private static func lastQuote(in rows: [RowModel], isReply: Bool) -> QuoteLink? {
        rows.reversed().lazy.compactMap { row -> QuoteLink? in
            let text: NSAttributedString
            switch row.kind {
            case .user(let words, _, _, _, _, _), .prose(let words, _): text = words
            default: return nil
            }
            var found: QuoteLink?
            text.enumerateAttribute(.motileQuoteLink, in: NSRange(location: 0, length: text.length)) { value, _, stop in
                guard let quote = (value as? String).flatMap(QuoteLink.init(written:)), quote.isReply == isReply else { return }
                found = quote
                stop.pointee = true
            }
            return found
        }.first
    }

    /// What is done in the side chat the panel shows: `type <text>`, `send`, `add` to the thread's
    /// next message, `back` to the list, `thread` to open it as a thread, `open <title>` of one
    /// of the thread's side chats, from the list when it shows, `quote <words>` of the thread's
    /// last reply that says them in a new one, `cite <words>` of the side chat's own last reply
    /// that says them, `reply` to its last reply, or `follow reply` or `follow quote` as in the thread.
    private static func sideChatStep(_ step: String, store: AppStore) {
        let parts = step.split(separator: " ", maxSplits: 1).map(String.init)
        let rest = parts.count > 1 ? parts[1] : ""
        if parts.first == "open", let thread = store.selectedThread {
            guard let sideChat = store.sideChats(of: thread.id).first(where: { $0.title.localizedCaseInsensitiveContains(rest) }) else { return }
            guard let draft = store.sideChat, store.anyThread(draft.threadID) == nil else { return store.openSideChat(sideChat.id) }
            return store.switchSideChat(from: draft.threadID, to: sideChat.id)
        }
        if parts.first == "quote" {
            guard let row = proseRow(saying: rest, in: store.transcript) else { return }
            return store.sideChat(quoting: rest, ofRow: row.id)
        }
        guard let sideChat = store.sideChat else { return }
        let rows = sideChat.transcript.rows
        switch parts.first {
        case "cite":
            guard let row = proseRow(saying: rest, in: sideChat.transcript) else { return }
            store.quote(rest, ofRow: row.id, in: .sideChat(sideChat))
        case "reply":
            guard let row = rows.last(where: { if case .turnEnd = $0.kind { true } else { false } }) else { return }
            store.reply(to: row.id, in: .sideChat(sideChat))
        case "follow": lastQuote(in: rows, isReply: rest == "reply").map(store.openQuote)
        case "type": store.setDraft(rest, in: .sideChat(sideChat))
        case "send": store.send(in: .sideChat(sideChat))
        case "add": store.addToChat(sideChat.threadID)
        case "back": store.showSideChats(from: sideChat.threadID)
        case "thread": store.openSideChatAsThread(sideChat.threadID)
        default: break
        }
    }

    private static func run(_ step: String, store: AppStore, drawer: Drawer) {
        let parts = step.split(separator: " ", maxSplits: 1).map(String.init)
        guard let verb = parts.first else { return }
        let rest = parts.count > 1 ? parts[1] : ""
        switch verb {
        case "sidebar": drawer.isOpen = rest == "open"
        case "swipe": store.swipeStep = store.allThreads.first { $0.title == rest }?.id
        case "details":
            (store.chipBotID, store.detailsGroupID, store.detailsThreadID) = (nil, nil, nil)
            if let bot = store.bots.values.first(where: { $0.name == rest }) { return store.chipBotID = bot.id }
            if let group = store.groups.values.first(where: { $0.title == rest }) { return store.detailsGroupID = group.id }
            store.detailsThreadID = store.allThreads.first { $0.title == rest }?.id
        case "model":
            // Opens a model's sheet, as its chip in a message does: "model claude opus".
            let words = rest.split(separator: " ", maxSplits: 1).map(String.init)
            guard words.count == 2, let agent = Agent(rawValue: words[0]), let server = store.servers.first else { return store.mentionedModel = nil }
            store.mentionedModel = MentionedModel(mention: ModelMention(agent: agent, id: words[1], written: "@\(words[1])"), serverID: server.id)
        case "expand", "collapse": UserDefaults.standard.set(verb == "expand", forKey: "sidebar.\(rest == "archived" ? "done" : rest)Expanded")
        case "thread":
            let all = Array(store.threads.values) + Array(store.startedThreads.values)
            guard let thread = all.first(where: { $0.title.localizedCaseInsensitiveContains(rest) }) else { return }
            store.select(.thread(thread.id))
        case "bot":
            guard let bot = store.bots.values.first(where: { $0.name.localizedCaseInsensitiveContains(rest) }) else { return }
            store.select(.thread(bot.chat.id))
        case "groupchat" where rest.hasPrefix("new "):
            // Makes a group chat of the bots named, as New Group Chat does: "groupchat new Ledger, Nap".
            let names = rest.dropFirst(4).split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            let members = names.compactMap { name in store.bots.values.first { $0.name.localizedCaseInsensitiveContains(name) } }
            store.openNewGroup(with: members.first)
            store.newGroup?.members = members.map(\.id)
            store.createGroup()
        case "groupchat" where rest.hasPrefix("open"):
            // Opens New Group Chat with the bots named picked: "groupchat open Ledger, Nap".
            let names = rest.dropFirst(4).split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            let members = names.compactMap { name in store.bots.values.first { $0.name.localizedCaseInsensitiveContains(name) } }
            store.openNewGroup(with: members.first)
            store.newGroup?.members = members.map(\.id)
        case "groupchat" where rest.hasPrefix("name "):
            store.newGroup?.title = String(rest.dropFirst(5))
        case "groupchat" where rest == "create":
            store.createGroup()
        case "groupchat":
            guard let group = store.groups.values.first(where: { $0.title.localizedCaseInsensitiveContains(rest) }) else { return }
            store.select(.thread(group.chatID))
        case "page":
            guard let bot = store.selectedBot else { return }
            rest == "close" ? store.closePage() : store.openPage(rest, of: bot)
        case "rename":
            guard let thread = store.selectedThread else { return }
            store.rename(thread, to: rest)
        case "new":
            // "new", or "new api" for a thread in that project.
            let named = store.projects.first { $0.name == rest && !$0.noProject }
            store.startNewThread(in: named ?? store.composerProject ?? store.projects.first)
        case "continue": store.continueOnAnotherServer()
        case "type": store.draft = rest
        case "attach": store.attach(rest.split(separator: " ").map { URL(filePath: String($0)) })
        case "send": store.send()
        case "stop": store.stop()
        case "dictation":
            switch rest {
            case "press": store.dictation.pressed(in: .main)
            case "start":
                guard let target = store.dictation.target else { return }
                store.dictation.choose(target, startIn: .main)
            case "download": store.dictation.download()
            case "dismiss": store.dictation.offered = nil
            case "stop": store.dictation.stop()
            case "send": store.dictation.stop(send: true)
            case "cancel": store.dictation.cancel()
            case "remove": store.dictation.removeModel()
            case "hold":
                store.dictation.micPressed(in: .main)
                store.dictation.micDrawnHeld()
            case "hold send": store.dictation.micMoved(to: .send)
            case "hold stop": store.dictation.micMoved(to: .stop)
            case "hold cancel": store.dictation.micMoved(to: .cancel)
            case "release": store.dictation.micReleased()
            case "server":
                guard let server = store.servers.first else { return }
                store.setVoiceTarget(.server(server.id))
            case "device": store.setVoiceTarget(.device)
            default: break
            }
        case "agent":
            guard let index = Int(rest), store.agents.indices.contains(index) else { return }
            let agent = store.agents[index]
            if let thread = agent.threadID { store.openStartedThread(thread) } else { store.rightPanel.showAgent(agent.id) }
        case "side":
            sideChatStep(rest, store: store)
        case "child":
            guard let waiting = store.selectedThread?.children?.waiting.first else { return }
            store.openStartedThread(waiting.threadID)
        case "dialog":
            guard let thread = store.selectedThread, let dialog = thread.dialogs.first else { return }
            store.openScreen(on: dialog, of: thread)
        case "dismiss":
            guard let thread = store.selectedThread else { return }
            store.dismissDialogs(of: thread)
        case "goal":
            guard let thread = store.selectedThread else { return }
            guard rest == "confirm" else { return store.clearGoal(of: thread) }
            store.clearingGoal = nil
            store.clearGoalNow(threadID: thread.id)
        case "click":
            // A click on the screen at parts of its width and height: "click 0.6 0.56".
            let place = rest.split(separator: " ").compactMap { Double($0) }
            guard place.count == 2, let screenID = store.panelTarget?.screenID else { return }
            for buttons in [1, 0] {
                store.screen.input(screenID, ["type": "pointer", "x": place[0], "y": place[1], "buttons": buttons])
            }
        case "note":
            guard let threadID = store.transcript.threadID,
                  let row = store.transcript.rows.last(where: { if case .serverNote = $0.kind { true } else { false } })
            else { return }
            store.core.send("toggle_row", ["thread_id": threadID, "row_id": row.id])
        case "toggle":
            // Opens or closes the last routine line or fold: "toggle routine", "toggle fold".
            guard let threadID = store.transcript.threadID,
                  let row = store.transcript.rows.last(where: {
                      switch $0.kind {
                      case .routine: rest == "routine"
                      case .fold: rest == "fold"
                      default: false
                      }
                  })
            else { return }
            store.core.send("toggle_row", ["thread_id": threadID, "row_id": row.id])
        case "edit":
            // Opens one of the bot's routines to change it: "edit Look for new invoices".
            guard let bot = store.selectedBot, let routine = bot.routines.first(where: { $0.name == rest }) else { return }
            store.openRoutineForm(routine, of: bot)
        case "run":
            // Runs one of the bot's routines now, as its Run Now does: "run Watch the deploy log".
            guard let bot = store.selectedBot, let routine = bot.routines.first(where: { $0.name == rest }) else { return }
            store.runRoutine(routine, of: bot)
        case "group":
            guard let threadID = store.transcript.threadID,
                  let row = store.transcript.rows.first(where: { if case .agents = $0.kind { true } else { false } })
            else { return }
            store.core.send("toggle_row", ["thread_id": threadID, "row_id": row.id])
        case "open":
            views(ToolRowView.self).last { $0.words.contains(rest) }?.press()
        case "quote":
            guard let row = proseRow(saying: rest, in: store.transcript) else { return }
            store.quote(rest, ofRow: row.id)
        case "reply":
            guard let row = store.transcript.rows.last(where: { if case .turnEnd = $0.kind { true } else { false } }) else { return }
            store.reply(to: row.id)
        case "fork":
            // From the last reply, or from the first one that says the words.
            guard let thread = store.selectedThread else { return }
            guard !rest.isEmpty else { return store.fork(thread) }
            let rows = store.transcript.rows.drop { row in
                guard case .prose(let text, _) = row.kind else { return true }
                return !text.string.localizedCaseInsensitiveContains(rest)
            }
            guard let end = rows.first(where: { if case .turnEnd = $0.kind { true } else { false } }) else { return }
            store.fork(thread, after: end.itemID)
        case "merge":
            guard let thread = store.selectedThread else { return }
            store.mergeBack(thread)
        case "follow": lastQuote(in: store.transcript.rows, isReply: rest == "reply").map(store.openQuote)
        case "parent":
            if store.shownAgent != nil { return store.rightPanel.showAgents() }
            guard let parent = store.parentThread else { return }
            store.openStartedThread(parent.id)
        case "panel":
            switch rest {
            case "diff": store.rightPanel.showDiff()
            case "files": store.rightPanel.open(.files)
            case "agents": store.rightPanel.open(.agents)
            case "media": store.rightPanel.open(.media)
            case "highlights": store.rightPanel.open(.highlights)
            case "routines": store.rightPanel.open(.routines)
            case "pages": store.rightPanel.open(.pages)
            case "memory": store.rightPanel.open(.memory)
            case "screen": store.rightPanel.open(.screen)
            case "members": store.rightPanel.open(.members)
            case "pip": store.popOutScreen(from: .tab)
            case "full screen": store.screen.fullScreen = store.panelTarget?.screenID
            case "exit full screen": store.screen.fullScreen = nil
            case "pull request": store.rightPanel.open(.pullRequest)
            case "pull requests": store.rightPanel.open(.pullRequests)
            case "actions": store.rightPanel.open(.actions)
            case "linear": store.rightPanel.open(.linear)
            case "ricrac": store.rightPanel.open(.ricrac)
            case "side chat": store.startSideChat()
            case "terminal": store.terminals.open(in: store.rightPanel)
            case "max": store.rightPanel.toggleMaximized()
            case "open": store.rightPanel.isOpen = true
            case "back": store.rightPanel.showFiles()
            case "tap files": store.rightPanel.activate(.files)
            case "tap memory": store.rightPanel.activate(.memory)
            default: store.rightPanel.isOpen = false
            }
        case "file": store.rightPanel.open(.file(rest))
        case "folder": store.rightPanel.toggleFolder(rest)
        case "code":
            guard let find = views(CodeView.self).last?.shownFind else { return }
            let words = rest.split(separator: " ", maxSplits: 1).map(String.init)
            switch words.first {
            case "find":
                find.open()
                if words.count > 1 { find.query = words[1] }
            case "next": find.step(back: false)
            case "previous": find.step(back: true)
            case "close": find.close()
            default: break
            }
        case "chip":
            for view in views(RowTextView.self) {
                let text = view.content
                var tapped: FileLink?
                text.enumerateAttribute(.motileChipLink, in: NSRange(location: 0, length: text.length)) { value, range, stop in
                    guard let url = value as? URL, let file = FileLink(url: url), (text.string as NSString).substring(with: range).contains(rest) else { return }
                    tapped = file
                    stop.pointee = true
                }
                if let tapped { return view.onFileLink?(tapped) ?? () }
                if view.openCard(labelled: rest) { return }
            }
        case "member":
            for view in views(RowTextView.self) where view.openCard(labelled: rest) { return }
        case "shell":
            guard rest != "keyboard" else {
                _ = views(TerminalView.self).first?.becomeFirstResponder()
                return
            }
            guard case .terminal(let id) = store.rightPanel.tabs.active else { return }
            store.terminals.type(id, rest + "\n")
        case "stats": store.statsServerID = store.servers.first { $0.shortName == rest }?.id
        case "server-group":
            // "server-group Minis studio workshop": the group's name, then its servers.
            let words = rest.split(separator: " ").map(String.init)
            guard words.count >= 3 else { return }
            let members = words.dropFirst().compactMap { name in store.servers.first { $0.shortName == name }?.id }
            store.setServerGroups([["id": UUID().uuidString.lowercased(), "name": words[0], "members": members]])
        case "issue":
            // "issue motile issue-1 ENG-1": the workspace, the issue's id and its identifier.
            let named = rest.split(separator: " ").map(String.init)
            guard named.count == 3 else { return }
            store.rightPanel.open(.linearIssue(workspace: named[0], id: named[1], identifier: named[2]))
        case "ricrac-issue":
            let named = rest.split(separator: " ").map(String.init)
            guard named.count == 3 else { return }
            store.rightPanel.open(.ricracIssue(workspace: named[0], id: named[1], identifier: named[2]))
        case "change":
            guard let turn = store.rightPanel.turns.last else { return }
            store.rightPanel.showChange(turn: turn.id, path: rest)
        case "ask": store.openPanel(.ask(rest))
        case "sheet":
            switch rest {
            case "commands": store.openPanel(.commands)
            case "projects": store.openPanel(.projects)
            case "threads": store.openPanel(.threads)
            case "files": store.openPanel(.files)
            case "contents": store.openPanel(.contents)
            case "appearance": store.openPanel(.appearance)
            case "add": store.addProject()
            case "settings": store.openSettings()
            case "usage": store.openUsage()
            case "server": store.showsAddServer = true
            case "icon":
                guard let project = store.projects.first(where: { !$0.noProject }) else { return }
                store.openPanel(.icon(project.id))
            case "thread": store.showsThreadSettings = true
            case "snooze":
                guard let thread = store.selectedThread else { return }
                store.openPanel(.snooze(CustomSnooze(threadIDs: [thread.id], fromSidebar: false)))
            case "new bot": store.openNewBot()
            case "new group": store.openNewGroup()
            case "group":
                guard let group = store.selectedGroup else { return }
                store.openGroupSettings(group)
            case "bot":
                guard let bot = store.selectedBot else { return }
                store.openBotSettings(bot)
            case "routine":
                guard let bot = store.selectedBot else { return }
                store.openRoutineForm(of: bot)
            case "delete bot":
                // As Bot Settings' Delete Bot does: it closes the settings and asks.
                store.editingBotID = nil
                store.deletingBot = store.selectedBot
            case "update":
                guard let server = store.servers.first else { return }
                store.updateFailed(server, .demoUpdateByHand(server))
            case "commit":
                guard let project = store.gitProject, let item = project.gitControl?.menu.first(where: { $0.action == "commit" }) else { return }
                store.chooseGit(item, in: project)
            default:
                store.closePanel()
                store.closeSettings()
                store.showsUsage = false
                store.showsAddServer = false
                store.showsThreadSettings = false
                store.chipBotID = nil
                store.detailsThreadID = nil
                store.detailsGroupID = nil
                store.committingProject = nil
                store.newBot = nil
                store.editingBotID = nil
                store.closeRoutineForm()
                store.newGroup = nil
                store.editingGroupID = nil
            }
        case "links":
            switch rest {
            case "open": store.openSettings(.servers, target: "links")
            case "full": store.linksFullScreen = true
            case "close": store.linksFullScreen = false
            default: MainActor.assumeIsolated { LinksDemo.run(rest, store: store) }
            }
        case "move":
            guard let thread = store.selectedThread else { return }
            store.chooseMove(thread, to: store.linkableServers.first { $0.shortName == rest }?.id)
        case "settings":
            let words = rest.split(separator: " ", maxSplits: 1).map(String.init)
            let (verb, text) = (words.first ?? "", words.count > 1 ? words[1] : "")
            switch verb {
            case "close": store.closeSettings()
            case "search": store.settingsQuery = text
            case "pick":
                guard let entry = SettingsEntry.all.first(where: { $0.id == text }) else { return }
                store.openSettingsFound(entry)
            case "sign-in":
                guard let number = Int(text), store.signIns.indices.contains(number - 1) else { return }
                store.open(store.signIns[number - 1])
            default:
                guard let section = SettingsSection(rawValue: verb) else { return }
                store.openSettings(section)
            }
        case "usage":
            if let measure = UsageModel.Measure(rawValue: rest) {
                store.usage.showSpend(measure)
            } else if let tab = UsageModel.Tab(rawValue: rest) {
                store.usage.tab = tab
            }
        case "relay":
            if rest == "off" { store.useIrohRelays() } else { store.setRelay(rest) { _ in } }
        case "shortcut": _ = store.perform(rest)
        case "toast": store.showNotice(rest)
        case "appearance":
            UserDefaults.standard.set(rest, forKey: "appearance")
            (Appearance(rawValue: rest) ?? .system).apply()
        case "rotate":
            let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
            let orientations: UIInterfaceOrientationMask = rest == "portrait" ? .portrait : rest == "right" ? .landscapeLeft : .landscapeRight
            scene?.requestGeometryUpdate(.iOS(interfaceOrientations: orientations))
        case "answer":
            guard let approval = store.activity.approvals.first else { return }
            if rest.hasPrefix("move ") { return store.answerMove(approval, allow: rest == "move allow") }
            store.answer(approval, allow: rest == "allow")
        case "pick":
            guard let asking = store.asking, let option = store.question(asking).options.first(where: { $0.label == rest }) else { return }
            store.choose(option, in: asking)
        case "question":
            guard let asking = store.asking else { return }
            if rest == "back" { store.goBack(asking) } else { store.goOn(asking) }
        case "done": store.toggleArchived()
        case "mcp": store.mcpStep = rest
        case "markup": store.markupStep = rest
        case "gateway":
            let words = rest.split(separator: " ", maxSplits: 1).map(String.init)
            switch words.first {
            case "sign-in": store.startGatewaySignIn(Agent(rawValue: words.count > 1 ? words[1] : "") ?? .claude)
            case "sign-in-again":
                guard let account = store.gateway.accounts.first else { break }
                store.startGatewaySignIn(account.agent, again: account.id)
            case "code": store.finishGatewaySignIn(code: words.count > 1 ? words[1] : "")
            default: break
            }
        case "tmpaccount":
            guard let server = store.servers.first else { return }
            var account = AgentAccount(agent: .claude)
            account.name = rest
            account.folder = "/tmp/claude-\(rest.lowercased())-9de1015d"
            store.saveAgentAccount(account, on: server) { _ in }
        case "tmpreasoning": UserDefaults.standard.set(rest == "on", forKey: "tmpReasoning")
        case "tmpeffort": store.setEffort(rest == "default" ? "" : rest)
        case "tmpwork":
            guard let choice = store.composerChoices(.main).first(where: { $0.account.name == "Work" }), let model = choice.models.first(where: { $0.id == store.composerModel?.id }) ?? choice.models.first else { return }
            store.setModel(model, account: choice.account)
        case "drop": store.dropTargeted = rest == "on"
        case "top":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            (UIView.first(TranscriptScroller.self, in: window)?.subviews.first as? UIScrollView)?.setContentOffset(.zero, animated: false)
        case "flash":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            let scroll = UIView.first(TranscriptScroller.self, in: window)?.subviews.first as? UIScrollView
            if rest == "end", let scroll { scroll.setContentOffset(CGPoint(x: 0, y: scroll.contentSize.height - scroll.bounds.height), animated: false) }
            scroll?.flashScrollIndicators()
            print("FLASH", scroll?.verticalScrollIndicatorInsets as Any, scroll?.safeAreaInsets as Any, scroll?.automaticallyAdjustsScrollIndicatorInsets as Any)
        case "focus":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            UIView.first(ComposerUITextView.self, in: window)?.becomeFirstResponder()
        case "search":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            var top = window?.rootViewController
            while let presented = top?.presentedViewController { top = presented }
            let field = UIView.all(UITextField.self, in: top?.view ?? window).first { field in
                guard let window, field.window == window else { return false }
                let center = field.convert(CGPoint(x: field.bounds.midX, y: field.bounds.midY), to: window)
                return window.hitTest(center, with: nil)?.isDescendant(of: field.superview ?? field) == true
            }
            field?.becomeFirstResponder()
            if !rest.isEmpty { field?.insertText(rest) }
        case "keys":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            let composer = UIView.first(ComposerUITextView.self, in: window)
            composer?.becomeFirstResponder()
            composer?.insertText(rest)
        case "skill":
            let keys: [String: SkillMenuKey] = ["up": .up, "down": .down, "pick": .pick(), "dismiss": .dismiss]
            if let key = keys[rest] { store.skillTyping(.main).key(key) }
        case "blur": Platform.endEditing()
        case "switch":
            let choices = store.composerChoices(.main).flatMap { choice in choice.models.map { (choice.account, $0) } }
            guard let (account, model) = choices.first(where: { $0.1.id == rest }) else { return }
            store.setModel(model, account: account)
        case "unqueue": store.activity.queued.last.map { store.takeBack(queued: $0.id) }
        case "access": store.setAccess(Access(rawValue: rest) ?? .full)
        case "view" where rest == "composer":
            store.view(store.attachments.compactMap(\.viewed), at: 0)
        case "view" where rest == "close": store.closeViewer()
        case "gallery":
            let words = rest.split(separator: " ").map(String.init)
            guard let threadID = store.transcript.threadID, let media = store.threadMedia[threadID],
                let cell = words.last.flatMap(Int.init), let shown = media.items.reversed().dropFirst(cell).first
            else { return }
            switch words.first {
            case "show": store.showInChat(shown.viewed)
            case "add": store.addToMessage(shown.media, name: shown.name)
            default: store.view(threadMedia: threadID, shown.id)
            }
        case "highlight":
            guard let row = proseRow(saying: rest, in: store.transcript) else { return }
            store.highlight(.add(words: rest, start: 0), ofRow: row.id)
        case "highlights":
            let words = rest.split(separator: " ").map(String.init)
            guard let threadID = store.transcript.threadID, let kept = store.threadHighlights[threadID]?.highlights,
                let highlight = words.last.flatMap(Int.init).flatMap({ kept.dropFirst($0).first })
            else { return }
            switch words.first {
            case "reply": store.reply(to: highlight, of: threadID)
            case "remove": store.removeHighlight(highlight.id, itemID: highlight.itemID, of: threadID)
            default: store.showInChat(highlight, of: threadID)
            }
        case "pan": views(ZoomingScrollView.self).last?.pan(toward: rest)
        case "zoom":
            guard let times = Double(rest) else { return }
            views(ZoomingScrollView.self).last?.zoom(times: CGFloat(times))
        case "view":
            let shown = store.transcript.rows.compactMap { row -> ViewedMedia? in
                guard case .media(let media) = row.kind else { return nil }
                return ViewedMedia(name: media.name, video: media.video, source: .media(media.id), drawnSize: media.svgSize, pixels: media.pixels)
            }
            store.view(shown, at: min(Int(rest) ?? 0, max(shown.count - 1, 0)))
        case "slide":
            let words = rest.split(separator: " ").map(String.init)
            guard let share = words.last.flatMap(Double.init),
                  let slider = views(SliderView.self).last(where: { $0.label == words.dropLast().joined(separator: " ") })
            else { return }
            let y = slider.bounds.maxY - 8
            slider.onDrag?(.began, CGPoint(x: slider.bounds.width / 2, y: y))
            slider.onDrag?(.moved, CGPoint(x: slider.bounds.width * share, y: y))
            slider.onDrag?(.ended, CGPoint(x: slider.bounds.width * share, y: y))
        case "page" where rest == "close": store.closeExpandedPage()
        case "notifications" where rest == "quiet":
            UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge, .provisional]) { _, _ in }
        case "press":
            let button: FlippedView? = views(ControlView.self).last { $0.title == rest }
                ?? views(ExpandButton.self).last { !$0.isHidden && $0.words == rest }
                ?? views(RowButton.self).last { !$0.isHidden && $0.words == rest }
            guard let button else { return }
            button.onPress?(CGPoint(x: button.bounds.midX, y: button.bounds.midY))
        case "scroll":
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            let words = rest.split(separator: " ")
            guard let scroll = UIView.first(TranscriptScroller.self, in: window)?.subviews.first as? UIScrollView, let by = words.first.flatMap({ Double($0) }) else { return }
            glide(scroll, by: by, seconds: words.dropFirst().first.flatMap { Double($0) } ?? 0)
        case "scroll-sheet":
            // The longest scroll view of what is presented: the sheet's page.
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            var presented = window?.rootViewController
            while let next = presented?.presentedViewController { presented = next }
            func scrolls(in view: UIView) -> [UIScrollView] { ((view as? UIScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls) }
            guard let view = presented?.view, let by = Double(rest),
                let scroll = scrolls(in: view).max(by: { $0.contentSize.height < $1.contentSize.height })
            else { return }
            let most = max(0, scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)
            scroll.setContentOffset(CGPoint(x: 0, y: min(most, max(-scroll.adjustedContentInset.top, scroll.contentOffset.y + by))), animated: false)
        case "map":
            let words = rest.split(separator: " ", maxSplits: 1).map(String.init)
            guard words.count == 2 else { return }
            let map = views(MapView.self).last
            switch words[0] {
            case "pin": map?.press(pin: words[1])
            case "filter": map?.onFilter(words[1] == "All Places" ? nil : words[1])
            default: views(ControlView.self).last { $0.title == words[1] || $0.help == words[1] }?.press()
            }
        case "branches":
            guard let project = store.composerProject else { return }
            store.showsThreadSettings = true
            store.showBranches(of: project)
        default: break
        }
    }
}
#endif
