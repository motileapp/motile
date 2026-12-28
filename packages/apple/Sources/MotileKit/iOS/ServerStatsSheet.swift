#if os(iOS)
import SwiftUI

/// What a server's machine does, as the Mac's dropdown shows it, as the system's grouped list in a
/// sheet as tall as the list: its name, its uptime and update, then a row for each of its parts.
struct ServerStatsSheet: View {
    private static let sectionGap: CGFloat = 24
    /// Above the first group and below the last.
    private static let listMargin: CGFloat = 24
    /// The update's button stands as far from the group's top, bottom and side; the uptime keeps
    /// the list's own room before it.
    private static let headerInsets = EdgeInsets(top: 10, leading: 20, bottom: 10, trailing: 10)
    private static let nameInsets = EdgeInsets(top: 15, leading: 20, bottom: 15, trailing: 20)
    private static let rowInsets = EdgeInsets(top: 21, leading: 20, bottom: 21, trailing: 20)
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let server: Server

    var body: some View {
        NavigationStack {
            SettingsList {
                Section {
                    DetailRow(detail: Detail(title: "Name", value: server.name, icon: .symbol(server.icon.symbol)))
                        .listRowInsets(Self.nameInsets)
                    ServerStatsHeader(server: server, named: false)
                        .listRowInsets(headerInsets)
                }
                Section {
                    ForEach(rows) { row in
                        ServerStatsRow(row: row)
                            .listRowInsets(Self.rowInsets)
                            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
                    }
                }
            }
            .listSectionSpacing(Self.sectionGap)
            .environment(\.defaultMinListRowHeight, 0)
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Server Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height)])
        .presentationDragIndicator(.visible)
        .onAppear { store.watchStats(of: server.id, true) }
        .onDisappear { store.watchStats(of: server.id, false) }
    }

    private var rows: [ServerStats.Row] { store.stats(of: server.id)?.rows ?? [] }

    /// Under the update's line, as much room as the uptime has above it, centred beside the button.
    private var headerInsets: EdgeInsets {
        var insets = Self.headerInsets
        switch store.updateStep(of: server) {
        case .downloading, .waiting, .restarting: insets.bottom += max(0, (ControlSize.regular.height - bodyLine) / 2)
        case .current, .offered: break
        }
        return insets
    }

    private var bodyLine: CGFloat {
        (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private var height: CGFloat {
        let insets = headerInsets
        let name = bodyLine + Self.nameInsets.top + Self.nameInsets.bottom
        let header = ServerStatsHeader.height(store.updateStep(of: server), line: bodyLine) + insets.top + insets.bottom
        let parts = rows.reduce(0) { $0 + ServerStatsRow.height(of: $1, line: bodyLine) + Self.rowInsets.top + Self.rowInsets.bottom }
        return Self.barHeight + 2 * Self.listMargin + name + header + Self.sectionGap + parts
    }
}
#endif
