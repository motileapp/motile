#if os(iOS)
import SwiftUI

/// An HtmlView's page over the whole screen, with the chip that puts it back under it, where the
/// thumb is, as the chip under the page in the transcript opened it. A page shorter than the screen
/// is only as tall as its content, so that the chip stays by it, and both sit at the bottom. Every
/// touch on the page is the page's: no pull closes it, and the system's gestures at the screen's
/// edges wait for a second swipe.
struct ExpandedPageCover: View {
    @Environment(AppStore.self) private var store
    let page: ExpandedPage
    @State private var content: CGFloat?

    var body: some View {
        VStack(spacing: ProgramWeb.exitGap) {
            ExpandedPageContent(page: page) { height in
                guard abs(height - (content ?? 0)) > 0.5 else { return }
                content = height
            }
            .frame(maxHeight: content ?? .infinity)
            ActionButton(
                "Exit Full Screen", icon: .minimize2, variant: .outline, size: ProgramWeb.exitSize, symbolSize: ProgramWeb.exitSymbol, round: true
            ) { store.closeExpandedPage() }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        .background(Color.themeBackground.ignoresSafeArea())
        .defersSystemGestures(on: .all)
    }
}

extension View {
    /// The expanded page's cover, shown from the cover on top, as one view can show only one: the
    /// bot's page while it is open, which then stays under it.
    func expandedPageCover(over shown: Bool) -> some View {
        modifier(ExpandedPagePresenter(shown: shown))
    }
}

/// Shows and hides the cover at once, not sliding.
private struct ExpandedPagePresenter: ViewModifier {
    @Environment(AppStore.self) private var store
    let shown: Bool
    @State private var presented = false

    func body(content: Content) -> some View {
        content
            .onChange(of: shown && store.expandedPage != nil, initial: true) { _, wanted in
                var instant = Transaction()
                instant.disablesAnimations = true
                withTransaction(instant) { presented = wanted }
            }
            .fullScreenCover(isPresented: Binding(get: { presented }, set: { if !$0 { store.closeExpandedPage() } })) {
                if let page = store.expandedPage {
                    ExpandedPageCover(page: page)
                        .environment(store)
                }
            }
    }
}
#endif
