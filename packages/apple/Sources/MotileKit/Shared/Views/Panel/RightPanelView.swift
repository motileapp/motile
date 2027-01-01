import AVKit
import SwiftUI

#if os(macOS)
/// The panel beside the thread: its tabs in the window's top bar, and under them what the open
/// tab shows of the folder the thread works in.
struct RightPanelView: View {
    @Environment(AppStore.self) private var store
    /// The height of the window's top bar, which the tabs are drawn in.
    let topInset: CGFloat
    /// How far the tabs start from the panel's left edge, when the panel reaches the window's
    /// buttons.
    var tabInset: CGFloat?

    var body: some View {
        let tabs = store.rightPanel.tabs
        VStack(spacing: 0) {
            PanelLine()
            PanelContent(active: tabs.active)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .top) {
            let edge = PanelTabStrip.edge(in: topInset)
            PanelTabStrip(tabs: tabs, edge: edge, leading: tabInset ?? edge)
                // The buttons that maximize and hide the panel are at the window's edge.
                .padding(.trailing, 2 * ToolbarButton.width + 14)
                .frame(height: topInset)
                .offset(y: -topInset)
        }
    }
}
#endif

/// What the open tab shows of the folder the thread works in.
struct PanelContent: View {
    @Environment(AppStore.self) private var store
    let active: PanelTab?

    var body: some View {
        let terminals = store.terminals
        surface
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { store.rightPanel.frame = $0 }
            .asking(Binding { terminals.closing } set: { terminals.closing = $0 }) { terminals.confirmation(of: $0) }
    }

    @ViewBuilder
    private var surface: some View {
        // The agents and the media are the thread's own, kept with it, so they show while the
        // server is away too.
        if active == .chat {
            // The bot's chat itself shows through, laid out where the panel is.
            Color.clear.allowsHitTesting(false)
        } else if let threadID = active?.sideChat, store.panelTarget != nil {
            SideChatSurface(threadID: threadID).id(threadID)
        } else if active == .agents, store.panelTarget != nil {
            AgentsSurface()
        } else if active == .media, let target = store.panelTarget {
            MediaSurface(threadID: target.threadID)
        } else if active == .highlights, let target = store.panelTarget {
            HighlightsSurface(threadID: target.threadID)
        } else if active == .screen, let target = store.panelTarget {
            ScreenSurface(target: target)
        } else if store.selectedChat, let detail = store.rightPanel.tabs.detail, active == store.rightPanel.detailHome {
            ChatDetailSurface(detail: detail)
        } else if active == .memory, let bot = store.selectedBot {
            BotMemorySurface(bot: bot).id(bot.id)
        } else if active == .routines, let bot = store.selectedBot {
            BotRoutinesSurface(bot: bot)
        } else if active == .pages, let bot = store.selectedBot {
            BotPagesSurface(bot: bot)
        } else if active == .members, let group = store.selectedGroup {
            GroupMembersSurface(group: group)
        } else if let reason = active?.looksInFolder == true ? store.folderUnavailable : store.panelUnavailable {
            PanelMessage(text: reason)
        } else if let target = store.panelTarget {
            switch active {
            case .diff: DiffSurface(target: target)
            case .files: FilesSurface(target: target)
            case .file(let path): FileSurface(target: target, path: path).id(path)
            case .change(let turn, let path): ChangeSurface(target: target, turn: turn, path: path).id(active)
            case .agents: AgentsSurface()
            case .media: MediaSurface(threadID: target.threadID)
            case .highlights: HighlightsSurface(threadID: target.threadID)
            case .screen: ScreenSurface(target: target)
            case .memory, .routines, .pages, .chat: PanelMessage(text: "Only a bot has these.")
            case .members: PanelMessage(text: "Only a group chat has members.")
            case .pullRequest: PullRequestSurface(target: target)
            case .pullRequestNumber(let number): PullRequestSurface(target: target, number: number).id(number)
            case .pullRequests: PullRequestListSurface(target: target)
            case .actions: ActionsListSurface(target: target)
            case .actionRun(let id, _): ActionRunSurface(target: target, id: id).id(id)
            case .linear: LinearSurface(target: target)
            case .linearIssue(let workspace, let id, _): LinearIssueSurface(target: target, workspace: workspace, id: id).id(id)
            case .ricrac: RicracSurface(target: target)
            case .ricracIssue(let workspace, let id, _): RicracIssueSurface(target: target, workspace: workspace, id: id).id(id)
            case .sideChat(let threadID): SideChatSurface(threadID: threadID).id(threadID)
            case .terminal(let id): TerminalSurface(target: target, terminalID: id).id(id)
            case .blank, nil: PanelLauncher(target: target)
            }
        }
    }
}

struct PanelLine: View {
    var body: some View {
        Rectangle()
            .fill(Color.themeBorder)
            .frame(height: 1)
    }
}

/// How far what a tab shows when it has nothing to show keeps from the panel's edges.
let panelEmptyPadding: CGFloat = 48

/// The words a tab says in the middle of the panel, on lines about 1.4 times as tall as they are.
struct PanelText: View {
    let text: String
    var failed = false
    private static let lineGap: CGFloat = Platform.scale > 1 ? 3 : 2

    var body: some View {
        Text(text)
            .font(.ui(.xs))
            .lineSpacing(Self.lineGap)
            .foregroundStyle(failed ? Color.themeDestructive : Color.themeMutedForeground)
            .multilineTextAlignment(.center)
    }
}

/// What a tab says in the middle of the panel when it has nothing to show.
struct PanelMessage: View {
    let text: String
    var failed = false

    var body: some View {
        PanelText(text: text, failed: failed)
            .textSelection(.enabled)
            .padding(panelEmptyPadding)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// What the changes tab says of a folder that is no git repository, with the button that makes
/// it one.
private struct NoRepositoryMessage: View {
    @Environment(AppStore.self) private var store
    let projectID: String

    var body: some View {
        VStack(spacing: 12) {
            PanelText(text: "This folder isn't a git repository.")
            if let project = store.project(projectID), store.canInitializeGit(of: project) {
                ActionButton("Initialize Git", icon: .gitBranch, pending: store.initializingGit.contains(project.id)) {
                    store.initializeGit(in: project)
                }
            }
        }
        .padding(panelEmptyPadding)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct PanelLoading: View {
    var body: some View {
        Spinner(size: ControlSize.large.symbol)
            .foregroundStyle(Color.themeMutedStrongerForeground)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The room between what a panel bar holds. Buttons side by side are put in a row of their own
/// that gives it to them, so that it only looks empty.
let panelBarGap: CGFloat = 2

/// The strip under the tabs with what the open tab is about and its buttons, on one row or two.
/// A button at either end is as far from the side as from the top and bottom.
struct PanelBar<Content: View, Second: View>: View {
    private let content: Content
    private let second: Second?
    /// Its first control is a button, kept as far from the side as from the top and bottom.
    private let leadsWithButton: Bool
    private static var height: CGFloat { pressable(40) }
    private static var buttonInset: CGFloat { (height - ControlSize.regular.height) / 2 }

    init(leadsWithButton: Bool = false, @ViewBuilder content: () -> Content) where Second == EmptyView {
        self.content = content()
        second = nil
        self.leadsWithButton = leadsWithButton
    }

    init(leadsWithButton: Bool = false, @ViewBuilder content: () -> Content, @ViewBuilder second: () -> Second) {
        self.content = content()
        self.second = second()
        self.leadsWithButton = leadsWithButton
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: panelBarGap) { content }
                .padding(.leading, leadsWithButton ? Self.buttonInset : 14)
                .padding(.trailing, Self.buttonInset)
                .frame(height: Self.height)
            if let second {
                HStack(spacing: panelBarGap) { second }
                    .padding(.horizontal, Self.buttonInset)
                    .padding(.top, panelBarGap / 2)
                    .padding(.bottom, Self.buttonInset)
            }
            PanelLine()
        }
    }
}

/// The bar of a tab that lists things, there however many it has: it says how many, or the tab's
/// name until that is known.
struct PanelTitleBar: View {
    let title: Text

    init(_ title: Text) { self.title = title }
    init(_ title: String) { self.title = Text(verbatim: title) }

    var body: some View {
        PanelBar {
            title
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeMutedForeground)
            Spacer()
        }
    }
}

/// Said over what a tab shows when that is only a part of it.
struct PanelNote: View {
    let text: String

    var body: some View {
        VStack(spacing: 0) {
            Text(text)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeWarning)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .background(Color(platform: Theme.warningTint))
            PanelLine()
        }
    }
}

struct PanelTabStrip: View {
    /// How far the tabs keep from the strip's ends, as far as from its top and bottom.
    static let edge: CGFloat = 8
    /// A strip of its own, as tall as a tab and its edges.
    static let height = PanelTabChip.height + 2 * edge

    /// The edge in a bar of that height, which the tabs are centred in.
    static func edge(in height: CGFloat) -> CGFloat {
        (height - PanelTabChip.height) / 2
    }

    @Environment(AppStore.self) private var store
    let tabs: PanelTabs
    var edge = Self.edge
    /// Where the first tab starts.
    var leading = Self.edge
    @State private var reorder = Reorder(.horizontal)

    var body: some View {
        if store.selectedChat {
            chatStrip
        } else {
            strip
        }
    }

    /// A chat's tabs are always the same few, so they all show: with their titles where they fit,
    /// on a phone with each title under its icon, and otherwise as icons that name themselves on
    /// the Mac, or on a phone as a strip that scrolls, faded at an end with more behind it.
    /// They can't be closed, so they don't look like the tabs that can: the open one is
    /// underlined, not lit, and only the pointer lights one.
    private var chatStrip: some View {
        ViewThatFits(in: .horizontal) {
            paddedChatTabs(.full)
            #if os(iOS)
            paddedChatTabs(.stacked)
            scrollingChatTabs
            #else
            paddedChatTabs(.icon)
            #endif
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }

    /// The line under a chat's tab that is open.
    static let underline: CGFloat = 2
    /// How far scrolling tabs fade out at an end with more behind it.
    static let fade: CGFloat = scaled(56)
    /// How much has to be hidden at an end before its fade is at its strongest, so a sliver past it shows too.
    static let fadeRamp: CGFloat = scaled(12)

    private func paddedChatTabs(_ shape: PanelTabChip.Shape, scrolls: Bool = false) -> some View {
        chatTabs(shape, scrolls: scrolls)
            .padding(.leading, leading - PanelTabChip.margin)
            .padding(.trailing, edge - PanelTabChip.margin)
    }

    private var scrollingChatTabs: some View {
        ScrollViewReader { strip in
            ScrollView(.horizontal, showsIndicators: false) {
                paddedChatTabs(.stacked, scrolls: true)
                    .frame(maxHeight: .infinity)
            }
            .scrollClipDisabled()
            .scrollDisabled(reorder.dragged != nil)
            .fadesHiddenEdges(.horizontal, length: Self.fade, ramp: Self.fadeRamp)
            .onChange(of: tabs.active, initial: true) {
                guard let active = tabs.active else { return }
                withAnimation { strip.scrollTo(active.id, anchor: .center) }
            }
        }
    }

    /// On the Mac, and in a strip that scrolls, each tab is as wide as it needs; on iOS they share
    /// the strip otherwise. A bot's can be dragged into another order, which every bot takes.
    private func chatTabs(_ shape: PanelTabChip.Shape, scrolls: Bool) -> some View {
        let shares = Platform.scale > 1 && !scrolls
        let moves = store.selectedGroup == nil
        return (shares ? AnyLayout(SharedStrip()) : AnyLayout(HStackLayout(spacing: 0))) {
            ForEach(reorder.arranged(tabs.tabs, by: \.id)) { tab in
                if moves, tab != .chat {
                    chatTab(tab, shape, moves: true)
                        .reorderable(tab.id, in: reorder)
                } else {
                    chatTab(tab, shape, moves: false)
                }
            }
        }
        .fixedSize(horizontal: !shares, vertical: false)
        .reorderSpace(reorder, ids: tabs.tabs.map(\.id), light: PanelTabChip.light) { id, index in
            guard let tab = tabs.tabs.first(where: { $0.id == id }) else { return }
            store.rightPanel.moveBotTab(tab, to: index)
        } copy: { id in
            if let tab = tabs.tabs.first(where: { $0.id == id }) {
                PanelTabChip(tab: tab, active: tab == tabs.active, shape: shape)
                    .frame(height: PanelTabChip.height)
            }
        }
    }

    private func chatTab(_ tab: PanelTab, _ shape: PanelTabChip.Shape, moves: Bool) -> some View {
        PanelTabChip(tab: tab, active: tab == tabs.active, reorder: moves ? reorder : nil, shape: shape)
            .frame(maxHeight: .infinity)
            .id(tab.id)
            .overlay(alignment: .bottom) {
                if tab == tabs.active {
                    Capsule()
                        .fill(Color.themeForeground)
                        .frame(height: Self.underline)
                        .padding(.horizontal, PanelTabChip.margin)
                        // On the line under the strip, as underlined tabs have it.
                        .offset(y: 1)
                }
            }
    }

    private var strip: some View {
        let ids = tabs.tabs.map(\.id)
        return ScrollViewReader { strip in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 0) {
                    if !tabs.isBlank {
                        ForEach(reorder.arranged(tabs.tabs, by: \.id)) { tab in
                            PanelTabChip(tab: tab, active: tab == tabs.active, reorder: reorder)
                                .reorderable(tab.id, in: reorder, menu: !store.selectedChat ? PanelTabChip.menu(tab, in: store.rightPanel) : [])
                        }
                    }
                    if store.panelUnavailable == nil, !tabs.isBlank, !store.selectedChat {
                        // Opened after the tap, as iOS slides a button that its own tap moves.
                        ActionButton(icon: .plus, help: "New tab", margin: .beside(leading: PanelTabChip.margin)) {
                            DispatchQueue.main.async { store.rightPanel.openBlank() }
                        }
                    }
                }
                // Every tab is as wide as its title needs.
                .fixedSize(horizontal: true, vertical: false)
                .reorderSpace(reorder, ids: ids, light: PanelTabChip.light) { id, index in
                    guard let tab = tabs.tabs.first(where: { $0.id == id }) else { return }
                    store.rightPanel.moveTab(tab, to: index)
                } copy: { id in
                    if let tab = tabs.tabs.first(where: { $0.id == id }) {
                        PanelTabChip(tab: tab, active: tab == tabs.active)
                    }
                }
                .padding(.leading, leading - PanelTabChip.margin)
                .padding(.trailing, edge - PanelTabChip.margin)
                .frame(maxHeight: .infinity)
            }
            .barTintHidden()
            .scrollDisabled(reorder.dragged != nil)
            #if os(iOS)
            .fadesHiddenEdges(.horizontal, length: Self.fade, ramp: Self.fadeRamp)
            #endif
            .onChange(of: tabs.active, initial: true) {
                guard let active = tabs.active else { return }
                #if os(iOS)
                withAnimation { strip.scrollTo(active.id, anchor: .center) }
                #else
                strip.scrollTo(active.id)
                #endif
            }
        }
    }
}

/// Tabs side by side sharing the strip: in equal shares when the widest fits its share, and
/// otherwise each as wide as it needs with what is left shared out. It is never narrower than the
/// tabs need, so that a `ViewThatFits` passes it over when a tab would be cut short.
private struct SharedStrip: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let ideals = subviews.map { $0.sizeThatFits(.unspecified) }
        let needed = ideals.reduce(0) { $0 + $1.width }
        let height = proposal.height ?? ideals.map(\.height).max() ?? 0
        guard let width = proposal.width, width.isFinite else { return CGSize(width: needed, height: height) }
        return CGSize(width: max(width, needed), height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard !subviews.isEmpty else { return }
        let ideals = subviews.map { $0.sizeThatFits(.unspecified).width }
        let count = CGFloat(subviews.count)
        let share = bounds.width / count
        let equal = (ideals.max() ?? 0) <= share
        let extra = max(0, bounds.width - ideals.reduce(0, +)) / count
        var x = bounds.minX
        for (subview, ideal) in zip(subviews, ideals) {
            let width = equal ? share : ideal + extra
            subview.place(at: CGPoint(x: x, y: bounds.minY), anchor: .topLeading, proposal: ProposedViewSize(width: width, height: bounds.height))
            x += width
        }
    }
}

/// The menu items that open and switch the panel's tabs.
struct PanelTabCommands: View {
    let store: AppStore

    var body: some View {
        let panel = store.rightPanel
        let switchable = panel.isOpen && panel.tabs.tabs.count > 1
        Button("New Tab") { panel.openBlank() }
            .shortcut("rightPanel.new", in: store.shortcuts)
            .disabled(store.panelUnavailable != nil)
        Button("Show Next Tab") { panel.activate(offset: 1) }
            .shortcut("rightPanel.nextTab", in: store.shortcuts)
            .disabled(!switchable)
        Button("Show Previous Tab") { panel.activate(offset: -1) }
            .shortcut("rightPanel.previousTab", in: store.shortcuts)
            .disabled(!switchable)
    }
}

struct PanelTabChip: View {
    @Environment(AppStore.self) private var store
    let tab: PanelTab
    let active: Bool
    /// The strip the tab is moved in, whose hold is no press.
    var reorder: Reorder?
    var shape = Shape.full
    @State private var hovering = false

    enum Shape {
        /// Its icon and its title side by side.
        case full
        /// Its title under its icon, as a phone's tab bar has them.
        case stacked
        /// Its icon alone, which names it when the pointer rests on it.
        case icon
    }
    @Environment(\.surface) private var surface

    static let height = ControlSize.regular.height
    private static let closeSize = ControlSize.inset.height
    private static let closeMargin = ControlSize.insetMargin
    /// How far above and under the tab a finger still presses it.
    private var reach: CGFloat { max(0, (Platform.minimumPress - height) / 2) }
    /// The room a stacked tab keeps from the strip's top and bottom, which it takes the rest of,
    /// so that its light keeps clear of its icon and title.
    private static let stackedEdge: CGFloat = 4

    /// A stacked tab is as tall as its strip lets it be; the others are as tall as a control.
    private var height: CGFloat {
        shape == .stacked ? PanelTabStrip.height - 2 * Self.stackedEdge : Self.height
    }
    /// The room on each side that looks empty but is the tab's, so no click falls between tabs.
    static let margin: CGFloat = 1
    /// The light a dragged tab lies on.
    static let light = ReorderLight(inset: EdgeInsets(top: 0, leading: margin, bottom: 0, trailing: margin))

    var body: some View {
        let panel = store.rightPanel
        let fills = store.selectedChat && Platform.scale > 1
        let underlined = store.selectedChat
        HStack(spacing: 6) {
            if shape == .stacked {
                VStack(spacing: 1) {
                    icon
                    Text(store.title(of: tab))
                        .font(.ui(.xxs, weight: .medium))
                        .lineLimit(1)
                }
            } else {
                icon
                    .accessibilityLabel(store.title(of: tab))
            }
            if shape == .full {
                Text(store.title(of: tab))
                    .font(.ui(.xs, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            if !store.selectedChat {
                Color.clear
                    .frame(width: Self.closeSize, height: Self.closeSize)
            }
        }
        .padding(.leading, shape == .full ? 9 : 6)
        .padding(.trailing, !store.selectedChat ? Self.closeMargin : shape == .full ? 9 : 6)
        // An icon alone lights as a square, as an icon button does.
        .frame(width: shape == .icon ? Self.height : nil, height: height)
        .frame(maxWidth: fills ? .infinity : 180, alignment: fills ? .center : .leading)
        .padding(.vertical, reach)
        .padding(.horizontal, Self.margin)
        .button(
            .highlight(
                selected: active && !underlined, lit: hovering,
                inset: EdgeInsets(top: reach, leading: Self.margin, bottom: reach, trailing: Self.margin),
                faded: !(underlined && active), small: true)
        ) {
            guard reorder?.isMoving != true else { return }
            panel.activate(tab)
        }
        // What isn't faded, the underlined tab that is open, is in the foreground.
        .foregroundStyle(Color.themeForeground)
        .overlay(alignment: .trailing) {
            if !store.selectedChat {
                ActionButton(icon: .x, help: store.shortcuts.help("Close", "rightPanel.close"), size: .inset, symbolSize: ControlSize.inset.smallSymbol) { panel.close(tab) }
                    .environment(\.row, active ? .controlLit : .control)
                    .padding(.trailing, Self.closeMargin + Self.margin)
                    .opacity(hovering || active ? 1 : 0)
            }
        }
        .padding(.vertical, -reach)
        .onHover { hovering = $0 }
        .tooltip(tab.path ?? store.title(of: tab))
    }

    /// A side chat whose turn ended since it was shown says so, as its thread would. Any other
    /// icon is in the tab's colour, muted while the tab isn't shown.
    @ViewBuilder private var icon: some View {
        if store.isUnread(tab) {
            Image(tab.symbol, size: iconSize)
                .foregroundStyle(Color.themeSuccess)
        } else {
            Image(tab.symbol, size: iconSize)
        }
    }

    /// Beside its title as large as the title's words; alone as large as a toolbar button's.
    private var iconSize: IconSize {
        shape == .icon ? ControlSize.regular.wordlessSymbol : .sm
    }

    static func menu(_ tab: PanelTab, in panel: RightPanel) -> [ReorderMenuItem] {
        var items = [
            ReorderMenuItem("Close") { panel.close(tab) },
            ReorderMenuItem("Close Others") { panel.closeOthers(tab) },
            ReorderMenuItem("Close All") { panel.closeAll() },
        ]
        if let path = tab.path {
            items.append(ReorderMenuItem("Copy Path", separated: true) { Platform.copy(path) })
        }
        return items
    }
}

/// What a blank tab shows: the tabs there are to open.
private struct PanelLauncher: View {
    /// The space between two rows' lights, which is the rows' own, so that it takes a click.
    private static let gap: CGFloat = 2
    /// The light a dragged row lies on, as its own light does.
    private static let light = ReorderLight(inset: EdgeInsets(top: gap / 2, leading: 0, bottom: gap / 2, trailing: 0))
    private static let top: CGFloat = 20
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    @State private var reorder = Reorder(.vertical)
    @State private var height: CGFloat = 0
    /// It has the keyboard, as ⌘T gives it, so a row's letter opens the row.
    @FocusState private var focused: Bool
    @Environment(\.panelInView) private var inView

    /// A row: what it opens, and why it can't when it can't.
    private struct Entry {
        let symbol: Symbol
        let title: String
        var count = 0
        let reason: String?
        let open: () -> Void
    }

    var body: some View {
        let shown = store.rightPanel.launcher.filter(offered)
        let ids = shown.map(\.id)
        ScrollView {
            VStack(spacing: 12) {
                Text("Open")
                    .font(.ui(.sm, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                VStack(spacing: 0) {
                    ForEach(reorder.arranged(shown, by: \.id)) { tab in
                        row(tab)
                            .reorderable(tab.id, in: reorder)
                    }
                }
                .reorderSpace(reorder, ids: ids, light: Self.light) { id, index in
                    guard let tab = shown.first(where: { $0.id == id }) else { return }
                    store.rightPanel.moveLauncherRow(tab, to: index, among: shown)
                } copy: { id in
                    if let tab = shown.first(where: { $0.id == id }) {
                        row(tab)
                    }
                }
                .frame(width: 250)
            }
            .padding(.top, Self.top)
            .padding(.bottom, panelEndRoom)
            .frame(maxWidth: .infinity, minHeight: height)
        }
        .scrollBounceBehavior(.basedOnSize)
        .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onKeyPress(phases: .down) { press in
            guard focused else { return .ignored }
            if press.key == .escape {
                store.focusComposerBesidePanel()
                return .handled
            }
            guard press.modifiers.isEmpty, let letter = press.characters.lowercased().first,
                let tab = shown.first(where: { $0.launcherKey == letter }), let entry = entry(tab), entry.reason == nil
            else { return .ignored }
            entry.open()
            // A side chat and a terminal take the keyboard for themselves.
            if tab != .newSideChat, tab != .newTerminal { store.focusComposerBesidePanel() }
            return .handled
        }
        .onChange(of: store.rightPanel.launcherFocus, initial: true) {
            guard store.rightPanel.takeLauncherFocus(), store.shortcuts.shown else { return }
            focused = true
        }
        // A launcher that goes out of sight with the keyboard, as the panel hides or its tab
        // closes, gives it back to the composer.
        .onChange(of: inView) {
            guard !inView, focused else { return }
            store.focusComposer()
        }
        .onDisappear {
            guard focused else { return }
            store.focusComposerBesidePanel()
        }
        .task(id: target.serverID) {
            store.linear.read(target.serverID)
            store.ricrac.read(target.serverID)
        }
    }

    private func offered(_ tab: PanelTab) -> Bool {
        switch tab {
        case .pullRequests: store.pullRequestsExtended
        case .newSideChat: store.startsSideChats
        case .screen: store.showsScreen
        case .newTerminal: store.server(target.serverID)?.terminals == true
        default: tab.integration.map { store.isOn($0) } ?? true
        }
    }

    private func entry(_ tab: PanelTab) -> Entry? {
        let panel = store.rightPanel
        switch tab {
        case .agents:
            return Entry(symbol: .bot, title: "Agents", count: store.agents.filter(\.working).count, reason: nil) { panel.open(.agents) }
        case .files:
            return Entry(symbol: .folder, title: "Files", reason: store.folderUnavailable) { panel.open(.files) }
        case .diff:
            let reason = store.folderUnavailable ?? (target.repository ? nil : "Available in git repositories.")
            return Entry(symbol: .diff, title: "Diff", reason: reason) { panel.showDiff() }
        case .pullRequest:
            return Entry(symbol: .gitPullRequest, title: "Pull Request", reason: store.pullRequestsUnavailable) { panel.open(.pullRequest) }
        case .pullRequests:
            return Entry(symbol: .list, title: "All Pull Requests", reason: store.pullRequestsUnavailable) { panel.open(.pullRequests) }
        case .actions:
            return Entry(symbol: .circlePlay, title: "Actions", reason: store.actionsUnavailable) { panel.open(.actions) }
        case .linear:
            return Entry(symbol: .linear, title: store.linearConnected ? "Linear" : "Connect Linear", reason: store.linearUnavailable) {
                panel.open(.linear)
            }
        case .ricrac:
            return Entry(symbol: .ricrac, title: store.ricracConnected ? "Ricrac" : "Connect Ricrac", reason: store.ricracUnavailable) {
                panel.open(.ricrac)
            }
        case .media:
            return Entry(symbol: .images, title: "Media", reason: nil) { panel.open(.media) }
        case .highlights:
            return Entry(symbol: .highlighter, title: "Highlights", reason: nil) { panel.open(.highlights) }
        case .screen:
            let connected = store.server(target.serverID)?.state == .connected
            return Entry(symbol: .monitor, title: "Screen", reason: connected ? nil : "Your server isn't connected.") { panel.open(.screen) }
        case .newTerminal:
            return Entry(symbol: .squareTerminal, title: "Terminal", reason: store.terminalUnavailable) { store.terminals.open(in: panel) }
        case .newSideChat:
            let working = store.selectedThread.map { store.sideChats(of: $0.id).count(where: \.running) } ?? 0
            return Entry(symbol: .messagesSquare, title: "Side Chat", count: working, reason: nil) { store.startSideChat() }
        default:
            return nil
        }
    }

    /// A tab to open, with how many of its things work, in the working colour, when any do, and
    /// the letter that opens it.
    @ViewBuilder
    private func row(_ tab: PanelTab) -> some View {
        if let entry = entry(tab) {
            Button {
                guard !reorder.isMoving else { return }
                entry.open()
            } label: {
                HStack(spacing: 10) {
                    Image(entry.symbol, size: .md)
                    Group {
                        if entry.count > 0 {
                            Text("\(entry.title) ") + Text("·").foregroundStyle(Color.themeMutedForeground)
                                + Text(" \(entry.count)").foregroundStyle(Color.themeProcess)
                        } else {
                            Text(entry.title)
                        }
                    }
                    .font(.ui(.sm))
                    Spacer()
                    if let key = tab.launcherKey, store.shortcuts.shown {
                        KeyCaps([String(key).uppercased()])
                            .foregroundStyle(Color.themeMutedForeground)
                            .opacity(.disabled, when: !focused)
                    }
                }
                .foregroundStyle(Color.themeForeground)
                .padding(.horizontal, 10)
                .frame(height: max(ControlSize.regular.height, Platform.minimumPress) + Self.gap)
            }
            .buttonStyle(.highlight(inset: EdgeInsets(top: Self.gap / 2, leading: 0, bottom: Self.gap / 2, trailing: 0)))
            // Named by what it opens: its key is the keyboard's, not part of its name.
            .accessibilityLabel(entry.title)
            .accessibilityValue(entry.count > 0 ? "\(entry.count)" : "")
            .disabled(entry.reason != nil)
            .opacity(.disabled, when: entry.reason != nil)
            .tooltip(entry.reason ?? "")
        }
    }
}

extension EnvironmentValues {
    /// Whether the panel can be seen. The Mac keeps a hidden one, which doesn't ask its server.
    @Entry var panelInView = true
}

extension View {
    /// Asks the server when `id` changes and when the panel comes back into view, never while
    /// it is out of sight.
    func panelTask<ID: Equatable>(id: ID, _ ask: @escaping @MainActor () async -> Void) -> some View {
        modifier(PanelTask(id: id, ask: ask))
    }
}

private struct PanelTask<ID: Equatable>: ViewModifier {
    struct Trigger: Equatable {
        let id: ID
        let inView: Bool
    }

    @Environment(\.panelInView) private var inView
    let id: ID
    let ask: @MainActor () async -> Void

    func body(content: Content) -> some View {
        content.task(id: Trigger(id: id, inView: inView)) {
            guard inView else { return }
            await ask()
        }
    }
}

/// What makes a tab ask its server again: another folder, a turn that ended there, or the
/// button that asks.
struct PanelTrigger: Equatable {
    let target: PanelTarget
    var scope: DiffScope?
    var path: String?
    let version: Int
    let asked: Int
}

/// The changes in the thread's folder: what isn't committed, what the branch adds, or what one
/// turn did.
struct DiffSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    @State private var asked = 0
    @State private var commenting: CommentedLine?
    @State private var find = CodeFind()

    /// The pull request the diff shows, when it shows one or one of its commits, as far as it
    /// has been read.
    private func page(for scope: DiffScope) -> PullRequestPage? {
        let page = store.rightPanel.pullRequest.value
        switch scope {
        case .pullRequest(let number): return page?.number == number ? page : nil
        case .commit(let sha): return page?.activity.contains { $0.commits.contains { $0.sha == sha } } == true ? page : nil
        default: return nil
        }
    }

    var body: some View {
        let panel = store.rightPanel
        let scope = panel.scope(for: target)
        VStack(spacing: 0) {
            PanelBar(leadsWithButton: true) {
                scopeMenu(scope)
                if let document = panel.diff.value, document.added + document.removed > 0 {
                    Text(AttributedString(LineCountText.text(added: document.added, removed: document.removed)))
                        .padding(.leading, 4)
                }
                if case .pullRequest = scope, let page = page(for: scope), store.pullRequestsExtended, !page.viewed.isEmpty {
                    let viewed = page.viewed.values.filter { $0 }.count
                    Text("\(viewed) of \(page.viewed.count) viewed")
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .padding(.leading, 6)
                        .tooltip(page.canReviewLines ? "Click a line's number to comment on it" : "")
                }
                Spacer(minLength: 4)
                HStack(spacing: 0) {
                    if let document = panel.diff.value, !document.files.isEmpty {
                        ActionButton(icon: .search, help: store.shortcuts.help("Search in changes", "find.open"), margin: .beside(trailing: panelBarGap)) {
                            find.open()
                        }
                    }
                    if let document = panel.diff.value, document.files.count > 1 {
                        let allClosed = panel.collapsed.count >= document.files.count
                        ActionButton(
                            icon: allClosed ? .unfoldVertical : .foldVertical, help: allClosed ? "Open every file" : "Close every file",
                            margin: .beside(trailing: panelBarGap)
                        ) {
                            panel.setAllCollapsed(!allClosed)
                        }
                    }
                    ActionButton(icon: .rotateCw, help: "Read the changes again", pending: panel.reading.contains(.diff)) { asked += 1 }
                }
            }
            if !target.repository {
                NoRepositoryMessage(projectID: target.projectID)
            } else if target.awaitsWorktree {
                PanelMessage(text: "Nothing has changed.")
            } else {
                changes(panel.diff, scope: scope)
            }
        }
        .panelTask(id: PanelTrigger(target: target, scope: scope, version: store.workspaceVersion, asked: asked)) {
            guard target.repository, !target.awaitsWorktree else { return }
            // A pull request's diff shows which files were viewed and where its conversations are.
            if case .pullRequest(let number) = scope, store.pullRequestsExtended, panel.pullRequest.value?.number != number {
                panel.loadPullRequest(of: target, number: number)
            }
            panel.loadDiff(of: target, scope: scope)
        }
        .modal(item: $commenting) { line in
            if let page = page(for: scope) {
                LineCommentSheet(target: target, page: page, commented: line)
            }
        }
    }

    /// What the diff shows of the pull request besides its lines.
    private func marks(_ document: CodeDocument, scope: DiffScope) -> CodeMarks {
        guard case .pullRequest(let number) = scope, store.pullRequestsExtended, let page = page(for: scope) else { return CodeMarks() }
        var marks = CodeMarks(viewable: true, viewed: Set(page.viewed.filter(\.value).keys), commentable: page.canReviewLines)
        let pending = store.rightPanel.pendingComments[number] ?? []
        let places = page.threads.compactMap { thread in thread.line.map { (thread.path, $0, thread.side) } }
            + pending.map { ($0.path, $0.line, $0.side) }
        for (path, line, side) in places {
            guard let file = document.files.first(where: { $0.path == path }) else { continue }
            let index = (0..<file.lines.count).first { index in
                let removed = file.kind(index) == .removed
                return side == "left" ? removed && Int(file.old[index]) == line : !removed && Int(file.new[index]) == line
            }
            if let index { marks.marked[path, default: []].insert(index) }
        }
        return marks
    }

    @ViewBuilder
    private func changes(_ diff: Loaded<CodeDocument>, scope: DiffScope) -> some View {
        let panel = store.rightPanel
        switch diff {
        case .loading:
            PanelLoading()
        case .failed(let message):
            PanelMessage(text: message, failed: true)
        case .ready(let document) where document.files.isEmpty:
            PanelMessage(text: scope == .uncommitted ? "Everything is committed." : "Nothing has changed.")
        case .ready(let document):
            if document.truncated {
                PanelNote(text: "These changes are too long to show in full. This is their start.")
            }
            let marks = marks(document, scope: scope)
            CodePane(
                document: document, collapsed: panel.collapsed, reveal: panel.reveal, marks: marks, find: find,
                onToggle: { panel.toggleCollapsed($0) }, onOpenFile: { panel.open(.file($0)) },
                onViewed: { path in
                    guard case .pullRequest(let number) = scope else { return }
                    panel.setViewed(path, !marks.viewed.contains(path), on: target, number: number)
                },
                onComment: { place in comment(on: place, in: document) },
                onMedia: { panel.loadMedia(of: $0, in: target) }, onOpenMedia: { panel.viewMedia(of: $0) })
        }
    }

    private func comment(on place: CodeSheet.Place, in document: CodeDocument) {
        guard place.file < document.files.count else { return }
        let file = document.files[place.file]
        guard place.line < file.lines.count else { return }
        let removed = file.kind(place.line) == .removed
        let line = Int(removed ? file.old[place.line] : file.new[place.line])
        guard line > 0 else { return }
        commenting = CommentedLine(path: file.path, line: line, side: removed ? "left" : "right", code: file.lines[place.line])
    }

    private func scopeMenu(_ scope: DiffScope) -> some View {
        let panel = store.rightPanel
        return ActionMenu(title(of: scope)) {
            Toggle("Uncommitted Changes", isOn: chosen(.uncommitted, scope))
            Toggle("Branch Changes", isOn: chosen(.branch, scope))
            if let number = pullRequestNumber(scope), store.pullRequestsUnavailable == nil {
                Toggle("Pull Request #\(number)", isOn: chosen(.pullRequest(number), scope))
                if let page = store.rightPanel.pullRequest.value, page.number == number {
                    let commits = page.activity.flatMap(\.commits).filter { !$0.sha.isEmpty }
                    if commits.count > 1 || scope == .commit(commits.first?.sha ?? "") {
                        Menu("Its Commits") {
                            ForEach(commits) { commit in
                                Toggle("\(commit.oid)  \(commit.headline)", isOn: chosen(.commit(commit.sha), scope))
                            }
                        }
                    }
                }
            }
            if !panel.turns.isEmpty {
                Divider()
                ForEach(panel.turns.reversed()) { turn in
                    Toggle(label(of: turn), isOn: chosen(.turn(turn.id), scope))
                }
            }
        }
    }

    private func chosen(_ option: DiffScope, _ scope: DiffScope) -> Binding<Bool> {
        Binding { option == scope } set: { _ in store.rightPanel.choose(option) }
    }

    private func title(of scope: DiffScope) -> String {
        switch scope {
        case .uncommitted: return "Uncommitted"
        case .branch: return "Branch"
        case .pullRequest(let number): return "PR #\(number)"
        case .commit(let sha): return "Commit \(sha.prefix(7))"
        case .turn(let id): return store.rightPanel.name(ofTurn: id)
        }
    }

    /// The pull request the scope menu offers: the thread's, or the one the panel shows.
    private func pullRequestNumber(_ scope: DiffScope) -> Int? {
        if case .pullRequest(let number) = scope { return number }
        return target.pullRequest ?? store.rightPanel.pullRequest.value?.number
    }

    private func label(of turn: TurnChange) -> String {
        let name = store.rightPanel.name(ofTurn: turn.id)
        return "\(name) · \(turn.files == 1 ? "1 file" : "\(turn.files) files")"
    }
}

/// The folder the thread works in: its files under their folders, to open one in a tab.
struct FilesSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    @State private var asked = 0

    var body: some View {
        let panel = store.rightPanel
        VStack(spacing: 0) {
            PanelBar {
                Image(.folder, size: .sm)
                    .foregroundStyle(Color.themeMutedForeground)
                Text(target.name)
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .padding(.leading, 3)
                Spacer(minLength: 4)
                ActionButton(icon: .rotateCw, help: "Read the folder again", pending: panel.reading.contains(.files)) { asked += 1 }
            }
            if let error = panel.filesError {
                PanelMessage(text: error, failed: true)
            } else if let top = panel.listings[""] {
                if top.isEmpty {
                    PanelMessage(text: "This folder is empty.")
                } else {
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(panel.nodes) { node in
                                FileRow(node: node)
                            }
                        }
                        .padding(.top, 6)
                        .padding(.bottom, panelEndRoom)
                    }
                }
            } else {
                PanelLoading()
            }
        }
        .panelTask(id: PanelTrigger(target: target, version: store.workspaceVersion, asked: asked)) {
            panel.loadFiles(of: target)
        }
    }
}

private struct FileRow: View {
    @Environment(AppStore.self) private var store
    let node: FileNode

    var body: some View {
        let panel = store.rightPanel
        HStack(spacing: 6) {
            Chevron(open: node.open, size: .xs)
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .opacity(node.folder ? 1 : 0)
            Image(node.folder ? .folder : FileSymbol.symbol(for: node.path), size: .sm)
                .foregroundStyle(node.ignored ? Color.themeMutedStrongestForeground : Color.themeMutedForeground)
            Text(node.name)
                .font(.ui(.xs))
                .foregroundStyle(node.ignored ? Color.themeMutedStrongestForeground : Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 0)
        }
        .padding(.leading, 12 + CGFloat(node.depth) * 14)
        .padding(.trailing, 10)
        .frame(height: pressable(26))
        .button(.highlight(radius: Radius.sm, inset: EdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6))) {
            if node.folder { panel.toggleFolder(node.path) } else { panel.open(.file(node.path)) }
        }
        .contextMenu {
            Button("Copy Path") { Platform.copy(node.path) }
        }
    }
}

/// One file of the folder the thread works in.
struct FileSurface: View {
    @Environment(AppStore.self) private var store
    @Environment(\.panelInView) private var inView
    let target: PanelTarget
    let path: String
    /// In a chat, the button that leaves the file, and whose home folder it is in a group chat.
    var back: PanelBack?
    @State private var asked = 0
    @State private var find = CodeFind()

    var body: some View {
        let panel = store.rightPanel
        VStack(spacing: 0) {
            PanelBar(leadsWithButton: back != nil) {
                if let back { back.button }
                (Text(back?.owner.map { "\($0) / " } ?? "").foregroundStyle(Color.themeMutedForeground) + Text(folder).foregroundStyle(Color.themeMutedForeground)
                    + Text(CoreBridge.pathName(path)).foregroundStyle(Color.themeForeground))
                    .font(.ui(.xs, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.head)
                Spacer(minLength: 4)
                HStack(spacing: 0) {
                    if case .ready(.text(let document, _)) = panel.contents[.file(path)], document.files.first?.lines.isEmpty == false {
                        ActionButton(icon: .search, help: store.shortcuts.help("Search in file", "find.open"), margin: .beside(trailing: panelBarGap)) {
                            find.open()
                        }
                    }
                    CopyButton(help: "Copy the path", margin: .beside(trailing: panelBarGap)) { Platform.copy(path) }
                    ActionButton(icon: .rotateCw, help: "Read the file again", pending: panel.reading.contains(.file(path))) { asked += 1 }
                }
            }
            switch panel.contents[.file(path)] {
            case nil, .loading:
                PanelLoading()
            case .failed(let message):
                PanelMessage(text: message, failed: true)
            case .ready(.text(let document, let truncated)):
                if truncated {
                    PanelNote(text: "This file is too long to show in full. This is its start.")
                }
                if document.files.first?.lines.isEmpty == true {
                    PanelMessage(text: "This file is empty.")
                } else {
                    CodePane(document: document, lines: panel.fileLines.flatMap { $0.path == path ? $0.lines : nil }, find: find)
                }
            case .ready(.image(let image)):
                ZoomableImage(image: image, size: image.size, margin: CGSize(width: 16, height: 16), keys: store.viewing == nil && inView)
            case .ready(.video(let file)):
                FileVideo(file: file)
            case .ready(.binary(let size)):
                PanelMessage(text: "This file can't be shown here. It is \(ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file)).")
            }
        }
        .panelTask(id: PanelTrigger(target: target, path: path, version: store.workspaceVersion, asked: asked)) {
            panel.loadFile(path, of: target)
        }
    }

    private var folder: String {
        CoreBridge.pathFolder(path)
    }
}

/// A video of the folder, which plays where it is.
private struct FileVideo: View {
    let file: URL
    @State private var player: AVPlayer?

    var body: some View {
        VideoPlayer(player: player)
            .padding(16)
            .task(id: file) { player = AVPlayer(url: file) }
            .onDisappear { player?.pause() }
    }
}

/// What one turn changed in one file.
struct ChangeSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    let turn: String
    let path: String
    /// In a chat, the button that leaves the change. A chat has no diff to show the whole turn in.
    var back: PanelBack?
    @State private var closed = false
    @State private var find = CodeFind()

    var body: some View {
        let panel = store.rightPanel
        VStack(spacing: 0) {
            PanelBar(leadsWithButton: back != nil) {
                if let back { back.button }
                Text(panel.name(ofTurn: turn))
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 4)
                HStack(spacing: 0) {
                    if case .ready(.text) = panel.contents[.change(turn: turn, path: path)] {
                        ActionButton(icon: .search, help: store.shortcuts.help("Search in changes", "find.open"), margin: .beside(trailing: panelBarGap)) {
                            find.open()
                        }
                    }
                    if back == nil {
                        ActionButton(icon: .diff, help: "Show everything this turn changed") {
                            panel.showDiff(.turn(turn), revealing: path)
                        }
                    }
                }
            }
            switch panel.contents[.change(turn: turn, path: path)] {
            case nil, .loading:
                PanelLoading()
            case .failed(let message):
                PanelMessage(text: message, failed: true)
            case .ready(.text(let document, let truncated)) where !document.files.isEmpty:
                if truncated {
                    PanelNote(text: "The turn's changes are too long to show in full, so this file's may be cut short.")
                }
                CodePane(
                    document: document, collapsed: closed ? [path] : [], find: find,
                    onToggle: { _ in closed.toggle() }, onOpenFile: { panel.open(.file($0)) },
                    onMedia: { panel.loadMedia(of: $0, in: target) }, onOpenMedia: { panel.viewMedia(of: $0) })
            case .ready:
                PanelMessage(text: "The turn's changes to this file can't be shown.")
            }
        }
        .panelTask(id: target) {
            panel.loadChange(turn: turn, path: path, of: target)
        }
    }
}

/// A file or a change a chat shows in place of its Files tab, or a group chat's Members tab.
private struct ChatDetailSurface: View {
    @Environment(AppStore.self) private var store
    let detail: PanelDetail

    var body: some View {
        if let reason = store.panelUnavailable {
            PanelMessage(text: reason)
        } else if let target = store.detailTarget(detail) {
            let back = PanelBack(home: store.rightPanel.detailHome, owner: store.selectedGroup != nil ? target.name : nil) { store.rightPanel.showFiles() }
            switch detail.tab {
            case .file(let path): FileSurface(target: target, path: path, back: back).id(target.key + path)
            case .change(let turn, let path): ChangeSurface(target: target, turn: turn, path: path, back: back).id(target.key + detail.tab.id + turn)
            default: PanelMessage(text: "This can't be shown here.")
            }
        } else {
            PanelMessage(text: "This bot is no longer on your server.")
        }
    }
}

/// The button that leaves a chat's file or change for the tab it is shown in.
struct PanelBack {
    let home: PanelTab
    /// The member of a group chat whose home folder it is in.
    let owner: String?
    let action: () -> Void

    var button: some View {
        ActionButton(icon: .arrowLeft, help: help, action: action)
    }

    private var help: String {
        "Back to the \(home.title.lowercased())"
    }
}
