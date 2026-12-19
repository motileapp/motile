import SwiftUI

/// What a server group's chip opens on the Mac: the group with its icon, and each of its servers
/// with its icon and how it is, scrolling where the window is too short.
struct ServerGroupCard: View {
    static let kind = "Server Group"

    @Environment(AppStore.self) private var store
    let group: ServerLinks.Group

    var body: some View {
        Hugging(widths: Self.widths) {
            InfoCard(title: store.label(of: group), subtitle: Self.kind) {
                Image(group.symbol, size: .xxl)
                    .foregroundStyle(Color.themeForeground)
            } sections: {
                InfoSection(scrolls: true) {
                    ForEach(store.members(of: group)) { server in
                        CardLine(text: "\(server.shortName) · \(server.groupLine)") {
                            ServerSymbol(server: server, size: ThreadCard.iconSize)
                        }
                    }
                }
            }
        }
    }

    private static let widths: ClosedRange<CGFloat> = 160...ThreadCard.maxWidth
}

/// Lays the card out as wide as what it holds, within `widths`, and as tall as it is offered.
private struct Hugging: Layout {
    let widths: ClosedRange<CGFloat>

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let card = subviews.first else { return .zero }
        let natural = card.sizeThatFits(.unspecified).width
        let width = min(max(natural, widths.lowerBound), widths.upperBound, proposal.width ?? .infinity)
        return card.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

extension AppStore {
    /// The group's servers the client knows, in its order.
    func members(of group: ServerLinks.Group) -> [Server] {
        group.members.compactMap { server($0) }
    }
}

extension Server {
    /// How a group's card says the server is: its system while it answers, else why it doesn't.
    var groupLine: String {
        switch state {
        case .connected: machine?.os ?? "Online"
        case .connecting: "Connecting"
        case .disconnected: "Offline"
        case .refused: "Refused"
        case .off: offLabel
        case .clientOutdated: "App outdated"
        case .serverOutdated: "Outdated"
        }
    }
}
