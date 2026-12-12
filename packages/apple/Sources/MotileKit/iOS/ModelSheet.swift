#if os(iOS)
import SwiftUI

/// What a model's chip opens on iOS, as a server's chip opens the server's sheet: the model as the
/// thread's server runs it, in the system's grouped list, in a sheet titled with its agent's logo
/// and its name, and as tall as the list.
struct ModelSheet: View {
    private static let listMargin: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    private static let valueGap: CGFloat = 16
    private static let mentionTitle = "Mention"

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    let mentioned: MentionedModel

    var body: some View {
        let offer = ModelOffer(mentioned.mention, on: store.server(mentioned.serverID))
        let rows = rows(offer)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(rows, id: \.title) { row in
                        HStack(spacing: Self.valueGap) {
                            Text(row.title).layoutPriority(1)
                            Spacer(minLength: 0)
                            Text(row.value)
                                .lineLimit(1)
                                .truncationMode(row.title == Self.mentionTitle ? .middle : .tail)
                                .textSelection(.enabled)
                        }
                    }
                }
            }
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .navigationTitle(offer.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                SheetTitle(title: offer.name) { AgentIcon(agent: mentioned.mention.agent, size: .md) }
            }
        }
        .presentationDetents([.height(height(rows: rows.count))])
        .presentationDragIndicator(.visible)
    }

    private func rows(_ offer: ModelOffer) -> [(title: String, value: String)] {
        var rows = [(title: "Agent", value: mentioned.mention.agent.name)]
        if offer.model == nil { rows.append((title: "Runs", value: offer.missing)) }
        if let efforts = offer.efforts { rows.append((title: "Reasoning", value: efforts)) }
        if let contexts = offer.contexts { rows.append((title: "Context", value: contexts)) }
        if let accounts = offer.accounts { rows.append((title: "Accounts", value: accounts)) }
        rows.append((title: Self.mentionTitle, value: mentioned.mention.written))
        return rows
    }

    /// As tall as its list, known before it opens, as the server's sheet is.
    private func height(rows: Int) -> CGFloat {
        let line = (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
        let row = max(Self.rowMinimum, line + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row
    }
}
#endif
