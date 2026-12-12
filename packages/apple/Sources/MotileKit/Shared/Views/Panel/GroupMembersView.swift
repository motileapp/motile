import SwiftUI

/// A group chat's bots, in the order they answer; a click opens one's own chat.
struct GroupMembersSurface: View {
    @Environment(AppStore.self) private var store
    let group: GroupInfo

    var body: some View {
        VStack(spacing: 0) {
            PanelBar {
                Text(group.faces.count == 1 ? "1 member" : "\(group.faces.count) members")
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeMutedForeground)
                Spacer(minLength: 4)
                ActionButton(icon: .pencil, help: "Change the members") { store.openGroupSettings(group) }
            }
            if group.faces.isEmpty {
                PanelMessage(text: "No bots are left in this group chat.")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(group.faces) { face in
                            MemberRow(face: face, bot: store.bot(face.botID), speaking: group.speakingName == face.name) {
                                guard let bot = store.bot(face.botID) else { return }
                                store.select(.thread(bot.chatID))
                            }
                        }
                    }
                    .padding(.horizontal, 6)
                    .padding(.vertical, 6)
                }
            }
        }
    }
}

/// A member: its face, its name, and what it is for, or that it answers now.
private struct MemberRow: View {
    let face: GroupFace
    let bot: BotInfo?
    let speaking: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                BotFace(drawing: face.drawing, color: face.color, size: .xl)
                VStack(alignment: .leading, spacing: 2) {
                    Text(face.name)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                    if let detail {
                        Text(detail)
                            .font(.ui(.xs))
                            .foregroundStyle(speaking ? Color.themeProcess : Color.themeMutedForeground)
                    }
                }
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .accessibilityLabel(face.name)
    }

    private var detail: String? {
        if speaking { return "Answering" }
        guard let description = bot?.description, !description.isEmpty else { return nil }
        return description
    }
}
