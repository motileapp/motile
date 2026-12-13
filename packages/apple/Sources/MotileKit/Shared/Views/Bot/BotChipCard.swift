import SwiftUI

/// What an @mention's chip of a bot says of it: how it is, its model and its next routine.
struct BotFacts {
    struct Row: Identifiable {
        let label: String
        let value: String
        let tone: Color

        var id: String { label }
    }

    let rows: [Row]

    @MainActor init(bot: BotInfo, store: AppStore) {
        var rows = [Row(label: "State", value: Self.state(of: bot), tone: Self.tone(of: bot))]
        rows.append(Row(label: "Model", value: store.modelLabel(bot.model, account: bot.agentAccount, of: bot.agent, on: bot.serverID), tone: .themeForeground))
        if let access = store.server(bot.serverID)?.access, !access.controlsText.isEmpty {
            rows.append(Row(label: "Controls", value: access.controlsText, tone: .themeForeground))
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
/// A bot's card, hung under its chip in a message: its face, name and what it is for, how it is,
/// the way to its chat, and its settings in the corner.
struct BotChipCard: View {
    private static let width: CGFloat = 300
    private static let edge: CGFloat = 14
    /// The settings button's room from the top and the side, where its corners follow the card's.
    private static let cornerInset = DropdownList.padding

    @Environment(AppStore.self) private var store
    let botID: String

    var body: some View {
        if let bot = store.bot(botID) {
            VStack(alignment: .leading, spacing: 0) {
                header(bot)
                    .padding(.leading, Self.edge)
                    .padding(.vertical, Self.edge)
                    .padding(.trailing, Self.cornerInset + ControlSize.regular.height + 8)
                Rectangle()
                    .fill(Color.themeBorderPopover)
                    .frame(height: 1)
                VStack(spacing: 8) {
                    ForEach(BotFacts(bot: bot, store: store).rows) { row in
                        HStack(spacing: 8) {
                            Text(row.label)
                                .foregroundStyle(Color.themeMutedForeground)
                            Spacer(minLength: 8)
                            Text(row.value)
                                .fontWeight(.medium)
                                .foregroundStyle(row.tone)
                        }
                        .font(.ui(.sm))
                        .lineLimit(1)
                    }
                }
                .padding(Self.edge)
                ActionButton("Open Chat", icon: .messageSquare, variant: .primary, fills: true) {
                    HungDropdown.shared.close()
                    store.openChat(of: bot)
                }
                .padding(.horizontal, Self.edge)
                .padding(.bottom, Self.edge)
            }
            .overlay(alignment: .topTrailing) {
                ActionButton(icon: .slidersHorizontal, help: "\(bot.name)'s settings") {
                    HungDropdown.shared.close()
                    store.openBotSettings(bot)
                }
                .padding(Self.cornerInset)
            }
            .frame(width: Self.width, alignment: .leading)
            .dropdownCard()
        }
    }

    private func header(_ bot: BotInfo) -> some View {
        HStack(alignment: .top, spacing: 10) {
            BotFace(bot: bot, size: .xxl, moving: true)
            VStack(alignment: .leading, spacing: 2) {
                Text(bot.name)
                    .font(.ui(.sm, weight: .semibold))
                    .foregroundStyle(bot.color.color)
                Text(bot.description.isEmpty ? "Bot" : bot.description)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}
#else
/// A bot's sheet, from its chip in a message, as a model's chip opens the model's: its face and
/// name in the bar, what it is for under it, how it is, and the way to its chat and its settings,
/// as tall as what it shows.
struct BotChipSheet: View {
    private static let listMargin: CGFloat = 24
    private static let sectionGap: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    private static let valueGap: CGFloat = 16
    /// What it is for stands under the bar as plain words, not in a box.
    private static let descriptionInsets = EdgeInsets(top: 0, leading: 20, bottom: 0, trailing: 20)
    /// The list's sides and the description's insets, which the description is measured inside.
    private static let sides: CGFloat = 2 * 20 + 2 * 20

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    let bot: BotInfo

    var body: some View {
        let facts = BotFacts(bot: bot, store: store)
        NavigationStack {
            SettingsList {
                if !bot.description.isEmpty {
                    Section {
                        Text(bot.description)
                            .foregroundStyle(Color.themeMutedForeground)
                            .frame(maxWidth: .infinity)
                            .multilineTextAlignment(.center)
                            .listRowInsets(Self.descriptionInsets)
                            .listRowBackground(Color.clear)
                    }
                }
                Section {
                    ForEach(facts.rows) { row in
                        HStack(spacing: Self.valueGap) {
                            Text(row.label).layoutPriority(1)
                            Spacer(minLength: 0)
                            Text(row.value)
                                .lineLimit(1)
                                .foregroundStyle(row.tone)
                        }
                    }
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
            .navigationTitle(bot.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                SheetTitle(title: bot.name) { BotFace(bot: bot, size: .md, moving: true) }
            }
        }
        .presentationDetents([.height(height(rows: facts.rows.count + 2))])
        .presentationDragIndicator(.visible)
    }

    private var bodyLine: CGFloat {
        (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
    }

    /// As tall as its list, known before it opens, as the model's sheet is.
    private func height(rows: Int) -> CGFloat {
        let row = max(Self.rowMinimum, bodyLine + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row + Self.sectionGap + description
    }

    private var description: CGFloat {
        guard !bot.description.isEmpty else { return 0 }
        let width = (UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first?.bounds.width ?? 390) - Self.sides
        let text = (bot.description as NSString).boundingRect(
            with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin],
            attributes: [.font: UIFont.preferredFont(forTextStyle: .body)], context: nil
        )
        return max(Self.rowMinimum, (text.height * displayScale).rounded(.up) / displayScale) + Self.sectionGap
    }
}
#endif
