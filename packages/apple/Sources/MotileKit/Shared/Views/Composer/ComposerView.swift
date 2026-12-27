import SwiftUI
import UniformTypeIdentifiers

/// Where messages are written. A strip above says what the agent waits for, that it is
/// monitoring, or why it stopped before it finished. On the Mac the model, the reasoning effort
/// and how much the agent may do without asking are under the text, and a strip below says where
/// the thread works: the server, the folder and the branch. On iOS all of that is in the thread's
/// settings, which the model's name opens, and the composer is one line until it is written in.
///
/// A side chat in the right panel has the same composer, writing in the side chat, without the
/// strip of where it works, which is its thread's.
struct ComposerView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    @State private var textHeight: CGFloat = ComposerTextView.minimumHeight
    /// Counts up when the composer is pressed beside its text, which then takes the keyboard.
    @State private var pressed = 0
    #if os(iOS)
    @State private var focused = false
    /// Opens the composer with the keyboard as it comes, in the keyboard's own animation.
    @Environment(\.keyboardShown) private var keyboardShown
    @State private var keyboardUp = false
    /// The keyboard came for the composer. It stays open until that keyboard has gone, so that it
    /// closes in the keyboard's animation even when a sheet takes the focus first.
    @State private var ownsKeyboard = false
    /// Focused while no keyboard came, as with a keyboard with keys.
    @State private var keyless = false
    /// A bot's chat on a phone keeps its text above its buttons, as there is too little room
    /// beside them to type.
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    /// How far the composer's top is from the top of the thread, where its skill menu has to end.
    @State private var room: CGFloat = .infinity

    /// The space the composer's room is measured in: the thread under its top bar.
    static let roomSpace = "composerRoom"

    var body: some View {
        VStack(spacing: 0) {
            topStrip
                .environment(\.underSkillMenu, skillMenuOpen)
            box
                .zIndex(1)
            #if os(macOS)
            // A bot's or a group's chat has no strip: where it runs is its settings'.
            if scope == .main, !store.selectedChat, let project = store.composerProject {
                ContextStrip(project: project, server: store.server(project.serverID))
            }
            #endif
        }
        .background(alignment: .top) {
            // Hangs above the composer from its top edge, over the transcript. It lies behind the
            // composer and its strip, as a strip lies behind the composer, so its open edge tucks
            // under theirs and its shadow falls behind them.
            if skillMenuOpen {
                Color.clear
                    .frame(height: 0)
                    .overlay(alignment: .bottom) { SkillMenuStrip(menu: store.skillMenu, room: room) }
            }
        }
        .onGeometryChange(for: CGFloat.self) { proxy in
            proxy.frame(in: .named(Self.roomSpace)).minY
        } action: { top in
            room = top
        }
        .composerOutlineShadow()
        .frame(maxWidth: Theme.composerWidth)
        .task(id: store.draftWorktreeKey) { if scope == .main { store.readWorktreeStart(fetch: true) } }
        .task(id: store.composerSkillsKey(scope)) { store.prefetchSkills() }
        .onChange(of: store.composerKey(scope)) {
            store.closeSkillMenu()
            if scope == .main { store.composerAnswering = nil }
        }
        .onChange(of: scope == .main && store.selectedGroup != nil ? store.draft(.main) : nil) { store.readAnswering() }
        .onChange(of: store.composerProject?.git) { if scope == .main { store.readWorktreeStart(fetch: false) } }
    }

    @ViewBuilder private var topStrip: some View {
        let activity = store.composerActivity(scope)
        if scope == .main, let thread = store.selectedThread, thread.outOfReach {
            OfflineStrip(server: store.server(thread.serverID))
        } else if store.composerThread(scope) != nil, let approval = activity.approvals.first {
            WaitingStrip(approval: approval, count: activity.approvals.count)
        } else if scope != .main {
            EmptyView()
        } else if let group = store.selectedGroup, let answering = store.composerAnswering {
            AnsweringStrip(answering: answering, faces: group.faces.filter { answering.bots.contains($0.botID) })
        } else if let thread = store.selectedThread, !thread.dialogs.isEmpty {
            DialogStrip(thread: thread)
        } else if let children = store.selectedThread?.children, let first = children.waiting.first,
                  let text = children.waitingText {
            ChildrenStrip(text: text, first: first, count: children.waiting.count)
        } else if let thread = store.selectedThread, !thread.busy, !store.activity.busy, let interruption = thread.interruption {
            InterruptionStrip(interruption: interruption)
        } else if store.selectedThread != nil, store.activity.monitoring {
            monitoringStrip
        } else if let thread = store.selectedThread, let children = thread.children, let text = children.runningText {
            agentsStrip(text, children: children, stops: thread.waitsOnAgents && !store.activity.running)
        } else if let sideChat = store.sideChatToShow {
            SideChatStrip(sideChat: sideChat)
        }
    }

    /// An emptied text, as on sending, takes its least height in the same frame: its measured
    /// height only comes a frame later, and the transcript would show the message over a
    /// composer still tall.
    private var shownTextHeight: CGFloat {
        guard store.draft(scope).isEmpty, store.dictation.pending(in: scope).isEmpty else { return textHeight }
        return ComposerTextView.minimumHeight
    }

    private var skillMenuOpen: Bool {
        store.skillMenuScope == scope && (store.skillMenu != nil || store.skillMenuLoading)
    }

    private var box: some View {
        @Bindable var store = store
        let scope = scope
        var text = ComposerTextView(
            text: Binding { store.draft(scope) } set: { store.setDraft($0, in: scope) },
            height: $textHeight,
            placeholder: placeholder,
            focusKey: store.composerFocusKey(scope, pressed: pressed),
            onSubmit: { store.send(in: scope) },
            onFiles: { store.attach($0, in: scope) },
            onFileDrag: { if scope == .main { store.composerDropTargeted = $0 } },
            skills: store.skillTyping(scope)
        )
        #if os(macOS)
        text.scope = scope
        #else
        text.sendKeys = { store.sendKeys }
        text.onSendKeys = { store.send(with: $0, in: scope) }
        #endif
        text.pending = store.dictation.pending(in: scope)
        text.struck = store.dictation.phase(in: scope) != nil && store.dictation.hold == .cancel
        return VStack(alignment: .leading, spacing: 0) {
            #if os(macOS)
            VStack(alignment: .leading, spacing: 0) {
                aboveText
                text
                    .frame(height: shownTextHeight)
                    .padding(.horizontal, 14)
                    .padding(.top, 12)
            }
            .background { typingArea }

            ViewThatFits(in: .horizontal) {
                controls(.all)
                controls(.noAccess)
                controls(.noEffort)
                controls(.shortModel)
                controls(.symbols)
            }
            #else
            aboveText
            let pending = store.dictation.pending(in: scope)
            let cramped = scope == .main && store.selectedBot != nil && sizeClass == .compact
            let collapsed = !(ownsKeyboard && keyboardShown || keyless) && store.draft(scope).isEmpty && store.attachments(scope).isEmpty
                && pending.isEmpty && !cramped
            let listening = collapsed && store.dictation.phase(in: scope) != nil
            ComposerRows(collapsed: collapsed, micRoom: store.dictation.available ? ComposerMicButton.room : 0) {
                text
                    .reporting(focus: $focused)
                    .focusing(on: pressed + store.composerPresses(scope))
                    .onAppear { if (scope.sideChat?.focus ?? 0) > 0 { pressed += 1 } }
                    .frame(height: shownTextHeight)
                    .opacity(listening ? 0 : 1)
                ComposerTouchControls(collapsed: collapsed)
                ComposerSettingsRoom()
            }
            .geometryGroup()
            .onChange(of: keyboardShown, initial: true) {
                keyboardUp = keyboardShown
                if !keyboardShown, !focused { ownsKeyboard = false }
            }
            .onChange(of: focused) { if focused { ownsKeyboard = true } }
            .task(id: focused) { await openWithoutKeyboard() }
            #endif
        }
        .background {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { pressed += 1 }
        }
        .onChange(of: askedToCompose, initial: true) {
            guard askedToCompose else { return }
            store.composeAsked = nil
            pressed += 1
        }
        .coordinateSpace(.named(Self.space))
        .composerSurface(in: RoundedRectangle(cornerRadius: Self.radius, style: .continuous), shadow: .md)
        .anchorPreference(key: ComposerPlace.self, value: .bounds) { ComposerPlace.Value(box: $0) }
    }

    /// A widget's box to write in opened this composer's thread.
    private var askedToCompose: Bool {
        scope == .main && store.composeAsked.map { store.selection == .thread($0) } == true
    }

    #if os(iOS)
    /// Opens the composer when it is focused and no keyboard came, and closes it again when it is not.
    private func openWithoutKeyboard() async {
        guard focused else {
            if keyless { withAnimation(.smooth(duration: 0.25)) { keyless = false } }
            return
        }
        try? await Task.sleep(for: .milliseconds(400))
        guard !Task.isCancelled, !keyboardUp else { return }
        withAnimation(.smooth(duration: 0.25)) { keyless = true }
    }
    #endif

    @ViewBuilder private var aboveText: some View {
        if scope != .main {
            if !store.attachments(scope).isEmpty { attachments }
        } else if let thread = store.selectedThread, thread.isArchived {
            putAwayBanner(.archived, title: "Archived", action: "Unarchive") { store.setArchived([thread.id], archived: false) }
        } else if let thread = store.selectedThread, let until = thread.snoozedUntil, thread.section == .snoozed {
            putAwayBanner(.snoozed, title: "Snoozed until \(Time.stamp(until))", action: "Wake") { store.wake([thread.id]) }
        }
        if scope == .main, let from = store.selectedDraft?.from {
            ContinuedThreadChip(from: from)
                .padding(.horizontal, 14)
                .padding(.top, 12)
        }
        if scope == .main, !store.attachments.isEmpty {
            attachments
        }
    }

    /// Empty room in the composer: a click there starts typing.
    private var typingArea: some View {
        TypingArea { pressed += 1 }
    }

    static let radius = Radius.xxl
    /// The composer's own space, whose top is 0, for how far a finger holding the microphone went up.
    static let space = "composer"

    private func monitoringLabel(now: Double) -> String {
        guard let thread = store.selectedThread else { return "Monitoring" }
        return "Monitoring: \(Time.elapsed(since: thread.monitoringSince, now: now))"
    }

    private var monitoringStrip: some View {
        HStack(spacing: 0) {
            Image(.eye, size: ControlSize.regular.symbol)
                .foregroundStyle(Color.themeForeground)
                .padding(.leading, ComposerStrip.inset + Self.agentsButtonLead)
                .padding(.trailing, Self.symbolGap)
            TimelineView(.periodic(from: Time.nextSecond, by: 1)) { context in
                Text(monitoringLabel(now: context.date.timeIntervalSince1970))
                    .font(ControlSize.regular.font)
                    .monospacedDigit()
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .fixedSize()
            }
            if let children = store.selectedThread?.children, let text = children.runningText {
                // The button's own room before its symbol is the dot's on its other side.
                Circle()
                    .fill(Color.themeMutedStrongerForeground)
                    .frame(width: 3, height: 3)
                    .padding(.leading, Self.agentsButtonLead)
                agentsButton(text, children: children)
            }
            Spacer(minLength: 8)
            ActionButton("Stop", help: store.shortcuts.help(stopHelp, "thread.stop"), variant: .ghost, margin: ComposerStrip.margin) { store.stop() }
        }
        .modifier(ComposerStrip(edge: .top))
    }

    private var stopHelp: String {
        store.selectedThread?.children?.runningText == nil ? "Stop monitoring" : "Stop monitoring and its agents"
    }

    /// While the agents the thread's agent started work: which, and once its turn is over, the way
    /// to stop them. During the turn the composer's own Stop does.
    private func agentsStrip(_ text: String, children: ThreadChildren, stops: Bool) -> some View {
        HStack(spacing: 0) {
            agentsButton(text, children: children)
                .padding(.leading, ComposerStrip.inset)
            Spacer(minLength: 8)
            if stops {
                ActionButton("Stop", help: store.shortcuts.help("Stop its agents", "thread.stop"), variant: .ghost, margin: ComposerStrip.margin) { store.stop() }
            }
        }
        .modifier(ComposerStrip(edge: .top))
    }

    /// The agents that work, as the way to the Agents tab.
    private func agentsButton(_ text: String, children: ThreadChildren) -> some View {
        let button = { (words: String) in
            ActionButton(
                words, icon: .bot, help: text, variant: .ghost, gap: Self.symbolGap,
                tint: .themeProcess,
                margin: EdgeInsets(top: ComposerStrip.inset, leading: 0, bottom: ComposerStrip.inset, trailing: 0)
            ) { store.rightPanel.open(.agents) }
        }
        // A narrow composer only counts them.
        return ViewThatFits(in: .horizontal) {
            button("\(children.running) working")
            button("\(children.running)")
        }
    }

    /// The room between the monitoring strip's eye and bot and their words.
    private static let symbolGap: CGFloat = 4
    /// The room between the agents button's side and its bot.
    private static let agentsButtonLead = ControlSize.regular.padding - ControlSize.regular.symbolOutset

    private var placeholder: String {
        guard let server = store.composerServer(scope) else { return "Ask anything" }
        let thread = store.composerThread(scope)
        if thread?.isArchived == true { return "Message to bring it back" }
        if thread?.section == .snoozed { return "Message to wake it" }
        if server.state == .clientOutdated { return "Update the app to reach \(server.shortName)" }
        if server.state == .serverOutdated { return "Update \(server.shortName) to continue" }
        if server.state == .off { return "\(server.shortName) is off" }
        if server.state != .connected { return "Waiting for \(server.shortName)" }
        if server.models.isEmpty && server.known { return "Install Claude Code, Codex, Antigravity or OpenCode" }
        if store.asking(scope) != nil { return "Type your own answer" }
        if store.composerActivity(scope).running { return "Send a follow-up" }
        if scope == .main, let bot = store.selectedBot { return "Message \(bot.name)" }
        if scope == .main, let group = store.selectedGroup { return "Message \(group.title)" }
        return scope == .main ? "Ask anything" : "Ask on the side"
    }

    /// How far the archived or snoozed banner's round button stands from the composer's top and side.
    private static let bannerButtonInset: CGFloat = 5

    /// Says the open thread is archived or snoozed, with the way back: a round button tucked into
    /// the composer's corner.
    private func putAwayBanner(_ section: ThreadSection, title: String, action: String, perform: @escaping () -> Void) -> some View {
        HStack(spacing: 8) {
            if let symbol = section.symbol {
                Image(symbol, size: .sm)
            }
            Text(title)
                .fontWeight(.medium)
            Spacer()
            ActionButton(action, variant: .link, round: true, action: perform)
        }
        .font(.ui(.xs))
        .padding(.leading, 16)
        .padding(.trailing, Self.bannerButtonInset)
        .padding(.top, Self.bannerButtonInset)
        #if os(macOS)
        .padding(.bottom, -Self.bannerButtonInset)
        #endif
    }

    private var attachments: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .bottom, spacing: 8) {
                let attached = store.attachments(scope)
                let labels = AttachmentMarks.labels(attached.map(\.markedName))
                let numbers = Dictionary(zip(attached.map(\.id), labels.map { String($0.drop { $0 != "#" }) })) { first, _ in first }
                let pictured = attached.filter(\.pictured)
                ForEach(pictured) { attachment in
                    AttachmentTile(attachment: attachment, number: numbers[attachment.id] ?? "") {
                        let viewable = pictured.filter { $0.viewed != nil }
                        guard let index = viewable.firstIndex(of: attachment) else { return }
                        store.view(viewable.compactMap(\.viewed), at: index)
                    }
                }
                ForEach(attached.filter { !$0.pictured }) { attachment in
                    AttachmentFileTile(attachment: attachment, number: numbers[attachment.id] ?? "")
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 12)
        }
    }

    static func effortLabel(_ effort: String) -> String {
        switch effort {
        case "xhigh": return "Extra"
        case "": return "Default"
        default: return effort.prefix(1).uppercased() + String(effort.dropFirst())
        }
    }

    static func effortSymbol(_ effort: String) -> Symbol {
        switch effort {
        case "none", "minimal", "low": .effortLow
        case "medium": .effortMedium
        case "high": .effortHigh
        case "xhigh": .zap
        case "max": .rocket
        case "persistent": .infinity
        case "ultracode": .botMessageSquare
        default: .gauge
        }
    }

    /// How far the buttons at the ends of the row stand from the composer's edges, as from its top
    /// and bottom, so that the row is `floatingHeight` tall.
    static let edge = (floatingHeight - ControlSize.regular.height) / 2
    /// Between the button that sends and what is before it.
    static let sendGap: CGFloat = 4
    /// The width the button that sends takes at the row's end, its room included.
    static let sendRoom = sendGap + ControlSize.regular.height + edge

    static func margin(leading: CGFloat = 1, trailing: CGFloat = 1) -> EdgeInsets {
        EdgeInsets(top: edge, leading: leading, bottom: edge, trailing: trailing)
    }

    #if os(macOS)
    /// The row under the text: attaching on one side, the settings by the send button on the
    /// other. When it is too narrow for all of it, the effort and the access are only their
    /// icons, then the model too. The space between its controls and around them
    /// is their margins, so each takes clicks up to the next one and to the composer's edges.
    private func controls(_ fit: ComposerSettingsFit) -> some View {
        let dictating = store.dictation.phase(in: scope) != nil
        let hold = dictating ? store.dictation.hold : nil
        return HStack(spacing: 0) {
            ActionButton(
                "", picture: AnyView(DictationFirstGlyph(turned: dictating, hold: hold, plusSize: .lg)), help: dictating ? "Cancel dictation" : "Attach files",
                variant: hold?.variant ?? .ghost, round: true, tint: hold == nil ? .themeForeground : hold?.tint, margin: Self.margin(leading: Self.edge)
            ) {
                dictating ? store.dictation.cancel() : chooseFiles()
            }
            .accessibilityLabel(dictating ? "Cancel dictation" : "Attach files")
            ZStack {
                HStack(spacing: 0) {
                    typingArea
                        .frame(minWidth: 10, maxWidth: .infinity, maxHeight: .infinity)
                    // A bot runs the model its settings give it, and a group chat's members each their own.
                    if scope != .main || !store.selectedChat {
                        ComposerSettings(fit: fit)
                    }
                }
                .opacity(dictating ? 0 : 1)
                .allowsHitTesting(!dictating)
                if dictating {
                    DictationBar()
                }
            }
            if store.dictation.available { ComposerMicButton() }
            ComposerSendButtons()
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func chooseFiles() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return }
        store.attach(panel.urls, in: scope)
    }
    #endif
}

/// Stops the turn that runs, and sends what is written: into that turn, or queued behind it. A long
/// press, or a right click on the Mac, sends it the other way.
/// While the client tries to reach the server neither works, and the last of them waits for it,
/// sending signals.
struct ComposerSendButtons: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope

    var body: some View {
        let running = store.composerActivity(scope).running && store.composerThread(scope) != nil
        let sends = !running || store.hasMessage(scope)
        let state = store.composerServer(scope)?.state
        let connecting = state == .connecting || state == .disconnected
        let off = state == .off
        let dictating = store.dictation.phase(in: scope)
        let held = dictating == nil ? nil : store.dictation.hold
        HStack(spacing: 0) {
            if running, dictating == nil {
                let waits = connecting && !sends
                ActionButton(
                    "", picture: AnyView(RoundedRectangle(cornerRadius: 2.5).frame(width: 11, height: 11)),
                    help: store.shortcuts.help("Stop", "thread.stop"), variant: waits ? .waiting : .danger, round: true,
                    signals: waits, glass: true, margin: ComposerView.margin(leading: ComposerView.sendGap, trailing: sends ? ComposerView.sendGap : ComposerView.edge)
                ) {
                    store.stop(scope)
                }
                .disabled(state != .connected)
                .accessibilityLabel("Stop")
            }
            if sends || dictating != nil {
                ActionButton(
                    icon: .arrowUp, help: store.attachmentsHold(scope) ?? (off ? offHelp : running ? whileRunning : "Send"),
                    variant: connecting ? .waiting : held == .send ? .stop : .primary,
                    symbolSize: .md, round: true, signals: connecting, glass: true, margin: ComposerView.margin(leading: ComposerView.sendGap, trailing: ComposerView.edge)
                ) {
                    dictating == nil ? store.send(in: scope) : store.dictation.stop(send: true)
                }
                .menu(dictating == nil ? menu(running: running) : [])
                .disabled(dictating.map { $0 != .recording || (held ?? .send) != .send } ?? !store.canSend(scope))
                .accessibilityLabel("Send")
            }
        }
    }

    private func menu(running: Bool) -> [MenuItem] {
        var items = running && switchesTo == nil ? [alternate] : []
        if scope == .main, store.startsSideChats {
            items.append(MenuItem("Send as Side Chat", symbol: .messagesSquare) { store.sendAsSideChat() })
        }
        return items
    }

    /// The model the message switches the thread to, which waits for the turn that runs to end.
    private var switchesTo: HandoffEnd? { store.composerThread(scope)?.pick?.switchesTo }

    /// Sends this once the other way, as the keys in `whileRunning` do.
    private var alternate: MenuItem {
        MenuItem(store.steers ? "Queue" : "Steer", symbol: store.steers ? .clock : .zap) { store.send(alternate: true, in: scope) }
    }

    private var offHelp: String {
        "\(store.composerServer(scope)?.shortName ?? "The server") is off"
    }

    /// What sending does while the agent works, and the keys that do the other.
    private var whileRunning: String {
        if switchesTo != nil { return "Queue (switches when this turn ends)" }
        let steers = store.steers
        let what = steers ? "Steer" : "Queue"
        #if os(macOS)
        let context: Set<String> = ["composerFocus", "threadOpen", "turnRunning"]
        if let keys = store.shortcuts.label("composer.sendAlternate", in: context) {
            return "\(what) (\(keys) \(steers ? "queues" : "steers"))"
        }
        #endif
        return what
    }
}

/// Where the composer is, for the transcript behind it.
struct ComposerPlace: PreferenceKey {
    struct Value {
        /// The composer with the room around it, which the rows end above.
        var room: Anchor<CGRect>?
        var box: Anchor<CGRect>?
    }

    static var defaultValue: Value { Value() }

    static func reduce(value: inout Value, nextValue: () -> Value) {
        let next = nextValue()
        value.room = next.room ?? value.room
        value.box = next.box ?? value.box
    }
}
