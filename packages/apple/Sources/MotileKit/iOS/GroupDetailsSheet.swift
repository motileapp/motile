#if os(iOS)
import SwiftUI

/// What a group chat's Details opens on iOS, as its card says beside its row on the Mac: its bots in
/// the order they answer, whether it can only be read, and its server, in the system's grouped list,
/// in a sheet titled with its name and as tall as the list.
struct GroupDetailsSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    private static let valueGap: CGFloat = 16
    private static let serverIconGap: CGFloat = 6

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let group: GroupInfo

    var body: some View {
        let server = store.server(group.serverID)
        NavigationStack {
            SettingsList {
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
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
                if let server {
                    Section {
                        HStack(spacing: Self.valueGap) {
                            Text("Server").layoutPriority(1)
                            Spacer(minLength: 0)
                            HStack(spacing: Self.serverIconGap) {
                                Image(server.icon.symbol, size: .md)
                                Text(server.shortName).lineLimit(1)
                            }
                            .foregroundStyle(Color.themeMutedForeground)
                        }
                    }
                }
            }
            .listSectionSpacing(Self.sectionGap)
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle(group.title)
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
        let rows = group.faces.count + (group.closed ? 1 : 0)
        let server = hasServer ? Self.sectionGap + row : 0
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row + server
    }
}
#endif
