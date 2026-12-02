#if os(macOS)
import SwiftUI

/// The settings over the whole window: their sections on the left, as wide as the sidebar and
/// dragged with the same line, the open one's page on the right and its title in the window's
/// top bar. The way back is in the top bar beside the window's buttons and under the sections.
struct SettingsRoute: View {
    let section: SettingsSection
    @AppStorage(MainView.sidebarWidthKey) private var sidebarWidth = 280.0
    @State private var sidebarDrag: Double?

    var body: some View {
        GeometryReader { window in
            let widths = MainView.sidebarWidths(in: Double(window.size.width))
            let shownWidth = min(widths.upperBound, max(widths.lowerBound, sidebarDrag ?? sidebarWidth))
            SettingsSplit(sidebarWidth: shownWidth) {
                PaneDivider(width: $sidebarWidth, dragging: $sidebarDrag, widths: widths)
                    .zIndex(1)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.themeBackground.ignoresSafeArea().allowsHitTesting(false))
            .overlay(alignment: .topLeading) { topBar(window, pastSidebar: shownWidth + 1) }
        }
    }

    /// The page's title, in the middle of the top bar over it.
    private func topBar(_ window: GeometryProxy, pastSidebar: CGFloat) -> some View {
        Text(section.title)
            .font(.ui(.sm, weight: .semibold))
            .lineLimit(1)
            .padding(.horizontal, 20)
            .frame(maxWidth: .infinity)
            .padding(.leading, pastSidebar)
            .frame(height: window.safeAreaInsets.top)
            .offset(y: -window.safeAreaInsets.top)
            .allowsHitTesting(false)
    }
}
#endif
