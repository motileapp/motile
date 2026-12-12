#if os(macOS)
import SwiftUI

/// A page in place of the thread, as the usage and New Bot are: what it shows, faded under the
/// window's top bar, which holds the way back, the page's title and its actions.
struct RoutePage<Title: View, Actions: View, Content: View>: View {
    /// How far the title starts from the pane's left edge: past the window's buttons when the
    /// sidebar is hidden.
    let titleInset: CGFloat
    let back: () -> Void
    @ViewBuilder let title: Title
    @ViewBuilder let actions: Actions
    @ViewBuilder let content: Content

    var body: some View {
        GeometryReader { window in
            content
                .fadesUnderTopBar()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.themeBackground.ignoresSafeArea().allowsHitTesting(false))
                .overlay(alignment: .topLeading) {
                    HStack(spacing: 12) {
                        HStack(spacing: ControlSize.regular.padding) {
                            ActionButton("Back", icon: .arrowLeft, help: "Back to the chat (Esc)", variant: .ghost, action: back)
                                .padding(.horizontal, -ControlSize.regular.padding)
                                .padding(.leading, ControlSize.regular.symbolOutset)
                            Rectangle()
                                .fill(Color.themeBorder)
                                .frame(width: 1, height: 14)
                            title
                                .lineLimit(1)
                        }
                        Spacer(minLength: 12)
                        actions
                    }
                    .padding(.leading, titleInset)
                    .padding(.trailing, 14)
                    .frame(height: window.safeAreaInsets.top)
                    .offset(y: -window.safeAreaInsets.top)
                }
        }
    }
}
#endif
