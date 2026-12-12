import SwiftUI

/// What a bot is, beside its row in the sidebar, as a thread's card says what the thread is: its
/// face beside its name and what it is for, the model, effort and access it runs with, its server,
/// and the routine it runs or runs next. Its home folder is a name only Motile uses.
struct BotCard: View {
    @Environment(AppStore.self) private var store
    let botID: String

    var body: some View {
        if let bot = store.bot(botID) {
            card(bot, server: store.server(bot.serverID))
        }
    }

    private func card(_ bot: BotInfo, server: Server?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: bot.description.isEmpty ? .center : .top, spacing: 10) {
                BotFace(bot: bot, size: .xxl, moving: true)
                VStack(alignment: .leading, spacing: 4) {
                    Text(bot.name)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                        .lineLimit(1)
                    if !bot.description.isEmpty {
                        Text(bot.description)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 10) {
                let proxied = server?.runsThroughGateway(bot.agentAccount, of: bot.agent) ?? false
                let pinned = server?.runsPinned(bot.agentAccount, of: bot.agent) ?? false
                let model = store.modelLabel(bot.model, account: bot.agentAccount, of: bot.agent, on: bot.serverID)
                CardLine(text: model, proxied: proxied, pinned: pinned) { AgentIcon(agent: bot.agent, size: ThreadCard.iconSize) }
                if let effort = effort(of: bot, on: server) {
                    CardLine(text: ComposerView.effortLabel(effort)) {
                        Image(ComposerView.effortSymbol(effort), size: ThreadCard.iconSize)
                    }
                }
                CardLine(text: bot.access.label) { Image(bot.access.symbol, size: ThreadCard.iconSize) }
                if let server {
                    CardLine(text: server.shortName) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
                }
            }
            .padding(.top, 10)
            if let routine = routine(of: bot) {
                ThemeDivider()
                    .padding(.vertical, 10)
                CardLine(text: routine) { Image(.repeat, size: ThreadCard.iconSize) }
            }
        }
        .padding(12)
        .dropdownCard()
    }

    /// The effort it runs at, the model's own when it has none, where the model its label names
    /// takes one; the one it was given while its server's models are not known.
    private func effort(of bot: BotInfo, on server: Server?) -> String? {
        let offered = server?.models.filter { $0.agent == bot.agent } ?? []
        guard let model = Server.model(bot.model, account: bot.agentAccount, among: offered) else {
            return bot.effort.flatMap { $0.isEmpty ? nil : $0 }
        }
        return model.efforts.isEmpty ? nil : BotSettingsDraft.effort(bot.effort ?? "", of: model)
    }

    /// "Running Daily digest" while a routine runs, else the one that runs next.
    private func routine(of bot: BotInfo) -> String? {
        if bot.running, let working = bot.working { return "Running \(working)" }
        return BotFacts.nextRoutine(of: bot)
    }
}

/// What a group chat is, beside its row in the sidebar: its bots in the order they answer, and
/// its server.
struct GroupCard: View {
    /// The most bots it lists by name.
    private static let shown = 5
    @Environment(AppStore.self) private var store
    let groupID: String

    var body: some View {
        if let group = store.group(groupID) {
            VStack(alignment: .leading, spacing: 0) {
                Text(group.title)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(group.faces.prefix(Self.shown)) { face in
                        CardLine(text: face.name) { BotFace(drawing: face.drawing, color: face.color, size: ThreadCard.iconSize) }
                    }
                    if group.faces.count > Self.shown {
                        CardLine(text: "\(group.faces.count - Self.shown) more") { Image(.users, size: ThreadCard.iconSize) }
                    }
                    if group.closed {
                        CardLine(text: "Fewer than two bots are left, so it can only be read.", wraps: true) {
                            Image(.lock, size: ThreadCard.iconSize)
                        }
                    }
                    if let server = store.server(group.serverID) {
                        CardLine(text: server.shortName) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
                    }
                }
                .padding(.top, 10)
            }
            .padding(12)
            .dropdownCard()
        }
    }
}
