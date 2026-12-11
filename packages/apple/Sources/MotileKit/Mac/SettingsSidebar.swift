#if os(macOS)
import SwiftUI

/// The settings' sections under a search for one of them. While something is typed, the groups
/// found take the sections' place.
struct SettingsSidebar: View {
    @Environment(AppStore.self) private var store
    /// The section whose page is shown beside the list, lit in it.
    var selected: SettingsSection?
    let choose: (SettingsSection) -> Void
    /// The result the arrow keys are on, which return opens.
    @State private var highlighted = Highlight()
    @FocusState private var searchFocused: Bool

    var body: some View {
        @Bindable var store = store
        let found = store.settingsFound
        VStack(spacing: 0) {
            SearchField(text: $store.settingsQuery, focus: $searchFocused)
                .steersSettingsSearch(highlighted: highlighted, open: open)
                .onChange(of: store.settingsSearchFocusAsked, initial: true) {
                    guard store.settingsSearchFocusAsked else { return }
                    store.settingsSearchFocusAsked = false
                    FieldFocus.take { searchFocused = true }
                }
                .padding(.horizontal, sidebarRowInset)
                .padding(.top, 2)
                .padding(.bottom, 6)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 0) {
                        if store.settingsQuery.isEmpty {
                            ForEach(SettingsSection.shown) { section in
                                row(section)
                            }
                        } else {
                            results(found)
                        }
                    }
                    .padding(.bottom, 12)
                }
                .scrollDismissesKeyboard(.immediately)
                .onChange(of: highlighted.shown) { _, shown in
                    guard let shown, found.indices.contains(shown) else { return }
                    proxy.scrollTo(found[shown].id)
                }
            }
            ThemeDivider()
            SidebarFooter()
        }
    }

    private func row(_ section: SettingsSection) -> some View {
        HStack(spacing: 7) {
            Image(section.symbol, size: .md)
            Text(section.title)
                .font(.ui(.sm))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, sidebarRowPadding)
        .frame(height: ControlSize.regular.height)
        .padding(rowMargin)
        .contentShape(Rectangle())
        .button(.highlight(radius: Radius.md, selected: selected == section, inset: rowMargin, faded: true)) { choose(section) }
    }

    private func open(_ entry: SettingsEntry) {
        store.openSettingsFound(entry)
        choose(entry.section)
    }

    @ViewBuilder private func results(_ found: [SettingsEntry]) -> some View {
        ForEach(Array(found.enumerated()), id: \.element.id) { index, entry in
            HStack(spacing: 7) {
                Image(entry.section.symbol, size: .md)
                VStack(alignment: .leading, spacing: 1) {
                    Text(entry.title)
                        .font(.ui(.sm, weight: .medium))
                    Text(entry.section.title)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, sidebarRowPadding)
            .frame(minHeight: ControlSize.regular.height)
            .padding(.vertical, 4)
            .padding(rowMargin)
            .contentShape(Rectangle())
            .onHover { inside in
                guard inside else { return }
                highlighted.point(index)
            }
            .button(.highlight(radius: Radius.md, inset: rowMargin, faded: true, hovered: highlighted.index == index)) { open(entry) }
            .id(entry.id)
        }
        if found.isEmpty {
            Text("No settings found")
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, sidebarEdge)
                .padding(.vertical, 10)
        }
    }
}

/// The sections beside the page of the one that is open, as on a Mac or an iPad. The sections
/// are as wide as the sidebar of the threads, behind the same `divider`, so nothing shifts
/// between the two.
struct SettingsSplit<Divider: View>: View {
    @Environment(AppStore.self) private var store
    let sidebarWidth: CGFloat
    @ViewBuilder let divider: () -> Divider

    var body: some View {
        HStack(spacing: 0) {
            SettingsSidebar(selected: store.settings) { store.openSettings($0, target: store.settingsTarget) }
                .frame(width: sidebarWidth)
            divider()
            SettingsPage(section: store.settings ?? .general)
                .fadesUnderTopBar()
                .frame(maxWidth: .infinity)
        }
    }
}
#endif
