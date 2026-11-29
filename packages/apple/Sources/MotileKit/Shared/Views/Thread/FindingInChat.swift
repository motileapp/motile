import SwiftUI

/// Under the top bar while Show in Chat looks for its row, once that takes a moment, as long
/// threads do. As tall as the transcript's round buttons, where the way to the top is.
struct FindingInChat: View {
    @Environment(AppStore.self) private var store

    private static let height = TranscriptView.jumpButtonSide

    var body: some View {
        ZStack {
            if store.showsFinding {
                HStack(spacing: 4) {
                    Spinner(size: ControlSize.regular.symbol)
                    Text("Finding in chat")
                        .font(.ui(.sm))
                }
                .foregroundStyle(Color.themeForeground)
                .padding(.leading, (Self.height - PlatformImage.symbolSide(ControlSize.regular.symbol)) / 2)
                .padding(.trailing, Self.height / 2)
                .frame(height: Self.height)
                .background(Capsule().fill(Color.themePopover))
                .overlay(Capsule().strokeBorder(Color.themeBorderPopover, lineWidth: 1))
                .shadow(.lg, .shadowStronger)
                .environment(\.surface, .popover)
                .appearing(.opacity.combined(with: .offset(y: -6)))
            }
        }
        .padding(.top, TranscriptView.jumpButtonGap)
        .animation(.easeOut(duration: 0.15), value: store.showsFinding)
    }
}
