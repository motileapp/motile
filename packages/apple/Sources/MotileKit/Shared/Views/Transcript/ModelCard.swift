import SwiftUI

/// What a model's chip opens: the model with its agent's logo, what the server runs it with, and
/// the mention that names it, to copy.
struct ModelCard: View {
    @Environment(AppStore.self) private var store
    let mention: ModelMention
    /// The server of the thread the message is in.
    let serverID: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            let offers = store.server(serverID)?.models.filter { $0.agent == mention.agent && $0.named(mention.id) } ?? []
            header(offers.first)
            VStack(alignment: .leading, spacing: 8) {
                if let model = offers.first {
                    details(model, offers: offers)
                } else {
                    CardLine(text: "\(store.server(serverID)?.shortName ?? "This server") doesn't run it", wraps: true) {
                        Image(.circleAlert, size: ThreadCard.iconSize)
                    }
                }
                CardLine(text: mention.written, middle: true) {
                    Image(.code, size: ThreadCard.iconSize)
                }
            }
        }
        .padding(12)
        .frame(width: Self.width, alignment: .leading)
        .dropdownCard()
    }

    private static let width: CGFloat = scaled(300)

    private func header(_ model: ModelInfo?) -> some View {
        HStack(spacing: 10) {
            AgentIcon(agent: mention.agent, size: .lg)
                .frame(width: Self.logoBox, height: Self.logoBox)
                .background(Color.themeBackgroundSecondary, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text(model?.name ?? mention.id)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Text(mention.agent.name)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
    }

    private static let logoBox: CGFloat = scaled(32)

    @ViewBuilder private func details(_ model: ModelInfo, offers: [ModelInfo]) -> some View {
        if !model.efforts.isEmpty {
            CardLine(text: model.efforts.map(ComposerView.effortLabel).joined(separator: ", "), wraps: true) {
                Image(.gauge, size: ThreadCard.iconSize)
            }
        }
        if model.contexts.count > 1 {
            CardLine(text: model.contexts.map(\.label).joined(separator: " or ") + " context", wraps: true) {
                Image(.layers, size: ThreadCard.iconSize)
            }
        }
        let accounts = accountNames(offers)
        if !accounts.isEmpty {
            CardLine(text: accounts.joined(separator: ", "), wraps: true) {
                Image(.userRound, size: ThreadCard.iconSize)
            }
        }
    }

    /// The accounts on the server that run it, when its agent has more than one.
    private func accountNames(_ offers: [ModelInfo]) -> [String] {
        guard let server = store.server(serverID), server.accounts(of: mention.agent).count > 1 else { return [] }
        return server.accounts(of: mention.agent).filter { account in offers.contains { $0.runs(under: account) } }.map(\.name)
    }
}
