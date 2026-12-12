#if os(macOS)
import CMotileCore
import SwiftUI

/// How much of the settings the button names as room runs out: the access goes first, then the
/// effort, then the model's account, then the model, leaving their symbols.
enum ComposerSettingsFit: Int, Comparable {
    case all, noAccess, noEffort, shortModel, symbols

    static func < (one: Self, other: Self) -> Bool { one.rawValue < other.rawValue }
}

/// The model with its account, the effort with the context window, how full the context is, and
/// the access: one button that opens the picker which chooses all of them.
struct ComposerSettings: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    let fit: ComposerSettingsFit

    var body: some View {
        let reach = ControlReach(size: .regular, wordless: false, margin: ComposerView.margin(trailing: 0))
        let open = store.composerPickerScope == scope ? store.composerPicker : nil
        let target = store.composerPickerTarget(scope)
        Button { toggle(.model) } label: {
            ModelPickerParts(target: target, fit: fit)
                .anchorPreference(key: OpenDropdown.self, value: .bounds) { anchor in
                    guard let open else { return nil }
                    let accessOpen = Binding { store.composerAccessOpen } set: { store.composerAccessOpen = $0 }
                    let picker = ModelPicker(part: open, agent: target.model?.agent, target: target, accessOpen: accessOpen) {
                        store.composerPicker = nil
                    }
                    .environment(store)
                    .environment(\.composerScope, scope)
                    return OpenDropdown.Shown(anchor: anchor, content: AnyView(picker), up: true, trailing: true) {
                        guard !store.composerAccessOpen else {
                            store.composerAccessOpen = false
                            return
                        }
                        store.composerPicker = nil
                    } closeAll: {
                        store.composerAccessOpen = false
                        store.composerPicker = nil
                    }
                }
                .padding(reach.around)
        }
        .buttonStyle(ControlButtonStyle(look: ControlLook(variant: .ghost, size: .regular, selected: open != nil), margin: reach.around))
        .padding(reach.outset)
        .tooltip(store.shortcuts.help("Model, effort and access", "modelPicker.toggle"))
        .disabled(store.composerModels(scope).isEmpty)
        .shortcutTarget("modelPicker.toggle")
        .fixedSize()
    }

    private func toggle(_ part: ComposerPickerPart) {
        store.composerPickerScope = scope
        store.composerPicker = store.composerPicker == nil ? part : nil
        store.composerAccessOpen = store.composerPicker == .access
    }
}

/// A field that names the model, the effort and the access, and opens the picker on them, as the
/// composer's button does: for a form, such as a bot's settings.
struct ModelPickerField: View {
    @Environment(AppStore.self) private var store
    let target: ModelPickerTarget
    var size = ControlSize.regular
    /// Filled as a form's other fields are, or `outline` in a settings row.
    var variant = ButtonVariant.secondary
    /// Its picker lines up with its trailing edge, as where it stands at the end of a settings row.
    var trailing = false
    @State private var open = false
    @State private var accessOpen = false

    var body: some View {
        Button {
            accessOpen = false
            open.toggle()
        } label: {
            HStack(spacing: 0) {
                ModelPickerParts(target: target, size: size)
                Spacer(minLength: 0)
                Image(.chevronDown, size: size.chevron, trimmed: true)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .padding(.trailing, size.padding - size.chevronOutset)
            }
            .frame(height: size.height)
            .contentShape(Rectangle())
            .anchorPreference(key: OpenDropdown.self, value: .bounds) { anchor in
                guard open else { return nil }
                let picker = ModelPicker(part: .model, agent: target.model?.agent, target: target, accessOpen: $accessOpen) { open = false }
                    .environment(store)
                return OpenDropdown.Shown(anchor: anchor, content: AnyView(picker), trailing: trailing) {
                    guard !accessOpen else { return accessOpen = false }
                    open = false
                } closeAll: {
                    accessOpen = false
                    open = false
                }
            }
        }
        .buttonStyle(ControlButtonStyle(look: ControlLook(variant: variant, size: size, selected: open)))
        .disabled(target.choices.isEmpty)
        .accessibilityLabel("Model, effort and access")
    }
}

/// The model with its agent's logo, the effort with the context window and how full the context
/// is, and the access, between dividers: what a model picker's button says.
struct ModelPickerParts: View {
    let target: ModelPickerTarget
    var fit = ComposerSettingsFit.all
    var size = ControlSize.regular

    /// The room on either side of a divider: after a part, and before the next part's symbol,
    /// which stands closer to its edge than words do. Both look 9 points wide.
    private static let roomAfter: CGFloat = 8
    private static let roomBeforeSymbol: CGFloat = 13
    /// Between the effort's words and the context's ring, as between a symbol and its words.
    private static let ringGap: CGFloat = 5

    var body: some View {
        let model = target.model
        let effort = target.effort
        let context = target.context?.label
        let access = target.access
        let modelTitle: String? = switch fit {
        case _ where model == nil: target.modelLabel
        case .shortModel: model?.shortName
        case .symbols: nil
        default: target.modelLabel
        }
        // "Medium · 1M": the effort, and the context window where the model offers more than one.
        let effortTitle = fit < .noEffort ? [effort.map(ComposerView.effortLabel), context].compactMap { $0 }.joined(separator: " · ") : context
        return HStack(spacing: 0) {
            part(modelTitle, icon: model.map { .picture(AnyView(AgentIcon(agent: $0.agent, size: size.symbol))) },
                 proxied: target.proxied, pinned: target.pinned)
            if effort != nil || context != nil {
                divider
                HStack(spacing: Self.ringGap) {
                    part(effortTitle, icon: effort.map { .symbol(ComposerView.effortSymbol($0)) })
                    if let percent = target.fill?.usedPercent, let fill = target.fill {
                        ContextRing(usedPercent: percent, color: fill.tone.color, size: size.symbol)
                    }
                }
            }
            divider
            part(fit < .noAccess ? access.label : nil, icon: .symbol(access.symbol))
        }
        .padding(.horizontal, size.padding)
    }

    /// A part: its symbol and its words, or its symbol alone, which stands as close to the edge.
    @ViewBuilder private func part(_ title: String?, icon: ControlIcon?, proxied: Bool = false, pinned: Bool = false) -> some View {
        if let title {
            ControlLabel(title: title, icon: icon, size: size, gap: 5, padding: 0, proxied: proxied, pinned: pinned)
        } else {
            Group {
                switch icon {
                case .symbol(let symbol): Image(symbol, size: size.symbol)
                case .picture(let picture), .pictures(let picture): picture
                case nil: EmptyView()
                }
            }
            .padding(.leading, -size.symbolOutset)
            .frame(height: size.height)
        }
    }

    private var divider: some View {
        ComposerDivider()
            .padding(.leading, Self.roomAfter)
            .padding(.trailing, Self.roomBeforeSymbol)
    }
}

/// The agents down its side, the models of each account of the one picked under the account's
/// name and the limits it has used, the chosen model's efforts and context windows beside them,
/// and under all of them the access, which opens a menu of its own. A search goes through every agent's models, and finds each
/// of its words in a model's name or its account's, in any order. It chooses for its `target`:
/// the composer's thread or draft, or a bot's settings.
struct ModelPicker: View {
    private static let railWidth: CGFloat = 44
    private static let listWidth: CGFloat = 272
    private static let settingsWidth: CGFloat = 200
    private static let checkGap: CGFloat = 12
    private static let height: CGFloat = 348
    private static let shortest: CGFloat = 180
    /// Also around the access button, alike above, below and beside it, its corner concentric with the card's.
    private static let padding = DropdownList.padding
    private static let headerGap: CGFloat = 6
    /// The search's symbol stands this much closer to the edge than the rows' symbols, which it looks aligned with.
    private static let searchNudge: CGFloat = 2
    /// The room below the title's baseline, which makes the bars look further from the title than `headerGap`.
    private static let titleDescent = -PlatformFont.ui(ControlSize.regular.textSize, weight: .medium).descender
    private static let railLight = EdgeInsets(top: 2, leading: 0, bottom: 2, trailing: 0)

    @Environment(AppStore.self) private var store
    let part: ComposerPickerPart
    let target: ModelPickerTarget
    /// The access's menu, open over the picker.
    @Binding var accessOpen: Bool
    let close: () -> Void
    @State private var query = ""
    @State private var agent: Agent?

    init(part: ComposerPickerPart, agent: Agent?, target: ModelPickerTarget, accessOpen: Binding<Bool>, close: @escaping () -> Void) {
        self.part = part
        self.target = target
        _accessOpen = accessOpen
        self.close = close
        _agent = State(initialValue: agent)
    }
    @State private var column = ComposerPickerPart.model
    /// Each column's keys and light; the access column's is its button, or its menu while open.
    @State private var navigators: [ComposerPickerPart: Navigator] = [:]
    @State private var shownAccess: Access?
    /// The model row the list shows next. Only the keys and opening move the list, never the pointer.
    @State private var scrollTarget: Int?
    @FocusState private var searching: Bool

    private struct Group: Identifiable {
        let title: String
        /// The account's name, where its agent has more than one.
        let name: String?
        let account: AgentAccount
        let windows: [LimitsReport.Window]
        /// The gateway's account whose limits `windows` are, for the Gateway account.
        let next: String?
        let rows: [Row]
        var id: String { account.id }
    }

    private struct Row: Identifiable {
        let account: AgentAccount
        let model: ModelInfo
        let index: Int
        var id: String { "\(account.id)/\(model.id)" }
    }

    /// The effort and context window rows of the column beside the models, in order.
    private enum Setting: Equatable {
        case effort(String)
        case context(ModelContext)
    }

    var body: some View {
        let groups = self.groups
        let rows = groups.flatMap(\.rows)
        let settings = self.settings
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                rail
                    .frame(width: Self.railWidth)
                Rectangle()
                    .fill(Color.themeBorderPopover)
                    .frame(width: 1)
                VStack(spacing: 0) {
                    search(rows: rows, settings: settings)
                    ThemeDivider()
                    list(groups)
                }
                .frame(width: Self.listWidth)
                Rectangle()
                    .fill(Color.themeBorderPopover)
                    .frame(width: 1)
                settingsColumn(settings)
                    .frame(width: Self.settingsWidth)
            }
            .frame(minHeight: Self.shortest, idealHeight: Self.height, maxHeight: Self.height)
            ThemeDivider()
            footer
        }
        .overlay {
            // A press anywhere else in the picker closes the access menu only, as a menu open
            // inside a menu does.
            if accessOpen {
                PressCatcherView { openAccess(false) }
            }
        }
        .fixedSize(horizontal: true, vertical: false)
        .dropdownCard()
        // Over the card rather than inside it, which would clip the menu's shadow.
        .overlay(alignment: .bottomTrailing) {
            if accessOpen {
                accessMenu
                    .padding(.trailing, Self.padding)
                    .padding(.bottom, Self.accessMenuLift)
            }
        }
        .onAppear {
            enter(part, rows: rows, settings: settings, fromKeys: false)
            // Set at once, the focus is lost while another field has the keys.
            DispatchQueue.main.async { searching = true }
        }
        .onChange(of: part) { _, part in
            enter(part, rows: rows, settings: settings, fromKeys: false)
        }
        .onChange(of: accessOpen) { _, open in
            shownAccess = nil
            guard open else { return }
            enter(.access, rows: rows, settings: settings, fromKeys: false)
        }
        .onChange(of: store.composerPickerJump) { _, jump in
            guard target.shortcuts, let jump else { return }
            store.composerPickerJump = nil
            guard rows.indices.contains(jump) else { return }
            choose(rows[jump])
        }
        .onChange(of: store.composerPickerProviderStep) { _, step in
            guard target.shortcuts, let step else { return }
            store.composerPickerProviderStep = nil
            let agents = self.agents
            guard !agents.isEmpty else { return }
            let index = agent.flatMap { agents.firstIndex(of: $0) }
            let next = index.map { ($0 + step + agents.count) % agents.count } ?? (step > 0 ? 0 : agents.count - 1)
            agent = agents[next]
            query = ""
            column = .model
            navigators[.model, default: Navigator()].set(0)
            scrollTarget = 0
            accessOpen = false
            searching = true
        }
    }

    // MARK: Models

    private var groups: [Group] {
        let searching = !query.trimmingCharacters(in: .whitespaces).isEmpty
        let choices = target.choices.filter { searching || agent == nil || $0.account.agent == agent }
        let candidates = choices.flatMap { choice in choice.models.map { (choice, $0) } }
        let found = searching
            ? Self.found(query, in: candidates.map { choice, model in [model.name, model.shortName, choice.account.name, choice.account.agent.name] })
            : Set(candidates.indices)
        var index = 0
        var offset = 0
        return choices.compactMap { choice in
            let rows = choice.models.compactMap { model -> Row? in
                defer { offset += 1 }
                guard found.contains(offset) else { return nil }
                defer { index += 1 }
                return Row(account: choice.account, model: model, index: index)
            }
            guard !rows.isEmpty else { return nil }
            let windows = target.server?.accountLimits[choice.account.id] ?? []
            let next = target.server?.nextAccounts[choice.account.id]
            return Group(title: choice.title, name: choice.name, account: choice.account, windows: windows, next: next, rows: rows)
        }
    }

    /// Which rows the core's search finds: each word in a row's texts, in any order.
    private static func found(_ query: String, in rows: [[String]]) -> Set<Int> {
        let request: [String: Any] = ["query": query, "rows": rows]
        guard let data = try? JSONSerialization.data(withJSONObject: request), let json = String(data: data, encoding: .utf8),
              let answer = json.withCString({ motile_model_search($0) }) else { return [] }
        defer { motile_free_string(answer) }
        let indices = (try? JSONDecoder().decode([Int].self, from: Data(String(cString: answer).utf8))) ?? []
        return Set(indices)
    }

    /// The agents with models here, Claude Code's first.
    private var agents: [Agent] {
        let offered = Set(target.choices.map(\.account.agent))
        return Agent.allCases.filter(offered.contains)
    }

    /// The agents to pick the models of. While a search goes through all of them, none is picked.
    private var rail: some View {
        VStack(spacing: 0) {
            ForEach(agents, id: \.self) { shown in
                AgentIcon(agent: shown, size: .lg)
                    .frame(width: Self.railWidth - 2 * Self.padding, height: Self.railWidth - 2 * Self.padding + 4)
                    .button(.highlight(radius: DropdownList.lightRadius, selected: query.isEmpty && agent == shown, inset: Self.railLight)) {
                        agent = shown
                        query = ""
                        column = .model
                        navigators[.model, default: Navigator()].set(0)
                        searching = true
                    }
                    .tooltip(shown.name)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Self.padding)
        .padding(.vertical, Self.padding - 2)
    }

    private func search(rows: [Row], settings: [Setting]) -> some View {
        HStack(spacing: DropdownList.gap) {
            Image(.search, size: DropdownList.symbol)
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .allowsHitTesting(false)
            LineField(text: $query, font: DropdownList.lineFont)
                .placeholder("Search models", shown: query.isEmpty)
                .font(DropdownList.font)
                .focused($searching)
                .onChange(of: query) {
                    column = .model
                    navigators[.model, default: Navigator()].highlightFirst(groups.flatMap(\.rows).map(Self.item))
                }
                .onLineNavigate { key, mode in navigate(key, mode: mode, rows: rows, settings: settings) }
        }
        .padding(.leading, DropdownList.searchPadding - Self.searchNudge)
        .padding(.trailing, DropdownList.searchPadding)
        .frame(height: DropdownList.searchHeight)
        // All of the row is the field: a click anywhere on it, its icon too, types there.
        .background { TypingArea { searching = true } }
    }

    private func list(_ groups: [Group]) -> some View {
        let items = groups.flatMap(\.rows).map(Self.item)
        return ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(groups) { group in
                        if group.id != groups.first?.id {
                            sectionDivider
                        }
                        header(group)
                        ForEach(group.rows) { row in
                            modelRow(row, items: items)
                                .id(row.id)
                        }
                    }
                    if groups.isEmpty {
                        Text("No model matches")
                            .foregroundStyle(Color.themeMutedForeground)
                            .dropdownRow()
                    }
                }
                .padding(DropdownList.edges)
            }
            .scrollIndicators(.never)
            .fadesHiddenEdges()
            .onChange(of: scrollTarget) { _, target in
                guard let target else { return }
                scrollTarget = nil
                guard column == .model, let row = groups.flatMap(\.rows).first(where: { $0.index == target }) else { return }
                proxy.scrollTo(row.id)
            }
        }
    }

    /// Between two sections, as far from the last row's words as from the next title's, which has
    /// room of its own above it.
    private var sectionDivider: some View {
        ThemeDivider()
            .padding(.horizontal, 8)
            .padding(.top, 6)
            .padding(.bottom, 2)
    }

    private func header(_ group: Group) -> some View {
        VStack(alignment: .leading, spacing: Self.headerGap) {
            // "Claude Code", the gateway's symbol, then the account its bars are from, a step quieter.
            HStack(spacing: 0) {
                Text(verbatim: group.title)
                    .gatewayMarked(group.account.gateway, fontSize: ControlSize.regular.textSize, size: ControlSize.regular.symbol)
                    .foregroundStyle(Color.themeMutedForeground)
                    .layoutPriority(1)
                if let name = group.name {
                    Text(verbatim: " · ")
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                    Text(verbatim: name)
                        .foregroundStyle(Color.themeMutedForeground)
                        .truncationMode(.middle)
                }
                if let next = group.next {
                    Text(verbatim: " · ")
                        .foregroundStyle(Color.themeMutedStrongestForeground)
                    Text(verbatim: next)
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .truncationMode(.middle)
                }
            }
            .font(ControlSize.regular.font)
            .lineLimit(1)
            if !group.windows.isEmpty {
                LimitPills(windows: group.windows)
            }
        }
        .padding(.horizontal, DropdownList.rowPadding)
        .padding(.top, 8)
        // The bars stand as far from a lit row as from the words above them.
        .padding(.bottom, group.windows.isEmpty ? 4 : Self.headerGap + Self.titleDescent - DropdownList.light.top)
    }

    private static func item(_ row: Row) -> NavItem {
        NavItem(row.model.shortName)
    }

    private func modelRow(_ row: Row, items: [NavItem]) -> some View {
        let chosen = row.model.id == target.model?.id && row.account.id == target.account?.id
        let key = target.shortcuts && row.index < 9 ? store.shortcuts.label("modelPicker.jump.\(row.index + 1)", in: store.shortcutContext(composerFocus: false, editableFocus: true)) : nil
        return HStack(spacing: DropdownList.gap) {
            AgentIcon(agent: row.model.agent, size: DropdownList.symbol)
            Text(row.model.shortName)
                .lineLimit(1)
            Spacer(minLength: 8)
            if let key {
                KeyCaps([key])
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Image(.check, size: DropdownList.check)
                .opacity(chosen ? 1 : 0)
        }
        .dropdownRow()
        .button(.dropdownLight(lit: isLit(row.index, in: .model))) { choose(row) }
        .onHover { inside in
            hover(row.index, in: .model, inside: inside, items: items)
        }
    }

    private func choose(_ row: Row) {
        target.setModel(row.model, row.account)
    }

    // MARK: Effort and context window

    private var settings: [Setting] {
        guard let model = target.model else { return [] }
        let efforts = model.efforts.isEmpty ? [] : model.effortChoices.map(Setting.effort)
        let contexts = target.contexts && model.contexts.count > 1 ? model.contexts.map(Setting.context) : []
        return efforts + contexts
    }

    private func settingsColumn(_ settings: [Setting]) -> some View {
        let model = target.model
        return ScrollView {
            settingsList(settings, model: model)
        }
        .scrollIndicators(.never)
        .fadesHiddenEdges()
    }

    private func settingsList(_ settings: [Setting], model: ModelInfo?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(settings.enumerated()), id: \.offset) { index, setting in
                if index == 0, case .effort = setting {
                    DropdownTitle("Reasoning", about: model?.shortName)
                }
                if case .context = setting, isFirstContext(at: index, in: settings) {
                    if index > 0 {
                        sectionDivider
                    }
                    DropdownTitle("Context window")
                }
                settingRow(setting, index: index, model: model, settings: settings)
            }
            if settings.isEmpty {
                Text("\(model?.name ?? "This model") has no settings to choose")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(8)
            }
        }
        .padding(DropdownList.edges)
    }

    private func isFirstContext(at index: Int, in settings: [Setting]) -> Bool {
        guard index > 0 else { return true }
        if case .context = settings[index - 1] { return false }
        return true
    }

    private static func item(_ setting: Setting) -> NavItem {
        switch setting {
        case .effort(let effort): NavItem(ComposerView.effortLabel(effort))
        case .context(let context): NavItem(context.label)
        }
    }

    private func settingRow(_ setting: Setting, index: Int, model: ModelInfo?, settings: [Setting]) -> some View {
        let (title, symbol, isDefault, chosen): (String, Symbol?, Bool, Bool) = switch setting {
        case .effort(let effort):
            (ComposerView.effortLabel(effort), ComposerView.effortSymbol(effort), effort == model?.defaultEffort, effort == target.effort)
        case .context(let context):
            (context.label, nil, context.isDefault, context == target.context)
        }
        return HStack(spacing: Self.checkGap) {
            HStack(spacing: DropdownList.gap) {
                if let symbol {
                    Image(symbol, size: DropdownList.symbol)
                        .foregroundStyle(Color.themeMutedForeground)
                }
                Text(title)
                    .lineLimit(1)
                if isDefault {
                    Chip("Default", muted: true)
                        .fixedSize()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Image(.check, size: DropdownList.check)
                .opacity(chosen ? 1 : 0)
        }
        .dropdownRow()
        .button(.dropdownLight(lit: isLit(index, in: .effort))) { pick(setting) }
        .onHover { inside in
            hover(index, in: .effort, inside: inside, items: settings.map(Self.item))
        }
    }

    private func pick(_ setting: Setting) {
        switch setting {
        case .effort(let effort): target.setEffort(effort)
        case .context(let context): target.setContext(context)
        }
    }

    // MARK: Access

    private static let accessMenuWidth: CGFloat = 288
    private static let accessMenuPadding = EdgeInsets(top: 12, leading: 14, bottom: 12, trailing: 14)
    /// How far the tabs reach past the words' edges, into the menu's padding.
    private static let accessTabsOutset: CGFloat = 4

    private var footer: some View {
        let current = target.access
        let open = accessOpen
        return HStack(spacing: 0) {
            if let fill = target.fill {
                contextFill(fill)
            }
            Spacer(minLength: 0)
            ActionButton(current.label, icon: current.symbol, help: current.detail, variant: .ghost, size: .regular, selected: open || column == .access, opens: true, open: open, tint: .themeForeground) {
                openAccess(!open)
            }
        }
        .padding(Self.padding)
    }

    /// "Context: 22.7K / 200K · 11%" over its bar, as an account's name over its limits.
    private func contextFill(_ fill: ContextFill) -> some View {
        VStack(alignment: .leading, spacing: Self.headerGap) {
            let tokens = Text(verbatim: fill.tokens).foregroundStyle(Color.themeForeground)
            let dot = Text(verbatim: " · ").foregroundStyle(Color.themeMutedStrongerForeground)
            let used = fill.used.map { Text("\(dot)\(Text(verbatim: $0).foregroundStyle(Color.themeForeground))") } ?? Text(verbatim: "")
            Text("Context: \(tokens)\(fill.window.map { " / \($0)" } ?? "")\(used)")
                .font(ControlSize.regular.font)
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(1)
            if let percent = fill.usedPercent {
                LimitPill(usedPercent: percent, color: fill.tone.color)
                    .frame(maxWidth: .infinity)
                    .padding(.bottom, 4)
            }
        }
        .fixedSize()
        .padding(.leading, DropdownList.rowPadding)
    }

    /// Over the columns, just above the footer's button, as a menu opens above what opened it.
    private static let accessMenuLift = padding + ControlSize.regular.height + OpenDropdown.gap

    /// The access modes as one row of their symbols, the one under the pointer or the arrow keys
    /// named and told about under it.
    private var accessMenu: some View {
        let current = target.access
        let shown = shownAccess ?? current
        return VStack(alignment: .leading, spacing: 8) {
            Text("Access")
                .font(ControlSize.regular.font)
                .foregroundStyle(Color.themeMutedForeground)
            Segmented(
                symbols: Access.allCases.map { ($0.label, $0.symbol, $0) },
                selection: Binding { current } set: { setAccess($0) },
                fills: true, compact: true, lit: litAccess, hovered: $shownAccess
            )
            .padding(.horizontal, -Self.accessTabsOutset)
            VStack(alignment: .leading, spacing: 2) {
                Text(shown.label)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeForeground)
                Text(shown.detail)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
            }
        }
        .padding(Self.accessMenuPadding)
        .frame(width: Self.accessMenuWidth)
        .dropdownCard()
    }

    /// The access column's light counts the access modes only while their menu is open.
    private var litAccess: Access? {
        guard column == .access, accessOpen, let lit = navigators[.access]?.highlighted,
              Access.allCases.indices.contains(lit) else { return nil }
        return Access.allCases[lit]
    }

    private func openAccess(_ open: Bool) {
        accessOpen = open
        enter(.access, rows: [], settings: [], fromKeys: false)
        shownAccess = nil
    }

    private func setAccess(_ access: Access) {
        target.setAccess(access)
        accessOpen = false
    }

    // MARK: Keys

    private func items(of column: ComposerPickerPart, rows: [Row], settings: [Setting]) -> [NavItem] {
        switch column {
        case .model: rows.map(Self.item)
        case .effort: settings.map(Self.item)
        case .access: accessOpen ? Access.allCases.map { NavItem($0.label) } : [NavItem(target.access.label)]
        }
    }

    private func chosenIndex(in column: ComposerPickerPart, rows: [Row], settings: [Setting]) -> Int? {
        switch column {
        case .model:
            rows.firstIndex { $0.model.id == target.model?.id && $0.account.id == target.account?.id }
        case .effort:
            settings.firstIndex(of: .effort(target.effort ?? "")) ?? (settings.isEmpty ? nil : 0)
        case .access:
            accessOpen ? Access.allCases.firstIndex(of: target.access) : 0
        }
    }

    private func isLit(_ index: Int, in column: ComposerPickerPart) -> Bool {
        self.column == column && navigators[column]?.isHighlighted(index) == true
    }

    private func hover(_ index: Int, in column: ComposerPickerPart, inside: Bool, items: [NavItem]) {
        guard inside else {
            guard self.column == column else { return }
            return navigators[column, default: Navigator()].leave(index)
        }
        self.column = column
        navigators[column, default: Navigator()].hover(index, items: items)
    }

    /// Gives the column the keys, on its chosen row.
    private func enter(_ column: ComposerPickerPart, rows: [Row], settings: [Setting], fromKeys: Bool) {
        self.column = column
        let items = items(of: column, rows: rows, settings: settings)
        navigators[column, default: Navigator()].open(items: items, chosen: chosenIndex(in: column, rows: rows, settings: settings), fromKeys: fromKeys)
        guard column == .model else { return }
        scrollTarget = navigators[column]?.highlighted
    }

    /// The keys the search passes on: the column's navigator takes them, and → and ← go between
    /// the columns. While the access menu is open, they go through its modes instead.
    private func navigate(_ key: NavKey, mode: NavMode, rows: [Row], settings: [Setting]) -> Bool {
        guard !accessOpen else { return navigateAccess(key) }
        let items = items(of: column, rows: rows, settings: settings)
        switch navigators[column, default: Navigator()].key(key, items: items, mode: mode) {
        case .moved:
            guard column == .model else { return true }
            scrollTarget = navigators[.model]?.highlighted
        case .activate(let index):
            pick(index, in: column, rows: rows, settings: settings)
        case .close:
            close()
        case .into:
            move(1, rows: rows, settings: settings)
        case .out:
            move(-1, rows: rows, settings: settings)
        case .ignored:
            return false
        }
        return true
    }

    /// The access modes lie in a row, so ← and → go through them.
    private func navigateAccess(_ key: NavKey) -> Bool {
        let step: NavKey
        switch key {
        case .up, .down: return true
        case .left: step = .up
        case .right: step = .down
        default: step = key
        }
        let items = Access.allCases.map { NavItem($0.label) }
        switch navigators[.access, default: Navigator()].key(step, items: items, mode: .menu) {
        case .moved:
            shownAccess = litAccess
        case .activate(let index):
            setAccess(Access.allCases[index])
        case .close:
            openAccess(false)
        default:
            break
        }
        return true
    }

    private func move(_ by: Int, rows: [Row], settings: [Setting]) {
        let columns: [ComposerPickerPart] = [.model, .effort, .access].filter { !items(of: $0, rows: rows, settings: settings).isEmpty }
        guard let at = columns.firstIndex(of: column) else { return }
        let next = columns[min(max(at + by, 0), columns.count - 1)]
        guard next != column else { return }
        enter(next, rows: rows, settings: settings, fromKeys: true)
    }

    private func pick(_ index: Int, in column: ComposerPickerPart, rows: [Row], settings: [Setting]) {
        switch column {
        case .model:
            guard rows.indices.contains(index) else { return }
            choose(rows[index])
        case .effort:
            guard settings.indices.contains(index) else { return }
            pick(settings[index])
        case .access:
            openAccess(true)
        }
    }
}
#endif
