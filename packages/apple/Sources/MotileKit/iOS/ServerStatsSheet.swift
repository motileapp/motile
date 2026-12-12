#if os(iOS)
import SwiftUI

/// What a server's machine does, as the Mac's dropdown shows it, as the system's grouped list in a
/// sheet named after the server and as tall as the list: its uptime and update, then a row for
/// each of its parts. Its title has the server's icon before its name.
struct ServerStatsSheet: View {
    private static let sectionGap: CGFloat = 24
    /// Above the first group and below the last.
    private static let listMargin: CGFloat = 24
    /// The update's button stands as far from the group's top, bottom and side; the uptime keeps
    /// the list's own room before it.
    private static let headerInsets = EdgeInsets(top: 10, leading: 20, bottom: 10, trailing: 10)
    private static let rowInsets = EdgeInsets(top: 21, leading: 20, bottom: 21, trailing: 20)
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    let server: Server

    var body: some View {
        NavigationStack {
            SettingsList {
                Section {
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
            .navigationTitle(server.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                SheetTitle(title: server.name) { ServerSymbol(server: server, size: .md) }
            }
        }
        .presentationDetents([.height(height)])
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

    /// As tall as its list, known before it opens, so that it opens at its height instead of
    /// measuring the list and resizing to it.
    private var height: CGFloat {
        let insets = headerInsets
        let header = ServerStatsHeader.height(store.updateStep(of: server), line: bodyLine) + insets.top + insets.bottom
        let parts = rows.reduce(0) { $0 + ServerStatsRow.height(of: $1, line: bodyLine) + Self.rowInsets.top + Self.rowInsets.bottom }
        return Self.barHeight + 2 * Self.listMargin + header + Self.sectionGap + parts
    }
}
#endif
