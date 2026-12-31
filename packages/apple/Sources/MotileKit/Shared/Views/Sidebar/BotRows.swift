import SwiftUI

/// An awake bot among the active threads: its face beside both lines, its name and what it is up
/// to on the first, what it said last on the second. It is redrawn only when what it shows changes.
struct BotRow: View, Equatable {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    let selected: Bool
    /// The keys that open it, while they are held.
    var jump: String?
    var open: (Selection) -> Void = { _ in }
    @State private var hovering = false

    /// How tall the row is, without the gap around it: as tall as what the search finds.
    static let height = SearchResultRow.height
    /// How far each of its lines moves toward the other, from where a thread's row has them.
    static let lineTuck: CGFloat = 1

    static func == (one: BotRow, other: BotRow) -> Bool {
        one.bot == other.bot && one.selected == other.selected && one.jump == other.jump
    }

    var body: some View {
        HStack(spacing: 10) {
            BotFace(bot: bot, size: .xxl, moving: true)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 6) {
                    Text(bot.name)
                        .font(.ui(.sm, weight: .medium))
                        .lineLimit(1)
                        .rowText()
                        .layoutPriority(1)
                    Spacer(minLength: 6)
                    trailing
                }
                .frame(height: scaled(22))
                .offset(y: Self.lineTuck)
                Text(bot.preview.isEmpty ? "Bot" : bot.preview)
                    .font(.ui(.xs))
                    .chatPreviewText(unread: bot.unread)
                    .lineLimit(1)
                    .frame(height: scaled(18))
                    .offset(y: -Self.lineTuck)
            }
        }
        .padding(.horizontal, ThreadRow.sidePadding)
        .padding(.top, ThreadRow.topPadding)
        .padding(.bottom, ThreadRow.bottomPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(rowMargin)
        #if os(macOS)
        .contentShape(Rectangle())
        .hoverHighlight(radius: Radius.md, selected: selected, inset: rowMargin, hovered: hovering, opaque: true)
        #else
        .button(.highlight(radius: Radius.md, selected: selected, inset: rowMargin, hovered: hovering, opaque: true)) { open(.thread(bot.chatID)) }
        #endif
        .onHover { hovering = $0 }
        #if os(macOS)
        .contextMenu { RowActionItems(groups: store.botActions(for: bot)) }
        #endif
    }

    @ViewBuilder private var trailing: some View {
        #if os(macOS)
        if let jump {
            KeyCaps([jump])
                .foregroundStyle(Color.themeForeground)
                .padding(.trailing, ThreadRow.lineInset - ThreadRow.sidePadding)
        } else if hovering && !bot.deleting && !bot.outOfReach {
            ActionButton("Rest", icon: .check, variant: .ghost, size: .small, symbolSize: ControlSize.small.smallSymbol) {
                store.sleep(bot, fromSidebar: true)
            }
            .fixedSize()
            .firstLineButton(lowered: Self.lineTuck)
        } else {
            BotStatus(bot: bot)
        }
        #else
        BotStatus(bot: bot)
        #endif
    }
}

/// A bot that works or sleeps: one quiet line with its face, its name and the routine it runs, and
/// how long it has been working or asleep. A sleeping one is woken from its row.
struct SlimBotRow: View, Equatable {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    let selected: Bool
    var jump: String?
    var open: (Selection) -> Void = { _ in }
    @State private var hovering = false

    static func == (one: SlimBotRow, other: SlimBotRow) -> Bool {
        one.bot == other.bot && one.selected == other.selected && one.jump == other.jump
    }

    var body: some View {
        HStack(spacing: 7) {
            BotFace(bot: bot, size: .md, moving: true)
            HStack(spacing: 0) {
                Text(bot.name)
                    .fontWeight(bot.isAsleep ? .regular : .medium)
                    .rowText()
                    .layoutPriority(1)
                if let working = bot.working, !bot.isAsleep {
                    Text(" · \(working)")
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
            }
            .font(.ui(.sm))
            .lineLimit(1)
            Spacer(minLength: 6)
            if let jump {
                SlimJumpHint(keys: jump)
            } else if bot.isAsleep && !bot.deleting {
                Text(Time.ago(bot.asleepAt ?? bot.createdAt, now: AgoClock.shared.now))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .fixedSize()
                    .opacity(hovering ? 0 : 1)
            } else {
                BotStatus(bot: bot)
            }
        }
        .padding(.horizontal, sidebarRowPadding)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .overlay(alignment: .trailing) {
            if jump == nil && bot.isAsleep && !bot.deleting {
                ActionButton(icon: .undo2, help: "Wake", size: .inset) { store.wake(bot) }
                    .padding(.trailing, ControlSize.insetMargin)
                    .opacity(hovering ? 1 : 0)
                    .allowsHitTesting(hovering)
            }
        }
        .padding(rowMargin)
        #if os(macOS)
        .contentShape(Rectangle())
        .hoverHighlight(radius: Radius.md, selected: selected, inset: rowMargin, hovered: hovering, opaque: true)
        #else
        .button(.highlight(radius: Radius.md, selected: selected, inset: rowMargin, hovered: hovering, opaque: true)) {
            open(.thread(bot.chatID))
        }
        #endif
        .onHover { hovering = $0 }
        #if os(macOS)
        .contextMenu { RowActionItems(groups: store.botActions(for: bot)) }
        #endif
    }
}

extension View {
    /// What a bot or a group chat said last: as bright as its name until it is read, quieter after.
    @ViewBuilder func chatPreviewText(unread: Bool) -> some View {
        if unread {
            rowText()
        } else {
            foregroundStyle(Color.themeMutedStrongerForeground)
        }
    }
}

/// What a bot or a group chat is up to: it needs the user, works, was stopped, or else how long ago
/// it last said something, with a dot while that is unread.
struct BotStatus: View {
    let needsYou: Bool
    let deleting: Bool
    let chat: ThreadInfo
    let muted: Bool
    let unread: Bool
    let lastAt: Double?

    init(bot: BotInfo) {
        (needsYou, deleting, chat, muted, unread, lastAt) = (bot.needsYou, bot.deleting, bot.chat, bot.muted, bot.unread, bot.lastAt)
    }

    init(group: GroupInfo) {
        (needsYou, deleting, chat, muted, unread, lastAt) = (group.needsYou, false, group.chat, group.muted, group.unread, group.lastAt)
    }

    var body: some View {
        if needsYou && !deleting {
            HStack(spacing: 3) {
                Image(.hand, size: .sm)
                Text("Needs you")
                    .font(.ui(.xs, weight: .medium))
            }
            .foregroundStyle(Color.themeWarning)
            .fixedSize()
        } else if deleting || chat.working || chat.monitoring || chat.interruption != nil {
            ThreadStatus(thread: chat)
        } else {
            HStack(spacing: 5) {
                if muted {
                    Image(.bellOff, size: .sm)
                        .tooltip("Muted")
                }
                if unread {
                    Circle()
                        .fill(Color.themeSuccess)
                        .frame(width: 6, height: 6)
                }
                if let lastAt {
                    Text(Time.ago(lastAt, now: AgoClock.shared.now))
                        .font(.ui(.xs))
                }
            }
            .foregroundStyle(Color.themeMutedStrongerForeground)
            .fixedSize()
        }
    }
}
