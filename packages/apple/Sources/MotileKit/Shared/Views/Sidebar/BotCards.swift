import SwiftUI

/// What a bot is, beside its row in the sidebar, as a thread's card says what the thread is: its
/// face beside its name and what it is for, the model and effort it last ran with, its access, its
/// server, and the routine it runs or runs next. Its home folder is a name only Motile uses.
struct BotCard: View {
    @Environment(AppStore.self) private var store
    let botID: String

    var body: some View {
        if let bot = store.bot(botID) {
            card(bot, server: store.server(bot.serverID))
        }
    }

    private func card(_ bot: BotInfo, server: Server?) -> some View {
        InfoCard(title: bot.name, subtitle: bot.description.isEmpty ? nil : bot.description) {
            BotFace(bot: bot, size: .xxl, moving: true)
        } sections: {
            InfoSection { BotLines(bot: bot, server: server) }
            if let routine = BotLines.routine(of: bot) {
                InfoSection {
                    CardLine(text: routine) { Image(.repeat, size: ThreadCard.iconSize) }
                }
            }
        }
    }
}

/// A bot's lines in its cards: the model and effort it last ran with, its access, and its server.
struct BotLines: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    let server: Server?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            let ran = bot.chat.ran
            let proxied = server?.runsThroughGateway(ran.account, of: ran.agent) ?? false
            let pinned = server?.runsPinned(ran.account, of: ran.agent) ?? false
            let model = store.modelLabel(ran.model, account: ran.account, of: ran.agent, on: bot.serverID)
            CardLine(text: model, proxied: proxied, pinned: pinned) { AgentIcon(agent: ran.agent, size: ThreadCard.iconSize) }
            if let effort = store.effort(ran.effort, of: ran.model, account: ran.account, of: ran.agent, on: bot.serverID) {
                CardLine(text: ComposerView.effortLabel(effort)) {
                    Image(ComposerView.effortSymbol(effort), size: ThreadCard.iconSize)
                }
            }
            CardLine(text: bot.access.label) { Image(bot.access.symbol, size: ThreadCard.iconSize) }
            if let server {
                CardLine(text: server.shortName) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
            }
        }
    }

    /// "Running Daily digest" while a routine runs, else the one that runs next.
    static func routine(of bot: BotInfo) -> String? {
        if bot.running, let working = bot.working { return "Running \(working)" }
        return BotFacts.nextRoutine(of: bot)
    }
}

/// What a group chat is, beside its row in the sidebar: its bots in the order they answer, and
/// its server.
struct GroupCard: View {
    /// The most bots it lists by name.
    private static let shown = 5
    static let closedNote = "Fewer than two bots are left, so it can only be read."
    @Environment(AppStore.self) private var store
    let groupID: String

    var body: some View {
        if let group = store.group(groupID) {
            InfoCard(title: group.title) {
                InfoSection {
                    ForEach(group.faces.prefix(Self.shown)) { face in
                        CardLine(text: face.name) { BotFace(drawing: face.drawing, color: face.color, size: ThreadCard.iconSize) }
                    }
                    if group.faces.count > Self.shown {
                        CardLine(text: "\(group.faces.count - Self.shown) more") { Image(.users, size: ThreadCard.iconSize) }
                    }
                    if group.closed {
                        CardLine(text: Self.closedNote, wraps: true) {
                            Image(.lock, size: ThreadCard.iconSize)
                        }
                    }
                    if let server = store.server(group.serverID) {
                        CardLine(text: server.shortName) { Image(server.icon.symbol, size: ThreadCard.iconSize) }
                    }
                }
            }
        }
    }
}
