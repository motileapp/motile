import SwiftUI

/// Where the thread is about to go on, above the composer from when the user lets it move until it is
/// there: it waits for the turn to end, which the user needn't wait for, then it is on its way.
struct MovingStrip: View {
    @Environment(AppStore.self) private var store
    let thread: ThreadInfo
    let moving: MovingThread

    var body: some View {
        // Where the words don't fit beside the buttons, the buttons go under them.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 0) {
                words
                Spacer(minLength: 8)
                buttons
            }
            VStack(alignment: .trailing, spacing: 0) {
                words
                    .frame(maxWidth: .infinity, alignment: .leading)
                HStack(spacing: 0) { buttons }
            }
        }
        .modifier(ComposerStrip(edge: .top, height: nil))
    }

    private var words: some View {
        HStack(spacing: 7) {
            if moving.underWay {
                Spinner(size: .sm)
            } else {
                Image(.arrowRightLeft, size: .sm)
            }
            Text(moving.label)
                .font(.ui(.xs, weight: .medium))
                .lineLimit(1)
        }
        .foregroundStyle(Color.themeProcess)
        .padding(.horizontal, 14)
        .frame(height: ComposerStrip.height)
    }

    @ViewBuilder private var buttons: some View {
        if !moving.underWay {
            ActionButton("Keep Here", help: "Don't move the thread", variant: .ghost, margin: ComposerStrip.ghostMiddleMargin) {
                store.keepHere(thread)
            }
            ActionButton("Move Now", help: "Stop the turn and move", variant: .ghost, tint: .themeProcess, margin: ComposerStrip.ghostMargin) {
                store.stop(threadID: thread.id)
            }
        }
    }
}
