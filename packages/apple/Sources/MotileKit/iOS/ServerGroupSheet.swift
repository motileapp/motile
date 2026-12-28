#if os(iOS)
import SwiftUI

/// What a server group's chip opens on iOS, as its card says on the Mac: its name with its icon, and
/// each of its servers with its icon and how it is, in the system's grouped list, in a sheet as tall
/// as the list.
struct ServerGroupSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    /// The servers' title, with its room under it.
    private static let headerHeight: CGFloat = 28
    private static let valueGap: CGFloat = 16

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let group: ServerLinks.Group

    var body: some View {
        let members = store.members(of: group)
        NavigationStack {
            SettingsList {
                Section {
                    DetailRow(detail: Detail(title: "Name", value: store.label(of: group), icon: .symbol(group.symbol)))
                }
                Section {
                    ForEach(members) { server in
                        HStack(spacing: Self.valueGap) {
                            Label {
                                Text(server.shortName).lineLimit(1)
                            } icon: {
                                ServerSymbol(server: server, size: .md)
                            }
                            Spacer(minLength: 0)
                            Text(server.groupLine)
                                .lineLimit(1)
                        }
                    }
                } header: {
                    SettingsHeader("Servers")
                }
            }
            .listSectionSpacing(Self.sectionGap)
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Server Group Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(rows: members.count + 1))])
        .presentationDragIndicator(.visible)
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private func height(rows: Int) -> CGFloat {
        let line = (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
        let row = max(Self.rowMinimum, line + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row + Self.sectionGap + Self.headerHeight
    }
}
#endif
