import SwiftUI

/// A strip against the composer's top or bottom, on the composer's surface: rounded on
/// its outer corners and open where it meets the composer. It stands in from the composer's
/// sides by the composer's corner radius, so it meets the composer's straight edge. Under the
/// skill menu, whose corners are the rounded ones, it is square.
struct ComposerStrip: ViewModifier {
    @Environment(\.underSkillMenu) private var underSkillMenu

    enum Edge {
        case top, bottom
    }

    static let radius = Radius.lg
    /// The room between a control and the strip's visible edges.
    static let inset: CGFloat = 3
    static let height = ControlSize.regular.height + inset * 2
    /// What is drawn between two controls side by side. Each takes its half to click.
    static let gap: CGFloat = 8
    /// The room around a control in a strip, which is the control's to click. One that ends the
    /// strip stands as far from its side as from its top and bottom.
    static let margin = EdgeInsets(top: inset, leading: gap / 2, bottom: inset, trailing: inset)
    /// The same for a control that starts the strip.
    static let firstMargin = EdgeInsets(top: inset, leading: inset, bottom: inset, trailing: gap / 2)
    /// The same for a control between two others.
    static let middleMargin = EdgeInsets(top: inset, leading: gap / 2, bottom: inset, trailing: gap / 2)
    /// Ghost buttons side by side stand nearer: they only show where they are under the pointer.
    static let ghostGap: CGFloat = 4
    static let ghostMargin = EdgeInsets(top: inset, leading: ghostGap / 2, bottom: inset, trailing: inset)
    static let ghostMiddleMargin = EdgeInsets(top: inset, leading: ghostGap / 2, bottom: inset, trailing: ghostGap / 2)

    let edge: Edge
    /// Nil for a strip that is as tall as what is in it.
    var height: CGFloat? = Self.height

    func body(content: Content) -> some View {
        let hidden: SwiftUI.Edge.Set = edge == .top ? .bottom : .top
        content
            .padding(hidden, Self.overlap)
            .frame(height: height.map { $0 + Self.overlap })
            .composerSurface(in: StripShape(edge: edge, radius: underSkillMenu ? 0 : Self.radius))
            .padding(.horizontal, ComposerView.radius)
            .padding(hidden, -Self.overlap)
    }

    /// How far the strip's open edge goes under the composer, which covers its outline there.
    static let overlap: CGFloat = 1
}

extension EnvironmentValues {
    @Entry var underSkillMenu = false
}

/// The strip's outline, rounded on the two outer corners.
struct StripShape: Shape {
    let edge: ComposerStrip.Edge
    var radius = ComposerStrip.radius

    func path(in rect: CGRect) -> Path {
        var path = Path()
        switch edge {
        case .top:
            path.move(to: CGPoint(x: rect.minX, y: rect.maxY))
            path.addLine(to: CGPoint(x: rect.minX, y: rect.minY + radius))
            path.addArc(center: CGPoint(x: rect.minX + radius, y: rect.minY + radius), radius: radius, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
            path.addLine(to: CGPoint(x: rect.maxX - radius, y: rect.minY))
            path.addArc(center: CGPoint(x: rect.maxX - radius, y: rect.minY + radius), radius: radius, startAngle: .degrees(270), endAngle: .degrees(360), clockwise: false)
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        case .bottom:
            path.move(to: CGPoint(x: rect.minX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY - radius))
            path.addArc(center: CGPoint(x: rect.minX + radius, y: rect.maxY - radius), radius: radius, startAngle: .degrees(180), endAngle: .degrees(90), clockwise: true)
            path.addLine(to: CGPoint(x: rect.maxX - radius, y: rect.maxY))
            path.addArc(center: CGPoint(x: rect.maxX - radius, y: rect.maxY - radius), radius: radius, startAngle: .degrees(90), endAngle: .degrees(0), clockwise: true)
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        }
        path.closeSubpath()
        return path
    }
}

#if os(macOS)
/// Where the composer's thread works: the server, the folder or a worktree of its own, and the
/// branch checked out there, which opens the picker to switch. A thread that starts in a new
/// worktree picks the branch it starts from there instead. When it is too narrow for all of it,
/// the workspace is only its icon. On iOS the thread's settings say it.
struct ContextStrip: View {
    @Environment(AppStore.self) private var store
    let project: Project
    let server: Server?
    @State private var serverOpen = false
    @State private var workspaceOpen = false

    var body: some View {
        ViewThatFits(in: .horizontal) {
            parts(workspaceLabel: true)
            parts(workspaceLabel: false)
        }
        .modifier(ComposerStrip(edge: .bottom))
    }

    private func parts(workspaceLabel: Bool) -> some View {
        HStack(spacing: 0) {
            if let server {
                serverPart(server)
                ComposerDivider()
            }
            label(project.name, icon: .picture(AnyView(ProjectIcon(project: project))))
                .padding(server == nil ? ComposerStrip.firstMargin : ComposerStrip.middleMargin)
                .tooltip(project.path)
            Spacer(minLength: 8)
            workspace(labeled: workspaceLabel)
            if hasWorkspace, branch != nil {
                ComposerDivider()
            }
            branchPart
        }
    }

    /// The server, which a draft whose project is on more than one moves to another from.
    @ViewBuilder private func serverPart(_ server: Server) -> some View {
        let copies = store.draftProjectCopies
        let symbol = AnyView(ServerSymbol(server: server, size: ControlSize.regular.symbol))
        if copies.isEmpty {
            label(server.shortName, icon: .picture(symbol))
                .padding(ComposerStrip.firstMargin)
                .tooltip("On \(server.shortName)")
        } else {
            ActionButton(
                server.shortName, picture: symbol, help: store.shortcuts.help("The server the thread starts on", "composer.server"),
                variant: .ghost, opens: true, open: serverOpen, margin: ComposerStrip.firstMargin
            ) { serverOpen.toggle() }
            .dropdown(serverOpen, inset: ComposerStrip.firstMargin, close: { serverOpen = false }) {
                ChoiceDropdown(
                    title: "Server",
                    choices: copies.map { copy in
                        let server = store.server(copy.serverID)
                        return DropdownChoice(
                            id: copy.id, title: server?.shortName ?? "",
                            icon: server.map { .picture(AnyView(ServerSymbol(server: $0, size: DropdownList.symbol))) },
                            chosen: store.selectedDraft?.projectID == copy.id
                        ) { store.setNewThreadProject(copy.id) }
                    },
                    close: { serverOpen = false }
                )
                .environment(store)
            }
            .shortcutTarget("composer.server")
        }
    }

    private var branch: String? {
        store.draftUsesWorktree ? store.draftBase : project.branch
    }

    private var hasWorkspace: Bool {
        project.worktree != nil
            || (store.selectedThread != nil && project.branch != nil)
            || (store.selectedThread == nil && store.canUseWorktrees(of: project))
            || (store.selectedThread == nil && project.git?.hasCommit == false)
    }

    @ViewBuilder private var branchPart: some View {
        let startsInWorktree = store.draftUsesWorktree
        if let branch {
            if project.worktree != nil {
                branchLabel(branch)
                    .tooltip("The branch of this thread's worktree")
            } else if store.canSwitchBranches(of: project) {
                ActionButton(
                    startsInWorktree ? "From \(store.draftStart ?? branch)" : branch, icon: .gitBranch,
                    help: store.shortcuts.help(startsInWorktree ? startHelp(base: branch) : "Switch the branch of \(project.name)", "composer.branch"),
                    variant: .ghost, opens: true, open: store.showsBranches, margin: ComposerStrip.margin
                ) {
                    store.showBranches(of: project)
                }
                .truncationMode(.middle)
                .layoutPriority(1)
                .dropdown(store.showsBranches, inset: ComposerStrip.margin, trailing: true, close: { store.showsBranches = false }) {
                    BranchPicker(project: project, base: startsInWorktree ? branch : nil)
                        .dropdownCard()
                        .environment(store)
                }
            } else {
                branchLabel(branch)
                    .tooltip(server?.known == true ? "Update \(server?.shortName ?? "your server") to switch branches from here" : "The branch checked out there")
            }
        }
    }

    private func startHelp(base: String) -> String {
        guard let start = store.draftStart, start != base else { return "The branch the worktree's branch starts from" }
        return "The worktree starts from \(start), which has commits \(base) doesn't have here yet"
    }

    /// Where a new thread starts, to choose, and where a thread that has started works.
    @ViewBuilder private func workspace(labeled: Bool) -> some View {
        if let worktree = project.worktree {
            working(in: labeled ? "Worktree" : nil, symbol: .folderGit2)
                .tooltip(worktree.path)
        } else if store.selectedThread != nil, project.branch != nil {
            working(in: labeled ? "Local checkout" : nil, symbol: .folder)
                .tooltip("The thread works in the project's folder")
        } else if store.selectedThread == nil, store.canUseWorktrees(of: project) {
            let inWorktree = store.draftUsesWorktree
            let title = inWorktree ? "New worktree" : "Current checkout"
            ActionButton(
                labeled ? title : "", icon: inWorktree ? .folderGit2 : .folder,
                help: store.shortcuts.help(
                    inWorktree ? "The thread works in a folder and on a branch of its own" : "The thread works in the project's folder", "composer.workspace"
                ),
                variant: .ghost, opens: true, open: workspaceOpen, margin: ComposerStrip.middleMargin
            ) { workspaceOpen.toggle() }
            .dropdown(workspaceOpen, inset: ComposerStrip.middleMargin, trailing: true, close: { workspaceOpen = false }) {
                ChoiceDropdown(
                    title: "Workspace",
                    choices: [
                        DropdownChoice(
                            id: "checkout", title: "Current checkout", detail: "In the project's folder", icon: .symbol(.folder), chosen: !inWorktree
                        ) { store.setDraftWorktree(false) },
                        DropdownChoice(
                            id: "worktree", title: "New worktree", detail: "In a folder and on a branch of its own", icon: .symbol(.folderGit2),
                            chosen: inWorktree
                        ) { store.setDraftWorktree(true) },
                    ],
                    close: { workspaceOpen = false }
                )
            }
            .shortcutTarget("composer.workspace")
        } else if store.selectedThread == nil, let branch = project.branch, project.git?.hasCommit == false {
            working(in: labeled ? "Current checkout" : nil, symbol: .folder)
                .tooltip("A worktree can start once \(branch) has a commit")
        }
    }

    private func working(in title: String?, symbol: Symbol) -> some View {
        label(title, icon: .symbol(symbol))
            .padding(ComposerStrip.middleMargin)
    }

    /// What can't be changed here, set as the controls beside it are.
    private func label(_ title: String?, icon: ControlIcon) -> some View {
        ControlLabel(title: title, icon: icon, size: .regular)
            .truncationMode(.middle)
            .foregroundStyle(Color.themeMutedForeground)
    }

    /// A branch that can't be switched from here, set as the button that switches one is.
    private func branchLabel(_ branch: String) -> some View {
        label(branch, icon: .symbol(.gitBranch))
            .padding(ComposerStrip.margin)
    }
}
#endif

#if os(macOS)
/// Where a bot works, under its composer: its server and its home folder.
struct BotContextStrip: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var folderOpen = false

    var body: some View {
        let server = store.server(bot.serverID)
        HStack(spacing: 0) {
            if let server {
                label(server.shortName, icon: .picture(AnyView(ServerSymbol(server: server, size: ControlSize.regular.symbol))))
                    .padding(ComposerStrip.firstMargin)
                    .tooltip("On \(server.shortName)")
                ComposerDivider()
            }
            folder(home: server?.home ?? "", margin: server == nil ? ComposerStrip.firstMargin : ComposerStrip.middleMargin)
            Spacer(minLength: 8)
        }
        .modifier(ComposerStrip(edge: .bottom))
    }

    /// Its home folder by a short name, with the path in its menu.
    private func folder(home: String, margin: EdgeInsets) -> some View {
        let title = bot.home == home ? "Home" : "\(bot.name)'s folder"
        return ActionButton(title, icon: .folder, help: "\(bot.name)'s home folder", variant: .ghost, opens: true, open: folderOpen, margin: margin) {
            folderOpen.toggle()
        }
        .dropdown(folderOpen, inset: margin, close: { folderOpen = false }) {
            ChoiceDropdown(
                title: title,
                choices: [
                    DropdownChoice(id: "memory", title: "Open Memory", detail: "MEMORY.md in its folder", icon: .symbol(.brain)) {
                        store.rightPanel.open(.memory)
                    },
                    DropdownChoice(
                        id: "copy", title: "Copy Path", detail: ThreadFolderLabel.shortened(bot.home, home: home), icon: .symbol(.copy)
                    ) { Platform.copy(bot.home) },
                ],
                close: { folderOpen = false }
            )
        }
    }

    private func label(_ title: String, icon: ControlIcon) -> some View {
        ControlLabel(title: title, icon: icon, size: .regular)
            .truncationMode(.middle)
            .foregroundStyle(Color.themeMutedForeground)
    }
}
#endif

/// The line between the parts of the composer's rows. It takes no room and no clicks, so the
/// controls on either side of it reach its middle.
struct ComposerDivider: View {
    var body: some View {
        Color.clear
            .frame(width: 0, height: 14)
            .overlay {
                Rectangle()
                    .fill(Color.themeBorderComposerStronger)
                    .frame(width: 1)
            }
            .allowsHitTesting(false)
    }
}

/// How full the context window is: a ring drawn as a Lucide circle, 22 wide with its stroke in a
/// square of 24. An arc in `color` runs from the top round clockwise, and the rest of the ring is
/// an arc a step quieter than the dots beside it, apart from it by `gap` at both ends.
struct ContextRing: View {
    private static let gap: CGFloat = 1

    let usedPercent: Double
    let color: Color
    let size: IconSize

    var body: some View {
        let side = PlatformImage.symbolSide(size)
        let line = side / 12
        let inset = side / 24 + line / 2
        let used = min(max(usedPercent, 0), 100) / 100
        let half = (Self.gap + line) / 2 / (.pi * (side - inset * 2))
        ZStack {
            if used <= 0 {
                arc(0, 1, Color.themeMutedStrongestPlusForeground, line)
            } else if used >= 1 {
                arc(0, 1, color, line)
            } else {
                arc(half, used - half, color, line)
                arc(used + half, 1 - half, Color.themeMutedStrongestPlusForeground, line)
            }
        }
        .padding(inset)
        .frame(width: side, height: side)
    }

    /// The ring from `start` to `end`, as fractions round from the top; a dot where it is too short
    /// to reach past its own gaps.
    private func arc(_ start: Double, _ end: Double, _ color: Color, _ line: CGFloat) -> some View {
        let from = end > start ? start : (start + end) / 2
        return Circle()
            .trim(from: from, to: max(end, from + 0.0001))
            .stroke(color, style: StrokeStyle(lineWidth: line, lineCap: .round))
            .rotationEffect(.degrees(-90))
    }
}

/// The branches of the project's repository, to switch to one or make a new one. What is typed
/// narrows the list, and becomes the name of a branch to make when it matches none. With `base`
/// it picks the branch a new worktree starts from instead, and switches nothing.
struct BranchPicker: View {
    @Environment(AppStore.self) private var store
    let project: Project
    var base: String?
    @State private var query = ""
    @State private var problem: String?
    @State private var navigator = Navigator()
    /// The row the list brings into sight: the one the keys moved to, never one under the pointer.
    @State private var scrollTarget: Int?
    @State private var switching = false
    @FocusState private var searching: Bool

    private static let rowHeight = DropdownList.rowHeight
    private static let listPadding = DropdownList.edges
    private static let maxListHeight: CGFloat = Platform.scale > 1 ? 420 : 300
    private static let placeholderCount = 5

    private enum Choice: Identifiable {
        case branch(Branch)
        case create(String)

        var id: String {
            switch self {
            case .branch(let branch): "branch:\(branch.name)"
            case .create(let name): "create:\(name)"
            }
        }
    }

    private var working: Bool { base == nil && store.isWorking(in: project) }

    private var prompt: String { base == nil ? "Switch or create a branch" : "Start from a branch" }

    private var branches: [Branch]? { try? store.listedBranches?.get() }

    /// The height of all the branches, also while fewer match: a popover that shrinks leaves
    /// the button it opened from.
    private var listHeight: CGFloat {
        let rows = store.listedBranches == nil ? Self.placeholderCount : branches?.count ?? 0
        return min(Self.maxListHeight, CGFloat(rows) * Self.rowHeight + Self.listPadding.top + Self.listPadding.bottom)
    }

    private var listProblem: String? {
        guard case .failure(let error) = store.listedBranches else { return nil }
        return error.message
    }

    private var choices: [Choice] {
        guard let branches else { return [] }
        let needle = query.trimmingCharacters(in: .whitespaces)
        let matching = branches.filter { needle.isEmpty || $0.name.localizedCaseInsensitiveContains(needle) }
        var choices = matching.map(Choice.branch)
        if base == nil, !needle.isEmpty, !branches.contains(where: { $0.name == needle }) {
            choices.append(.create(needle))
        }
        return choices
    }

    private static func items(_ choices: [Choice]) -> [NavItem] {
        choices.map { choice in
            switch choice {
            case .branch(let branch): NavItem(branch.name)
            case .create(let name): NavItem(name)
            }
        }
    }

    var body: some View {
        let choices = self.choices
        let items = Self.items(choices)
        VStack(spacing: 0) {
            #if os(macOS)
            HStack(spacing: DropdownList.gap) {
                Image(.search, size: DropdownList.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                LineField(text: $query, font: DropdownList.lineFont)
                    .placeholder(prompt, shown: query.isEmpty)
                    .font(DropdownList.font)
                    .focused($searching)
                    .onLineNavigate { key, mode in navigate(key, mode: mode, choices: choices) }
            }
            .padding(.horizontal, DropdownList.searchPadding)
            .frame(height: DropdownList.searchHeight)
            ThemeDivider()
            #endif
            list(choices, items: items)
            let note: String? = working ? "An agent is working in this project. Switch when it has finished." : problem
            if let note {
                ThemeDivider()
                Text(note)
                    .font(.ui(.xs))
                    .foregroundStyle(working ? Color.themeMutedForeground : Color.themeDestructive)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
        }
        #if os(macOS)
        .frame(width: 300)
        .environment(\.surface, .popover)
        .onAppear {
            DispatchQueue.main.async { searching = true }
        }
        #else
        // A screen of the thread's settings, where the keyboard only comes when the field is tapped.
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color.themeBackground)
        .environment(\.surface, .background)
        .navigationTitle(base == nil ? "Branch" : "Start From")
        .navigationBarTitleDisplayMode(.inline)
        .bottomSearch(text: $query, prompt: prompt) { choose(choices, at: navigator.highlighted) }
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        #endif
        .onChange(of: query) { navigator.highlightFirst(items) }
        .onChange(of: choices.map(\.id), initial: true) {
            navigator.fit(items)
            guard navigator.highlighted == nil else { return }
            navigator.highlightFirst(items)
        }
    }

    #if os(macOS)
    private func navigate(_ key: NavKey, mode: NavMode, choices: [Choice]) -> Bool {
        switch navigator.key(key, items: Self.items(choices), mode: mode) {
        case .moved: scrollTarget = navigator.highlighted
        case .activate(let index): choose(choices, at: index)
        case .close: store.showsBranches = false
        case .into, .out, .ignored: return false
        }
        return true
    }
    #endif

    @ViewBuilder private func list(_ choices: [Choice], items: [NavItem]) -> some View {
        if store.listedBranches == nil {
            VStack(spacing: 0) {
                ForEach(0..<Self.placeholderCount, id: \.self) { index in
                    BranchPlaceholder(index: index, height: Self.rowHeight)
                }
            }
            .padding(Self.listPadding)
            #if os(macOS)
            .frame(height: listHeight, alignment: .top)
            #endif
        } else if let listProblem {
            Text(listProblem)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeDestructive)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
        } else if choices.isEmpty {
            Text("No branch matches.")
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(Array(choices.enumerated()), id: \.element.id) { index, choice in
                            row(choice, index: index)
                                .dropdownItem(index, navigator: $navigator, items: items) { choose(choices, at: index) }
                                .id(choice.id)
                        }
                    }
                    .padding(Self.listPadding)
                    .padding(.bottom, Platform.scale > 1 ? 24 : 0)
                }
                .fadesHiddenEdges()
                #if os(macOS)
                .frame(height: listHeight)
                #endif
                .onChange(of: scrollTarget) { _, target in
                    guard let target, choices.indices.contains(target) else { return }
                    scrollTarget = nil
                    proxy.scrollTo(choices[target].id)
                }
            }
        }
    }

    private func row(_ choice: Choice, index: Int) -> some View {
        HStack(spacing: DropdownList.gap) {
            switch choice {
            case .branch(let branch):
                let chosen = base.map { $0 == branch.name } ?? branch.current
                Image(.gitBranch, size: DropdownList.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                Text(branch.name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                let tag: String? = base != nil && branch.current ? "current"
                    : branch.isDefault ? "default" : branch.remote ? "remote" : nil
                if let tag {
                    Text(tag)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                Image(.check, size: DropdownList.check)
                    .opacity(chosen ? 1 : 0)
            case .create(let name):
                Image(.plus, size: DropdownList.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                Text("Create branch “\(name)”")
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
            }
        }
        .dropdownRow()
        .frame(maxWidth: .infinity)
        .opacity(.disabled, when: working)
    }

    private func choose(_ choices: [Choice], at index: Int?) {
        guard !switching, !working, let index, choices.indices.contains(index) else { return }
        let (name, create) = switch choices[index] {
        case .branch(let branch): (branch.name, false)
        case .create(let name): (name, true)
        }
        if base != nil {
            store.setDraftBase(name)
            store.showsBranches = false
            return
        }
        if !create, branches?.first(where: { $0.name == name })?.current == true {
            store.showsBranches = false
            return
        }
        switching = true
        problem = nil
        store.switchBranch(of: project, to: name, create: create) { failure in
            switching = false
            guard let failure else {
                store.showsBranches = false
                return
            }
            problem = failure
        }
    }
}

/// A branch's row before the branches are listed: bars where its icon and name will be.
private struct BranchPlaceholder: View {
    @Environment(\.surface) private var surface
    let index: Int
    let height: CGFloat
    @State private var faded = false

    private static let widths: [CGFloat] = [90, 150, 120, 170, 105]

    var body: some View {
        HStack(spacing: DropdownList.gap) {
            RoundedRectangle(cornerRadius: Radius.xs, style: .continuous)
                .fill(surface.color(.control))
                .frame(width: 12, height: 12)
                .frame(width: DropdownList.symbol.rawValue)
            Capsule()
                .fill(surface.color(.control))
                .frame(width: Self.widths[index % Self.widths.count], height: 8)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, DropdownList.rowPadding)
        .frame(height: height)
        .opacity(.disabled, when: faded)
        .animation(.easeInOut(duration: 0.8).repeatForever(autoreverses: true), value: faded)
        .onAppear { faded = true }
    }
}
