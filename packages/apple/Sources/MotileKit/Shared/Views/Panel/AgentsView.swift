import SwiftUI

/// The space between the right panel's list rows, split around each: it looks empty but is the row's.
let panelRowMargin = EdgeInsets(top: 1, leading: 0, bottom: 1, trailing: 0)

/// The room under the end of what the right panel scrolls through, so that it never ends on the window's edge.
#if os(macOS)
let panelEndRoom: CGFloat = 64
#else
let panelEndRoom: CGFloat = 48
#endif

/// The agents the thread's agent has started. The lists of the threads shown last stay built under
/// the open one's, as the sidebar does, so that going back to one finds it where it was left.
struct AgentsSurface: View {
    @Environment(AppStore.self) private var store
    /// The threads whose lists stay built, the one shown last at the end.
    @State private var kept: [String] = []

    /// How many lists stay built besides the open thread's.
    private static let keeps = 4

    var body: some View {
        let open = store.selectedThread?.id
        ZStack {
            ForEach(kept + (open.map { kept.contains($0) ? [] : [$0] } ?? []), id: \.self) { thread in
                AgentsList(threadID: thread)
                    .putAway(thread != open)
            }
            if open == nil {
                PanelMessage(text: "The agents this thread starts show up here.")
            }
        }
        .onChange(of: open, initial: true) { _, open in
            guard let open else { return }
            kept = Array((kept.filter { $0 != open } + [open]).suffix(Self.keeps + 1))
        }
    }

    /// "1 waiting · 2 working · 1 done · $4.20", leaving out what there is none of, each count
    /// in its state's colour.
    static func summary(of agents: [AgentInfo]) -> Text {
        guard !agents.isEmpty else { return Text(verbatim: "No agents") }
        let words: [(AgentState, String)] = [(.waiting, "waiting"), (.working, "working"), (.limited, "limited"), (.done, "done"), (.failed, "failed"), (.stopped, "stopped")]
        let counts = words.compactMap { state, word -> Text? in
            let count = agents.count { $0.state == state }
            return count > 0 ? Text(verbatim: "\(count) \(word)").foregroundStyle(state.color) : nil
        }
        let spent = agents.compactMap(\.costUSD)
        let total = spent.isEmpty ? [] : [Text(verbatim: SpendingView.cost(spent.reduce(0, +)))]
        return Text(dotted: counts + total)
    }
}

/// One thread's agents, the ones at work first and the ones that ended folded under them, and the
/// thread whose agent started it. An agent opens in the thread's place: one started through your
/// server in its own thread, any other read only.
private struct AgentsList: View {
    @Environment(AppStore.self) private var store
    let threadID: String
    /// Whether the agents that ended are shown, once the user has said. Until then they are
    /// while none works.
    @State private var showsEnded: Bool?

    var body: some View {
        let agents = store.agents(of: threadID)
        let parent = store.anyThread(threadID)?.parentID.flatMap { store.anyThread($0) }
        if agents.isEmpty && parent == nil {
            PanelMessage(text: store.selectedBot == nil ? "The agents this thread starts show up here." : "The agents this bot starts show up here.")
        } else {
            let working = agents.filter { !$0.previous }
            let ended = agents.filter(\.previous)
            let shown = showsEnded ?? working.isEmpty
            VStack(spacing: 0) {
                PanelBar {
                    AgentsSurface.summary(of: agents)
                        .font(.ui(.xs, weight: .medium))
                        .foregroundStyle(Color.themeMutedForeground)
                    Spacer()
                }
                ScrollView {
                    LazyVStack(spacing: 0) {
                        if let parent { ParentRow(thread: parent) }
                        ForEach(working) { AgentRow(agent: $0).equatable() }
                        if !ended.isEmpty {
                            EndedHeader(agents: ended, shown: shown) { showsEnded = !shown }
                            // A row of its own once its agent ended, never the one drawn while it worked.
                            if shown { ForEach(ended) { AgentRow(agent: $0).equatable().id("ended/\($0.id)") } }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.top, 8 - panelRowMargin.top)
                    .padding(.bottom, panelEndRoom - panelRowMargin.bottom)
                }
            }
        }
    }
}

/// The thread whose agent started this one, which a click opens.
private struct ParentRow: View {
    @Environment(AppStore.self) private var store
    let thread: ThreadInfo

    var body: some View {
        Button {
            store.openStartedThread(thread.id)
        } label: {
            HStack(spacing: 6) {
                Image(.cornerLeftUp, size: .md)
                    .foregroundStyle(Color.themeForeground)
                Text("Go Back to Parent Thread")
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 6)
            }
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, minHeight: ControlSize.regular.height, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .padding(.bottom, 4)
    }
}

/// Over the agents that ended: how many, and how many of them failed. A click folds them.
private struct EndedHeader: View {
    let agents: [AgentInfo]
    let shown: Bool
    let toggle: () -> Void

    var body: some View {
        let failed = agents.count { $0.status == .failed }
        Button(action: toggle) {
            HStack(spacing: 8) {
                Text("Previous Agents")
                    .font(.ui(.xs, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                Text("\(agents.count)")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                if failed > 0 {
                    Text("\(failed) failed")
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeDestructive)
                }
                Spacer(minLength: 6)
                Chevron(open: shown)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
            .padding(.horizontal, 10)
            .frame(height: ControlSize.regular.height)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .padding(.top, 6)
    }
}

/// An agent: how it is doing, what it is doing or said last, and what it runs on and has spent.
/// One that works in a thread of its own can be stopped from here.
/// Drawn again only when its agent changed: a list of agents is sent whole when any of them does.
private struct AgentRow: View, Equatable {
    @Environment(AppStore.self) private var store
    let agent: AgentInfo
    @State private var hovered = false
    @Environment(\.surface) private var surface

    private var stoppable: Bool { agent.working && agent.threadID != nil }
    private var shown: Bool { store.rightPanel.shownAgent == agent.id }

    static func == (one: AgentRow, other: AgentRow) -> Bool { one.agent == other.agent }

    var body: some View {
        Button {
            open()
        } label: {
            HStack(alignment: .top, spacing: 10) {
                AgentAvatar(agent: agent.agent, state: agent.state, bot: agent.bot)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(agent.title)
                            .font(.ui(.sm, weight: .medium))
                            .foregroundStyle(Color.themeForeground)
                            .lineLimit(1)
                        if let kind = agent.kind {
                            Text(kind)
                                .font(.ui(.xs))
                                .foregroundStyle(Color.themeMutedForeground)
                                .lineLimit(1)
                                .layoutPriority(-1)
                        }
                        if agent.state.flagged {
                            Text(agent.label)
                                .font(.ui(.xs, weight: .medium))
                                .foregroundStyle(agent.state.color)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 6)
                        AgentTime(agent: agent)
                            .opacity(hovered && stoppable ? 0 : 1)
                    }
                    // Always one line, so that a row keeps its height as what its agent does changes.
                    Text(agent.detail)
                        .font(.ui(.xs))
                        .foregroundStyle(agent.status == .failed ? Color.themeDestructive : Color.themeMutedForeground)
                        .lineLimit(1, reservesSpace: true)
                    facts
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            // An agent that another agent started stands in from it.
            .padding(.leading, agent.parent == nil ? 0 : 18)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(selected: shown, inset: panelRowMargin, hovered: hovered))
        .overlay {
            if store.rightPanel.visitedAgent == agent.id {
                RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
                    .strokeBorder(surface.color(.controlLit), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                    .padding(panelRowMargin)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .topTrailing) {
            if hovered && stoppable {
                ActionButton(icon: .circleStop, help: "Stop \(agent.title)", size: .small) { stop() }
                    .environment(\.row, shown ? .rowSelected : .row)
                    .padding(.top, 8 - (ControlSize.small.height - 18) / 2 + panelRowMargin.top)
                    .padding(.trailing, 6)
            }
        }
        .onHover { hovered = $0 }
        .contextMenu {
            Button(agent.bot != nil ? "Open Chat" : agent.threadID == nil ? "Show What It Did" : "Open Thread") { open() }
            if stoppable { Button("Stop Agent") { stop() } }
        }
    }

    /// "6.1-Sol · work · 21K context · $4.2", as far as each is known, with the gateway's symbol
    /// after the model of one that runs through the gateway.
    @ViewBuilder private var facts: some View {
        let runsOn = [agent.model, agent.account, agent.server.map { "on \($0)" }].compactMap { $0 }
        let usage = agent.usage?.components(separatedBy: " · ") ?? []
        if !(runsOn + usage).isEmpty {
            ProxiedLine(parts: runsOn + usage, proxied: agent.gateway && !runsOn.isEmpty, pinned: agent.pinned, fontSize: .xs)
        }
    }

    private func open() {
        store.rightPanel.visit(agent: agent.id)
        if let bot = store.bot(agent.bot?.botID) { return store.openChat(of: bot) }
        if let thread = agent.threadID, let server = agent.serverID { return store.openThread(thread, on: server) }
        if let thread = agent.threadID { return store.openStartedThread(thread) }
        store.rightPanel.showAgent(agent.id)
    }

    private func stop() {
        guard let thread = agent.threadID else { return }
        store.stop(threadID: thread)
    }
}

/// How long the agent has worked so far, or worked in all, or until its usage limit stopped it.
struct AgentTime: View {
    let agent: AgentInfo

    var body: some View {
        if agent.working && agent.state != .limited {
            TimelineView(.periodic(from: Time.nextSecond, by: 1)) { context in
                time(Time.elapsed(since: agent.startedAt, now: context.date.timeIntervalSince1970), Color.themeProcess)
            }
        } else if let milliseconds = agent.durationMs {
            time(Time.duration(milliseconds: milliseconds), Color.themeMutedStrongerForeground)
        }
    }

    private func time(_ text: String, _ color: Color) -> some View {
        Text(text)
            .font(.ui(.xs, weight: .medium))
            .monospacedDigit()
            .foregroundStyle(color)
            .fixedSize()
    }
}
