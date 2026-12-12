import SwiftUI

/// What a model's chip opens on the Mac: the model with its agent's logo, what the server runs it
/// with, and the mention that names it, to copy.
struct ModelCard: View {
    @Environment(AppStore.self) private var store
    let mention: ModelMention
    /// The server of the thread the message is in.
    let serverID: String

    var body: some View {
        let offer = ModelOffer(mention, on: store.server(serverID))
        VStack(alignment: .leading, spacing: 12) {
            header(offer)
            VStack(alignment: .leading, spacing: 8) {
                if offer.model == nil {
                    CardLine(text: offer.missing, wraps: true) {
                        Image(.circleAlert, size: ThreadCard.iconSize)
                    }
                }
                if let efforts = offer.efforts {
                    CardLine(text: efforts, wraps: true) { Image(.gauge, size: ThreadCard.iconSize) }
                }
                if let contexts = offer.contexts {
                    CardLine(text: contexts + " context", wraps: true) { Image(.layers, size: ThreadCard.iconSize) }
                }
                if let accounts = offer.accounts {
                    CardLine(text: accounts, wraps: true) { Image(.userRound, size: ThreadCard.iconSize) }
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

    private func header(_ offer: ModelOffer) -> some View {
        HStack(spacing: 10) {
            AgentIcon(agent: mention.agent, size: .lg)
                .frame(width: Self.logoBox, height: Self.logoBox)
                .background(Color.themeBackgroundSecondary, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text(offer.name)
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
}

/// What the server of a thread makes of a model a message names: its name, and the efforts,
/// context windows and accounts it runs it with, each nil where there is nothing to say.
struct ModelOffer {
    let model: ModelInfo?
    let name: String
    let efforts: String?
    let contexts: String?
    /// The accounts that run it, when its agent has more than one.
    let accounts: String?
    /// What says the server doesn't run it.
    let missing: String

    init(_ mention: ModelMention, on server: Server?) {
        let offers = server?.models.filter { $0.agent == mention.agent && $0.named(mention.id) } ?? []
        let model = offers.first
        self.model = model
        name = model?.name ?? mention.id
        efforts = model.flatMap { $0.efforts.isEmpty ? nil : $0.efforts.map(ComposerView.effortLabel).joined(separator: ", ") }
        contexts = model.flatMap { $0.contexts.count > 1 ? $0.contexts.map(\.label).joined(separator: " or ") : nil }
        let accounts = server.map { $0.accounts(of: mention.agent) } ?? []
        let running = accounts.filter { account in offers.contains { $0.runs(under: account) } }.map(\.name)
        self.accounts = accounts.count > 1 && !running.isEmpty ? running.joined(separator: ", ") : nil
        missing = "\(server?.shortName ?? "This server") doesn't run it"
    }
}

/// A model a message names, with the server of the thread it is in, which its sheet shows.
struct MentionedModel: Identifiable, Equatable {
    let mention: ModelMention
    let serverID: String

    var id: String { serverID + "/" + mention.written }
}
