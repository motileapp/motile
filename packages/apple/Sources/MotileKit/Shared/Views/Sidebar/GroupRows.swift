import SwiftUI

/// An awake group chat among the active threads, as a bot's row is: its members' faces overlapped
/// beside both lines, its title, and who said what last.
struct GroupRow: View, Equatable {
    @Environment(AppStore.self) private var store
    let group: GroupInfo
    let selected: Bool
    /// The keys that open it, while they are held.
    var jump: String?
    var open: (Selection) -> Void = { _ in }
    @State private var hovering = false

    static func == (one: GroupRow, other: GroupRow) -> Bool {
        one.group == other.group && one.selected == other.selected && one.jump == other.jump
    }

    var body: some View {
        HStack(spacing: 10) {
            GroupFaces(faces: group.faces, size: .xxl)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 6) {
                    Text(group.title)
                        .font(.ui(.sm, weight: .medium))
                        .lineLimit(1)
                        .rowText()
                        .layoutPriority(1)
                    Spacer(minLength: 6)
                    trailing
                }
                .frame(height: scaled(22))
                .offset(y: BotRow.lineTuck)
                Text(group.speakingName.map { "\($0) is answering" } ?? (group.preview.isEmpty ? "Group chat" : group.preview))
                    .font(.ui(.xs))
                    .chatPreviewText(unread: group.unread)
                    .lineLimit(1)
                    .frame(height: scaled(18))
                    .offset(y: -BotRow.lineTuck)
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
        .button(.highlight(radius: Radius.md, selected: selected, inset: rowMargin, hovered: hovering, opaque: true)) { open(.thread(group.chatID)) }
        #endif
        .onHover { hovering = $0 }
        #if os(macOS)
        .contextMenu { RowActionItems(groups: store.groupActions(for: group)) }
        #endif
    }

    @ViewBuilder private var trailing: some View {
        #if os(macOS)
        if let jump {
            KeyCaps([jump])
                .foregroundStyle(Color.themeForeground)
                .padding(.trailing, ThreadRow.lineInset - ThreadRow.sidePadding)
        } else if hovering && !group.outOfReach {
            ActionButton("Rest", icon: .check, variant: .ghost, size: .small, symbolSize: ControlSize.small.smallSymbol) {
                store.sleep(group, fromSidebar: true)
            }
            .fixedSize()
            .firstLineButton(lowered: BotRow.lineTuck)
        } else {
            BotStatus(group: group)
        }
        #else
        BotStatus(group: group)
        #endif
    }
}

/// A group chat that works or sleeps: one quiet line with its faces, its title and who answers.
struct SlimGroupRow: View, Equatable {
    @Environment(AppStore.self) private var store
    let group: GroupInfo
    let selected: Bool
    var jump: String?
    var open: (Selection) -> Void = { _ in }
    @State private var hovering = false

    static func == (one: SlimGroupRow, other: SlimGroupRow) -> Bool {
        one.group == other.group && one.selected == other.selected && one.jump == other.jump
    }

    var body: some View {
        HStack(spacing: 7) {
            GroupFaces(faces: group.faces, size: .md)
            HStack(spacing: 0) {
                Text(group.title)
                    .fontWeight(group.isAsleep ? .regular : .medium)
                    .rowText()
                    .layoutPriority(1)
                if let speaking = group.speakingName, !group.isAsleep {
                    Text(" · \(speaking)")
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
            }
            .font(.ui(.sm))
            .lineLimit(1)
            Spacer(minLength: 6)
            if let jump {
                SlimJumpHint(keys: jump)
            } else if group.isAsleep {
                Text(Time.ago(group.asleepAt ?? group.createdAt, now: AgoClock.shared.now))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .fixedSize()
                    .opacity(hovering ? 0 : 1)
            } else {
                BotStatus(group: group)
            }
        }
        .padding(.horizontal, sidebarRowPadding)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .overlay(alignment: .trailing) {
            if jump == nil && group.isAsleep {
                ActionButton(icon: .undo2, help: "Wake", size: .inset) { store.wake(group) }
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
            open(.thread(group.chatID))
        }
        #endif
        .onHover { hovering = $0 }
        #if os(macOS)
        .contextMenu { RowActionItems(groups: store.groupActions(for: group)) }
        #endif
    }
}
