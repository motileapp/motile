#if os(iOS)
import SwiftUI

/// What a group chat's Details opens on iOS, as its card says beside its row on the Mac: its whole
/// title with its faces, its server, its bots in the order they answer, and whether it can only be
/// read, in the system's grouped list, in a sheet as tall as the list.
struct GroupDetailsSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    /// The bots' title, with its room under it.
    private static let headerHeight: CGFloat = 28

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let group: GroupInfo

    var body: some View {
        let server = store.server(group.serverID)
        NavigationStack {
            SettingsList {
                Section {
                    DetailRow(detail: Detail(title: "Name", value: group.title, icon: .group(group.faces)))
                    if let server {
                        DetailRow(detail: Detail(title: "Server", value: server.shortName, icon: .symbol(server.icon.symbol)))
                    }
                }
                Section {
                    ForEach(group.faces) { face in
                        Label {
                            Text(face.name).lineLimit(1)
                        } icon: {
                            BotFace(drawing: face.drawing, color: face.color, size: .xl)
                        }
                    }
                    if group.closed {
                        Label { Text(GroupCard.closedNote) } icon: { Image(.lock, size: .md) }
                    }
                } header: {
                    SettingsHeader("Bots")
                }
            }
            .listSectionSpacing(Self.sectionGap)
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Group Chat Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(hasServer: server != nil))])
        .presentationDragIndicator(.visible)
    }

    private var bodyLine: CGFloat {
        (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private func height(hasServer: Bool) -> CGFloat {
        let row = max(Self.rowMinimum, bodyLine + Self.rowPadding)
        let rows = 1 + (hasServer ? 1 : 0) + group.faces.count + (group.closed ? 1 : 0)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row + Self.sectionGap + Self.headerHeight
    }
}
#endif
