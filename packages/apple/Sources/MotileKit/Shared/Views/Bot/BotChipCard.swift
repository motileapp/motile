import SwiftUI

/// What a bot's sheet says of it on iOS: its name and what it is for, how it is, the model and effort it last ran with, its
/// access, its server and its next routine.
enum BotFacts {
    #if os(iOS)
    @MainActor static func details(of bot: BotInfo, store: AppStore) -> [Detail] {
        let ran = bot.chat.ran
        var details = [Detail(title: "Name", value: bot.name, icon: .bot(bot))]
        if !bot.description.isEmpty { details.append(Detail(title: "Description", value: bot.description, icon: .symbol(.info), isProse: true)) }
        details.append(state(of: bot))
        details.append(Detail(title: "Model", value: store.modelLabel(ran.model, account: ran.account, of: ran.agent, on: bot.serverID), icon: .agent(ran.agent)))
        if let effort = store.effort(ran.effort, of: ran.model, account: ran.account, of: ran.agent, on: bot.serverID) {
            details.append(Detail(title: "Reasoning", value: ComposerView.effortLabel(effort), icon: .symbol(ComposerView.effortSymbol(effort))))
        }
        details.append(Detail(title: "Access", value: bot.access.label, icon: .symbol(bot.access.symbol)))
        if let server = store.server(bot.serverID) {
            details.append(Detail(title: "Server", value: server.shortName, icon: .symbol(server.icon.symbol)))
        }
        if let next = nextRoutine(of: bot) { details.append(Detail(title: "Next", value: next, icon: .symbol(.repeat))) }
        return details
    }

    private static func state(of bot: BotInfo) -> Detail {
        if bot.isAsleep { return Detail(title: "State", value: "Resting", icon: .symbol(.moon)) }
        if bot.needsYou { return Detail(title: "State", value: "Needs you", icon: .symbol(.hand), tone: .themeWarning) }
        if bot.chat.monitoring { return Detail(title: "State", value: "Monitoring", icon: .symbol(.eye)) }
        guard bot.running else { return Detail(title: "State", value: "Idle", icon: .symbol(.circle)) }
        return Detail(title: "State", value: "Working", icon: .symbol(.circleDashed), tone: .themeProcess)
    }
    #endif

    /// "Check the deploys · Today at 9:00": the routine that runs soonest.
    static func nextRoutine(of bot: BotInfo) -> String? {
        let next = bot.routines.filter { $0.nextAt != nil && $0.nextText != nil }.min { $0.nextAt ?? 0 < $1.nextAt ?? 0 }
        guard let next, let text = next.nextText else { return nil }
        let when = text.hasPrefix("Next: ") ? String(text.dropFirst(6)) : text
        return "\(next.name) · \(when)"
    }
}

extension AppStore {
    /// Opens the bot's own chat, over a sidebar or a panel that covers it.
    func openChat(of bot: BotInfo) {
        chipBotID = nil
        show(.thread(bot.chatID))
        if rightPanel.coversThread { rightPanel.isOpen = false }
    }
}

#if os(macOS)
/// A bot's card, hung under its chip in a message, as a model's chip hangs the model's: its face,
/// name and what it is for, how it is, the lines of its sidebar card, its routine, and the way to
/// its chat.
struct BotChipCard: View {
    private static let width: CGFloat = 300

    @Environment(AppStore.self) private var store
    let botID: String

    var body: some View {
        if let bot = store.bot(botID) {
            InfoCard(title: bot.name, subtitle: bot.description.isEmpty ? "Bot" : bot.description, width: Self.width) {
                BotFace(bot: bot, size: .xxl, moving: true)
            } sections: {
                InfoSection {
                    state(of: bot)
                    BotLines(bot: bot, server: store.server(bot.serverID))
                }
                if let routine = BotLines.routine(of: bot) {
                    InfoSection {
                        CardLine(text: routine, wraps: true) { Image(.repeat, size: ThreadCard.iconSize) }
                    }
                }
                InfoSection {
                    ActionButton("Open Chat", icon: .messageSquare, fills: true) {
                        HungDropdown.shared.close()
                        store.openChat(of: bot)
                    }
                }
            }
        }
    }

    /// How the bot is, where it isn't simply idle: its routine's line says what it runs.
    @ViewBuilder private func state(of bot: BotInfo) -> some View {
        if bot.isAsleep {
            CardLine(text: "Resting") { Image(.moon, size: ThreadCard.iconSize) }
        } else if bot.needsYou {
            CardLine(text: "Needs you") { Image(.hand, size: ThreadCard.iconSize).foregroundStyle(Color.themeWarning) }
        }
    }
}
#else
/// A bot's sheet, from its chip in a message or its Details, as a model's chip opens the model's:
/// its name with its face, what it is for, what its card on the Mac says, and the way to its chat and its settings, as tall as what it shows.
struct BotChipSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let bot: BotInfo

    var body: some View {
        let details = BotFacts.details(of: bot, store: store)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(details) { DetailRow(detail: $0) }
                }
                Section {
                    Button { store.openChat(of: bot) } label: {
                        Label { Text("Open Chat") } icon: { Image(.messageSquare, size: .md) }
                    }
                    Button {
                        store.chipBotID = nil
                        store.openBotSettings(bot)
                    } label: {
                        Label { Text("Bot Settings") } icon: { Image(.settings, size: .md) }
                    }
                }
                .foregroundStyle(Color.themePrimary)
            }
            .listSectionSpacing(Self.sectionGap)
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Bot Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(rows: details.count + 2))])
        .presentationDragIndicator(.visible)
    }

    private var bodyLine: CGFloat {
        (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private func height(rows: Int) -> CGFloat {
        let row = max(Self.rowMinimum, bodyLine + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row + Self.sectionGap
    }
}
#endif
