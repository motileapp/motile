#if os(macOS)
import AppKit
import SwiftUI

/// The right side of the window: the open thread with the composer over its end, or the start
/// of a new one.
struct ThreadPane: View {
    @Environment(AppStore.self) private var store
    /// How far the title starts from the pane's left edge: past the window's buttons when the
    /// sidebar is hidden.
    var titleInset: CGFloat = besideSidebarInset
    static let besideSidebarInset: CGFloat = 16
    /// The right panel is beside the pane, so the window's last button isn't over it.
    var besidePanel = false
    /// It is the right panel's Chat tab, beside the bot's page: the panel's tabs are over it, and
    /// it keeps as close to the sides as the panel's side chats.
    var inPanel = false
    @State private var renaming: ThreadInfo?
    @State private var deleting: ThreadInfo?

    private static let composerBottomGap: CGFloat = 16

    private var isStart: Bool {
        guard let draft = store.selectedDraft else { return false }
        return store.transcriptIsEmpty && !store.isSending(draft)
    }

    var body: some View {
        @Bindable var store = store
        let agent = store.shownAgent
        ZStack(alignment: .bottom) {
            if store.selectedChat, store.transcriptIsEmpty, agent == nil {
                ChatWelcome()
            }
            if isStart {
                start
            } else if let agent {
                AgentBar(agent: agent)
                    .padding(.horizontal, Theme.composerPadding)
                    .padding(.top, TranscriptView.overlayGap)
                    .padding(.bottom, Self.composerBottomGap)
                    .frame(maxWidth: .infinity)
                    .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
            } else if let server = store.openThreadRemovedServer {
                UnlinkedThreadBar(server: server)
                    .padding(.horizontal, Theme.composerPadding)
                    .padding(.top, TranscriptView.overlayGap)
                    .padding(.bottom, Self.composerBottomGap)
                    .frame(maxWidth: .infinity)
                    .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
            } else if let moved = store.openThreadMoved {
                MovedThreadBar(moved: moved)
                    .padding(.horizontal, Theme.composerPadding)
                    .padding(.top, TranscriptView.overlayGap)
                    .padding(.bottom, Self.composerBottomGap)
                    .frame(maxWidth: .infinity)
                    .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
            } else if let group = store.selectedGroup, group.closed {
                ClosedGroupBar(group: group)
                    .padding(.horizontal, Theme.composerPadding)
                    .padding(.top, TranscriptView.overlayGap)
                    .padding(.bottom, Self.composerBottomGap)
                    .frame(maxWidth: .infinity)
                    .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
            } else {
                ComposerView()
                    .padding(.horizontal, inPanel ? Theme.panelComposerPadding : Theme.composerPadding)
                    .padding(.top, TranscriptView.overlayGap)
                    .padding(.bottom, inPanel ? Theme.panelComposerPadding : Self.composerBottomGap)
                    .frame(maxWidth: .infinity)
                    .transformAnchorPreference(key: ComposerPlace.self, value: .bounds) { $0.room = $1 }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        .coordinateSpace(.named(ComposerView.roomSpace))
        .transcriptBehind(of: store, ofAgent: agent != nil, inPanel: inPanel, shown: !isStart, under: [])
        .floatingScreen(store)
        .takingDroppedFiles()
        .overlay(alignment: .topLeading) {
            if !inPanel { topBar }
        }
        .navigationTitle(store.selectedThread?.title ?? "New Thread")
        .modal(item: $store.committingProject) { project in
            CommitSheet(project: project)
        }
        .overlay(alignment: .top) { FindingInChat() }
        .overlay(alignment: .topTrailing) { ThreadCorner() }
        .threadPrompts(renaming: $renaming, deleting: $deleting)
    }

    /// The thread's project and name and its git button, drawn in the window's top bar over
    /// this pane.
    private var topBar: some View {
        GeometryReader { proxy in
            HStack(spacing: 8) {
                HStack(spacing: ControlSize.regular.padding) {
                    if store.shownAgent != nil {
                        backButton(help: "Back to the thread", bar: proxy.safeAreaInsets.top) { store.rightPanel.showAgents() }
                    } else if let parent = store.parentThread {
                        backButton(help: "Open \(parent.title)", bar: proxy.safeAreaInsets.top) { store.openStartedThread(parent.id) }
                    }
                    title
                }
                Spacer(minLength: 0)
                if !store.rightPanel.isOpen || besidePanel {
                    mergeButton
                    gitControl
                }
            }
            .padding(.leading, titleInset)
            // Room for the button that shows the right panel, which is at the window's edge. A
            // chat's settings button touches it, so that no click falls between the two.
            .padding(.trailing, besidePanel ? 4 : ToolbarButton.width + (chatSettings ? panelButtonsInset : 12))
            .frame(maxWidth: .infinity)
            .frame(height: proxy.safeAreaInsets.top)
            .offset(y: -proxy.safeAreaInsets.top)
        }
    }

    /// Merges a fork back, while there is something new in it to merge.
    @ViewBuilder private var mergeButton: some View {
        if store.shownAgent == nil, let fork = store.selectedThread, let source = fork.mergesInto.flatMap(store.anyThread) {
            ToolbarButton(symbol: .gitMerge, help: "Merge back into \(source.title)") { store.mergeBack(fork) }
        }
    }

    /// The top bar ends with a bot's or a group chat's settings button.
    private var chatSettings: Bool {
        (store.selectedBot != nil && store.shownAgent == nil) || store.selectedGroup != nil
    }

    /// The git button, or what stands in for it. It is left out while the right panel lies over it,
    /// so that a click on the panel's top bar never reaches it.
    @ViewBuilder private var gitControl: some View {
        if let bot = store.selectedBot, store.shownAgent == nil {
            ToolbarButton(symbol: .slidersHorizontal, help: "\(bot.name)'s settings") { store.openBotSettings(bot) }
        } else if let group = store.selectedGroup {
            ToolbarButton(symbol: .slidersHorizontal, help: "The group chat's settings") { store.openGroupSettings(group) }
        } else if let project = store.gitProject, let control = project.gitControl {
            GitButton(project: project, control: control)
        } else if let project = store.gitProject, store.canInitializeGit(of: project) {
            InitializeGitButton(project: project)
        } else if let base = store.draftBaseToPull {
            PullBaseButton(base: base)
        }
    }

    /// Before the title, the way back to the thread from the agent shown in its place, or to the
    /// thread whose agent started the open one. Its light is as far from the pane's side as from
    /// the bar's top, beside the sidebar, and stays `barButtonGap` short of the title.
    private func backButton(help: String, bar: CGFloat, action: @escaping () -> Void) -> some View {
        ActionButton(icon: .cornerLeftUp, help: help, size: Self.barButtonSize, action: action)
            .padding(.leading, Self.barButtonLead(bar: bar))
            .padding(.trailing, Self.barButtonGap - ControlSize.regular.padding)
    }

    static let barButtonSize = ControlSize.large
    /// How far the light of the button before a top bar's title stays from it.
    static let barButtonGap: CGFloat = 6

    /// What puts the light of the button before a top bar's title as far from the pane's side as
    /// from the bar's top, beside the sidebar, counted from the title's inset.
    static func barButtonLead(bar: CGFloat) -> CGFloat {
        (bar - barButtonSize.height) / 2 - besideSidebarInset
    }

    /// The project, then the thread's name, or the agent's when one is shown in its place. A bot
    /// has its face, its name, and what it is for on its server.
    @ViewBuilder private var title: some View {
        if let bot = store.selectedBot, store.shownAgent == nil {
            botTitle(bot)
        } else if let group = store.selectedGroup {
            groupTitle(group)
        } else {
            threadTitle
        }
    }

    private func botTitle(_ bot: BotInfo) -> some View {
        HStack(spacing: 10) {
            BotFace(bot: bot, size: .xxl, moving: true)
            VStack(alignment: .leading, spacing: 2) {
                Text(bot.name)
                    .font(.ui(.sm, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                Text(bot.subtitle(server: store.server(bot.serverID)?.shortName))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .lineLimit(1)
        .allowsHitTesting(false)
        .overlay {
            RightClickMenu { store.titleActions(rename: { renaming = $0 }, delete: { deleting = $0 }) }
        }
    }

    private func groupTitle(_ group: GroupInfo) -> some View {
        HStack(spacing: 10) {
            GroupFaces(faces: group.faces, size: .xxl)
            VStack(alignment: .leading, spacing: 2) {
                Text(group.title)
                    .font(.ui(.sm, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                Text(group.subtitle)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .lineLimit(1)
        .allowsHitTesting(false)
        .overlay {
            RightClickMenu { store.titleActions(rename: { renaming = $0 }, delete: { deleting = $0 }) }
        }
    }

    private var threadTitle: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let parts = store.composerProjectLine {
                ProjectLine(project: store.composerProject, parts: parts, size: .xs)
            }
            Text(store.shownAgent?.title ?? store.selectedThread?.title ?? "New Thread")
                .font(.ui(.sm, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
        }
        .lineLimit(1)
        .allowsHitTesting(false)
        .overlay {
            RightClickMenu { store.titleActions(rename: { renaming = $0 }, delete: { deleting = $0 }) }
        }
    }

    /// The empty state of a new thread: a question, and the composer a little above the middle
    /// of the window.
    private var start: some View {
        GeometryReader { window in
            startBlock
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .padding(.bottom, window.size.height * Self.startLift * 2)
        }
        .ignoresSafeArea(edges: .top)
    }

    /// How far above the middle the start is, as a part of the window's height.
    private static let startLift: CGFloat = 0.03

    private var startBlock: some View {
        VStack(spacing: 26) {
            if store.projects.isEmpty && store.noProjects.isEmpty {
                VStack(spacing: 10) {
                    Text("Add a project to start")
                        .font(.ui(.xxl, weight: .regular))
                    Text("A project is a folder on your server that threads work in.")
                        .font(.ui(.md))
                        .foregroundStyle(Color.themeMutedForeground)
                    ActionButton("Add Project", icon: .folderPlus, variant: .primary, size: .large) { store.addProject() }
                    .disabled(!store.servers.contains { $0.state == .connected })
                    .padding(.top, 8)
                }
            } else {
                Group {
                    headline
                    ComposerView()
                }
                .padding(.horizontal, Theme.composerPadding)
            }
        }
    }

    /// On one line where it fits, with the project under the words otherwise.
    private var headline: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Self.headlineWordSpace) { headlineParts }
            VStack(spacing: Self.headlineLineSpace) { headlineParts }
        }
        .font(.ui(Self.headlineSize))
        .lineLimit(1)
    }

    @ViewBuilder private var headlineParts: some View {
        let selected = store.project(store.selectedDraft?.projectID)
        let headline = Project.headline(selected)
        Text(headline.lead)
            .foregroundStyle(Color.themeForeground)
        Button {
            store.openPanel(.draftProject)
        } label: {
            HStack(spacing: 8) {
                ProjectIcon(project: selected, size: Self.headlineIcon)
                Text(headline.name)
                Image(.chevronDown, size: .md)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
            .padding(.leading, 9)
            .padding(.trailing, 11)
            .padding(.vertical, 3)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .hoverHighlight(radius: Radius.lg)
        .overlay {
            RoundedRectangle(cornerRadius: Radius.lg, style: .continuous).stroke(Color.themeBorder, lineWidth: 1)
        }
    }

    private static let headlineSize = TextSize.xxl
    private static let headlineIcon = IconSize(text: headlineSize)
    private static let headlineWordSpace = (" " as NSString).size(withAttributes: [.font: NSFont.ui(headlineSize)]).width
    private static let headlineLineSpace: CGFloat = 6
}

/// Opens a menu on a right click, or a click with control held, and leaves every other click to
/// what is under it, as the window's top bar takes them to move the window.
private struct RightClickMenu: NSViewRepresentable {
    let groups: () -> [[RowAction]]

    func makeNSView(context: Context) -> MenuArea { MenuArea() }

    func updateNSView(_ view: MenuArea, context: Context) {
        view.groups = groups
    }

    final class MenuArea: NSView {
        var groups: () -> [[RowAction]] = { [] }

        override func hitTest(_ point: NSPoint) -> NSView? {
            guard let event = NSApp.currentEvent else { return nil }
            let opensMenu = event.type == .rightMouseDown || (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
            return opensMenu ? super.hitTest(point) : nil
        }

        override func mouseDown(with event: NSEvent) {
            guard let menu = menu(for: event) else { return }
            NSMenu.popUpContextMenu(menu, with: event, for: self)
        }

        override func menu(for event: NSEvent) -> NSMenu? {
            let groups = groups()
            return groups.isEmpty ? nil : NSMenu(groups: groups)
        }
    }
}

extension NSMenu {
    /// A menu of `RowAction`s, in groups a line divides.
    convenience init(groups: [[RowAction]]) {
        self.init()
        autoenablesItems = false
        for (index, group) in groups.enumerated() {
            if index > 0 { addItem(.separator()) }
            for action in group {
                let item = ActionMenuItem(title: action.title, run: action.perform)
                item.isEnabled = !action.disabled
                if !action.children.isEmpty { item.submenu = NSMenu(groups: action.children) }
                addItem(item)
            }
        }
    }
}
#endif
