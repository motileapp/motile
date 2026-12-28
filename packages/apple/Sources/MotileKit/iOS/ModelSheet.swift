#if os(iOS)
import SwiftUI

/// What a model's chip opens on iOS, as a server's chip opens the server's sheet: the model as the
/// thread's server runs it, in the system's grouped list, in a sheet as tall as the list.
struct ModelSheet: View {
    private static let listMargin: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let mentioned: MentionedModel

    var body: some View {
        let offer = ModelOffer(mentioned.mention, on: store.server(mentioned.serverID))
        let details = details(offer)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(details) { DetailRow(detail: $0) }
                }
                .textSelection(.enabled)
            }
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Model Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(rows: details.count))])
        .presentationDragIndicator(.visible)
    }

    private func details(_ offer: ModelOffer) -> [Detail] {
        let mention = mentioned.mention
        var details = [
            Detail(title: "Model", value: offer.name),
            Detail(title: "Provider", value: offer.source, icon: .agent(mention.agent)),
        ]
        if offer.model == nil { details.append(Detail(title: "Runs", value: offer.missing, icon: .symbol(.circleAlert))) }
        if let efforts = offer.efforts { details.append(Detail(title: "Reasoning", value: efforts, icon: .symbol(.gauge))) }
        if let contexts = offer.contexts { details.append(Detail(title: "Context", value: contexts, icon: .symbol(.layers))) }
        if let accounts = offer.accounts { details.append(Detail(title: "Accounts", value: accounts, icon: .symbol(.userRound))) }
        details.append(Detail(title: "Mention", value: mention.written, icon: .symbol(.code)))
        return details
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private func height(rows: Int) -> CGFloat {
        let line = (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
        let row = max(Self.rowMinimum, line + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row
    }
}
#endif
