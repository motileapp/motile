import SwiftUI

/// What an empty chat shows in its middle: who is in it and how to start, until its first message.
struct ChatWelcome: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        if let group = store.selectedGroup {
            welcome(title: group.title, hint: "Message everyone, or @mention one of them") {
                HStack(spacing: -PlatformImage.symbolSide(.hero) * 0.3) {
                    ForEach(group.faces) { face in
                        BotFace(drawing: face.drawing, color: face.color, size: .hero)
                            .padding(PlatformImage.symbolSide(.hero) * 0.08)
                            .background(Circle().fill(Color.themeBackground))
                    }
                }
            }
        } else if let bot = store.selectedBot {
            let hint = bot.running ? "\(bot.name) says hello in a moment" : "Message \(bot.name) to start"
            welcome(title: bot.name, detail: bot.description, hint: hint) {
                BotFace(bot: bot, size: .hero, moving: true)
            }
        }
    }

    private func welcome<Faces: View>(title: String, detail: String = "", hint: String, @ViewBuilder faces: () -> Faces) -> some View {
        VStack(spacing: 12) {
            faces()
                .padding(.bottom, 4)
            Text(title)
                .font(.ui(.lg, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
            if !detail.isEmpty {
                Text(detail)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Text(hint)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedStrongerForeground)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .allowsHitTesting(false)
    }
}
