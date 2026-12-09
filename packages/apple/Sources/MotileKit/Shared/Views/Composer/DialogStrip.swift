import SwiftUI

/// A system dialog open on the thread's server's screen, above the composer until it closes or the
/// user says it isn't the thread's: it may hold up a command of the agent's, and only someone at the
/// screen can answer it.
struct DialogStrip: View {
    @Environment(AppStore.self) private var store
    let thread: ThreadInfo

    var body: some View {
        if let dialog = thread.dialogs.first {
            HStack(spacing: 0) {
                Image(.appWindow, size: .sm)
                    .foregroundStyle(Color.themeWarning)
                    .padding(.leading, 14)
                    .padding(.trailing, 7)
                Text(words)
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeWarning)
                    .lineLimit(1)
                    .tooltip(dialog.text ?? "")
                Spacer(minLength: 8)
                ActionButton("Ignore", help: "It isn't this thread's", variant: .ghost, margin: ComposerStrip.ghostMiddleMargin) {
                    store.dismissDialogs(of: thread)
                }
                ActionButton("Show", help: "Show it on the server's screen", variant: .ghost, tint: .themeWarning, margin: ComposerStrip.ghostMargin) {
                    store.openScreen(on: dialog, of: thread)
                }
            }
            .modifier(ComposerStrip(edge: .top))
        }
    }

    private var words: String {
        let count = thread.dialogs.count
        return count == 1 ? "A dialog is open" : "\(count) dialogs are open"
    }
}
