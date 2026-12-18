import SwiftUI

/// What a bot's sheet says of it on iOS: how it is, the model, effort and access it runs with, its server and its next routine.
struct BotFacts {
    struct Row: Identifiable {
        let label: String
        let value: String
        let tone: Color
        var symbol: Symbol?

        var id: String { label }
    }

    let rows: [Row]

    @MainActor init(bot: BotInfo, store: AppStore) {
        var rows = [Row(label: "State", value: Self.state(of: bot), tone: Self.tone(of: bot))]
        rows.append(Row(label: "Model", value: store.modelLabel(bot.model, account: bot.agentAccount, of: bot.agent, on: bot.serverID), tone: .themeForeground))
        if let effort = store.effort(bot.effort, of: bot.model, account: bot.agentAccount, of: bot.agent, on: bot.serverID) {
            rows.append(Row(label: "Reasoning", value: ComposerView.effortLabel(effort), tone: .themeForeground))
        }
        rows.append(Row(label: "Access", value: bot.access.label, tone: .themeForeground))
        if let server = store.server(bot.serverID) {
            rows.append(Row(label: "Server", value: server.shortName, tone: .themeForeground, symbol: server.icon.symbol))
        }
        if let next = Self.nextRoutine(of: bot) { rows.append(Row(label: "Next", value: next, tone: .themeForeground)) }
        self.rows = rows
    }

    private static func state(of bot: BotInfo) -> String {
        if bot.isAsleep { return "Resting" }
        if bot.needsYou { return "Needs you" }
        guard bot.running else { return "Idle" }
        return bot.working.map { "Running \($0)" } ?? "Working"
    }

    private static func tone(of bot: BotInfo) -> Color {
        if bot.isAsleep { return .themeMutedForeground }
        if bot.needsYou { return .themeWarning }
        return bot.running ? .themeProcess : .themeForeground
    }

    /// "Check the deploys · today at 9:00": the routine that runs soonest.
    static func nextRoutine(of bot: BotInfo) -> String? {
        let next = bot.routines.filter { $0.nextAt != nil && $0.nextText != nil }.min { $0.nextAt ?? 0 < $1.nextAt ?? 0 }
        guard let next, let text = next.nextText else { return nil }
        let when = text.hasPrefix("Next: ") ? String(text.dropFirst(6)) : text
        return "\(next.name) · \(when)"
    }
}

extension AppStore {
    /// Opens the bot's own chat from its chip.
    func openChat(of bot: BotInfo) {
        chipBotID = nil
        select(.thread(bot.chatID))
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
/// its name in the bar with what it is for under it (under its facts before iOS 26), what its card on
/// the Mac says, and the way to its chat and its settings, as tall as what it shows.
struct BotChipSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    private static let valueGap: CGFloat = 16
    private static let valueIconGap: CGFloat = 6

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let bot: BotInfo

    var body: some View {
        let facts = BotFacts(bot: bot, store: store)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(facts.rows) { row in
                        HStack(spacing: Self.valueGap) {
                            Text(row.label).layoutPriority(1)
                            Spacer(minLength: 0)
                            HStack(spacing: Self.valueIconGap) {
                                if let symbol = row.symbol { Image(symbol, size: .md) }
                                Text(row.value).lineLimit(1)
                            }
                            .foregroundStyle(row.tone)
                        }
                    }
                } footer: {
                    if !BarSubtitle.shown && !bot.description.isEmpty { Text(bot.description) }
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
            .navigationTitle(bot.name)
            .barSubtitle(bot.description)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(rows: facts.rows.count + 2))])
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
