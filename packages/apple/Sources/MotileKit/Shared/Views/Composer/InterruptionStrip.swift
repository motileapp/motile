import SwiftUI

/// Why the agent stopped before it finished, above the composer: the usage limit, with when the
/// thread goes on by itself and the account's resets to refill it now, or a restart of the server,
/// whose agent is continued from here.
struct InterruptionStrip: View {
    @Environment(AppStore.self) private var store
    let interruption: Interruption

    private static let font = PlatformFont.ui(.xs)
    private static let lineHeight = scaled(16)
    /// Above and below the words, so that a single line sits in the middle of the strip's buttons.
    private static let wordsInset = (ComposerStrip.height - lineHeight) / 2
    /// Between the title and what happens next, side by side and one under the other.
    private static let sideGap: CGFloat = 10
    private static let stackedGap: CGFloat = 4

    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { context in
            let now = context.date.timeIntervalSince1970
            // The title and what happens next side by side; where they don't fit, one under the other;
            // where even the title doesn't fit beside the buttons, the buttons under them.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 0) {
                    words(now: now, stacked: false)
                        .fixedSize()
                        .padding(.leading, 14)
                        .padding(.vertical, Self.wordsInset)
                    Spacer(minLength: 8)
                    controls(now: now)
                }
                HStack(spacing: 0) {
                    words(now: now, stacked: true)
                        .padding(.leading, 14)
                        .padding(.vertical, Self.wordsInset)
                    Spacer(minLength: 8)
                    controls(now: now)
                }
                VStack(alignment: .trailing, spacing: 0) {
                    words(now: now, stacked: true)
                        .padding(.horizontal, 14)
                        .padding(.top, Self.wordsInset)
                    HStack(spacing: 0) {
                        controls(now: now)
                    }
                }
            }
        }
        .modifier(ComposerStrip(edge: .top, height: nil))
    }

    /// The icon on the title's line, then what happens next beside the title or under it. Under it,
    /// it wraps in whatever room the title leaves, so that only the title has to fit.
    private func words(now: Double, stacked: Bool) -> some View {
        HStack(alignment: .top, spacing: 7) {
            Image(interruption.symbol, size: .sm)
                .foregroundStyle(Color.themeWarning)
                .frame(height: Self.lineHeight)
            let title = Text(interruption.title).fontWeight(.medium).foregroundStyle(Color.themeWarning)
            let detail = Text(interruption.detail(now: now)).foregroundStyle(Color.themeMutedForeground)
            if stacked {
                VStack(alignment: .leading, spacing: Self.stackedGap) {
                    title.lines(Self.lineHeight, font: Self.font)
                        .fixedSize()
                    detail.lines(Self.lineHeight, font: Self.font)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(minWidth: 0, idealWidth: 0, maxWidth: .infinity, alignment: .leading)
                }
            } else {
                HStack(spacing: Self.sideGap) {
                    title.lines(Self.lineHeight, font: Self.font)
                    detail.lines(Self.lineHeight, font: Self.font)
                }
            }
        }
    }

    @ViewBuilder private func controls(now: Double) -> some View {
        let thread = store.selectedThread
        let resets = thread.flatMap(limitResets)
        action(now: now, last: resets == nil)
        if let thread, let resets {
            ResetMenu(resets: resets, variant: .ghost, margin: ComposerStrip.ghostMargin, thread: thread, up: true)
        }
    }

    @ViewBuilder private func action(now: Double, last: Bool) -> some View {
        switch interruption {
        case .limit(let resetsAt?, let continues) where resetsAt > now:
            if continues {
                button("Cancel", last: last, help: "Don't continue when the limit resets") { store.setContinues(false) }
            } else {
                button("Continue at Reset", last: last, help: "Continue the agent once the limit resets") { store.setContinues(true) }
            }
        case .limit:
            EmptyView()
        case .restart:
            button("Continue", last: last, help: "Have the agent go on where it left off") { store.continueThread() }
        }
    }

    /// The resets that can refill the limit that stopped the thread's agent.
    private func limitResets(of thread: ThreadInfo) -> LimitResets? {
        guard case .limit = interruption, let resets = store.resets(of: thread) else { return nil }
        return resets.options.contains { $0.usable || $0.atLimit } ? resets : nil
    }

    private func button(_ title: String, last: Bool, help: String, action: @escaping () -> Void) -> some View {
        ActionButton(title, help: help, variant: .ghost, margin: last ? ComposerStrip.ghostMargin : ComposerStrip.ghostMiddleMargin, action: action)
    }
}
