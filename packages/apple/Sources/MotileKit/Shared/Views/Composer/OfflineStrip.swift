import SwiftUI

/// Above the composer of a thread whose agent was at work when its server went out of reach: what
/// the transcript shows is how the thread last was, not what it does now.
struct OfflineStrip: View {
    static let detail = "This is the last known state."
    private static let title = (font: PlatformFont.ui(.sm, weight: .medium), lineHeight: PickText.detail.lineHeight)

    let server: Server?

    var body: some View {
        HStack(alignment: .top, spacing: PickText.gap) {
            Image(.power, size: .sm)
                .foregroundStyle(Color.themeMutedForeground)
                .frame(height: Self.title.lineHeight)
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .lines(Self.title.lineHeight, font: Self.title.font)
                    .foregroundStyle(Color.themeForeground)
                Text(detail)
                    .lines(PickText.detail.lineHeight, font: PickText.detail.font)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            .tooltip("\(title). \(detail)")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .modifier(ComposerStrip(edge: .top, height: nil))
    }

    private var title: String {
        "\(server?.shortName ?? "Its server") is off"
    }

    private var detail: String {
        guard let since = server?.offlineSince else { return Self.detail }
        return "This is the last known state, as of \(Time.stamp(since))."
    }
}
