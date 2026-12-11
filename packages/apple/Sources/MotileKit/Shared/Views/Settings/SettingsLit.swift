import SwiftUI

extension View {
    /// Lights at once what the settings' search found, and fades it when it goes out.
    func settingsLitFading(_ lit: Bool) -> some View {
        animation(lit ? nil : .easeOut(duration: 0.8), value: lit)
    }

    /// A group the settings' search can open, scrolled to by `id`: only its title lights while
    /// the search has it lit.
    func settingsTarget(_ id: String) -> some View {
        settingsLit(id, item: false)
    }

    /// An item the settings' search can open, scrolled to by `id`: only its own title, a
    /// `SettingsItemTitle` or a row's label, lights while the search has it lit.
    func settingsItem(_ id: String) -> some View {
        settingsLit(id, item: true)
    }

    func settingsLit(_ id: String, item: Bool) -> some View {
        settingsLight(id, item: item).id(id)
    }

    /// Lights the title of what `id` names while the settings' search has it lit, for a view
    /// scrolled to by an id of its own.
    func settingsLight(_ id: String, item: Bool) -> some View {
        modifier(SettingsLight(id: id, item: item))
    }

    /// Marks a title as a found match is marked, while `lit`: on a Mac in the find colour behind
    /// it, on iOS in the find colour.
    func foundTitle(_ lit: Bool) -> some View {
        modifier(FoundTitle(lit: lit))
    }
}

extension EnvironmentValues {
    /// The settings' search lit the group this lies in.
    @Entry var settingsGroupLit = false
    /// The settings' search lit the item this lies in.
    @Entry var settingsItemLit = false
}

private struct SettingsLight: ViewModifier {
    @Environment(AppStore.self) private var store
    let id: String
    let item: Bool

    func body(content: Content) -> some View {
        let lit = store.settingsLit == id
        if item {
            content.environment(\.settingsItemLit, lit)
        } else {
            content.environment(\.settingsGroupLit, lit)
        }
    }
}

private struct FoundTitle: ViewModifier {
    let lit: Bool

    /// How far the mark of a lit title reaches past it.
    private static let markPadding: CGFloat = 4

    func body(content: Content) -> some View {
        #if os(macOS)
        content
            .foregroundStyle(lit ? Color.themeFindCurrentForeground : Color.themeForeground)
            .padding(.horizontal, Self.markPadding)
            .background(Color.themeFindCurrent.opacity(lit ? 1 : 0), in: RoundedRectangle(cornerRadius: Radius.xs))
            .padding(.horizontal, -Self.markPadding)
            .settingsLitFading(lit)
        #else
        content
            .foregroundStyle(lit ? Color.themeFindCurrent : Color.themeForeground)
            .settingsLitFading(lit)
        #endif
    }
}

extension View {
    /// A section's title, lit while the settings' search has its section lit.
    func settingsGroupTitle() -> some View {
        modifier(GroupTitle())
    }
}

private struct GroupTitle: ViewModifier {
    @Environment(\.settingsGroupLit) private var lit

    func body(content: Content) -> some View {
        content.foundTitle(lit)
    }
}

/// An item's title, which lights when the settings' search opened the item it names, or, as the
/// only row of a group without a title, the group.
struct SettingsItemTitle: View {
    @Environment(\.settingsItemLit) private var itemLit
    @Environment(\.settingsGroupLit) private var groupLit
    let title: String
    var standsForGroup = false

    init(_ title: String, standsForGroup: Bool = false) {
        self.title = title
        self.standsForGroup = standsForGroup
    }

    var body: some View {
        Text(verbatim: title).foundTitle(itemLit || (standsForGroup && groupLit))
    }
}

extension AppStore {
    /// The groups the settings' search finds for what is typed.
    var settingsFound: [SettingsEntry] {
        SettingsEntry.matching(settingsQuery, shortcuts: shortcuts)
    }
}

extension View {
    /// The arrow keys move the highlight through what the settings' search found, round from
    /// either end, and return opens it. It starts on the first, so return opens that.
    func steersSettingsSearch(highlighted: Highlight, open: @escaping (SettingsEntry) -> Void) -> some View {
        modifier(SettingsSearchKeys(highlighted: highlighted, open: open))
    }
}

private struct SettingsSearchKeys: ViewModifier {
    @Environment(AppStore.self) private var store
    let highlighted: Highlight
    let open: (SettingsEntry) -> Void

    func body(content: Content) -> some View {
        content
            .onLineKey(.downArrow) { steer(1) }
            .onLineKey(.upArrow) { steer(-1) }
            .onReturn {
                let found = store.settingsFound
                guard found.indices.contains(highlighted.index) else { return }
                open(found[highlighted.index])
            }
            .onChange(of: store.settingsFound.map(\.id)) { highlighted.key(0) }
    }

    private func steer(_ step: Int) -> KeyPress.Result {
        let count = store.settingsFound.count
        guard count > 0 else { return .ignored }
        highlighted.key((highlighted.index + step + count) % count)
        return .handled
    }
}

#if os(iOS)
/// A section's title, which lights when the settings' search opened its section.
struct SettingsHeader: View {
    let title: String

    init(_ title: String) {
        self.title = title
    }

    var body: some View {
        Text(title).settingsGroupTitle()
    }
}

extension Section where Parent == SettingsHeader, Footer == EmptyView, Content: View {
    init(titled title: String, @ViewBuilder content: () -> Content) {
        self.init(content: content, header: { SettingsHeader(title) })
    }
}
#endif
