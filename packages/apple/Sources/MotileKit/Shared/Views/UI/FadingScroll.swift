import SwiftUI

/// Content as tall as it is up to `maxHeight`, past which it scrolls, fading out at an edge
/// with more behind it. `padding` insets the content inside the scrolling edges, and the fade
/// stays within it. A mouse wheel over it scrolls it alone, never what it lies in, even at its ends.
struct FadingScroll<Content: View>: View {
    let maxHeight: CGFloat
    var anchor: UnitPoint = .top
    var padding: CGFloat = 0
    @ViewBuilder let content: Content

    var body: some View {
        AtMost(height: maxHeight) {
            ViewThatFits(in: .vertical) {
                content.padding(padding)
                ScrollView {
                    content
                    #if os(macOS)
                        .background { WheelHold() }
                    #endif
                }
                    .contentMargins(padding, for: .scrollContent)
                    .defaultScrollAnchor(anchor)
                    .fadesHiddenEdges(length: padding > 0 ? padding : EdgeFade.length)
            }
        }
    }
}

/// Offers its content no more than `height` and is as tall as the content takes.
private struct AtMost: Layout {
    let height: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        return content.sizeThatFits(ProposedViewSize(width: proposal.width, height: min(proposal.height ?? height, height)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// How much of a scroll view's content is hidden past its top and its bottom.
private struct HiddenEdges: Equatable {
    var above: CGFloat = 0
    var below: CGFloat = 0
}

private struct FadesHiddenEdges: ViewModifier {
    let length: CGFloat
    @State private var hidden = HiddenEdges()

    func body(content: Content) -> some View {
        tracked(content).mask { mask }
    }

    @ViewBuilder
    private func tracked(_ content: Content) -> some View {
        if #available(macOS 15, *) {
            content.onScrollGeometryChange(for: HiddenEdges.self) { geometry in
                let above = geometry.contentOffset.y + geometry.contentInsets.top
                let below = geometry.contentSize.height + geometry.contentInsets.bottom - geometry.contentOffset.y - geometry.containerSize.height
                return HiddenEdges(above: min(length, max(0, above)), below: min(length, max(0, below)))
            } action: { _, edges in
                hidden = edges
            }
        } else {
            content
        }
    }

    private var mask: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [.black.opacity(1 - hidden.above / length), .black], startPoint: .top, endPoint: .bottom)
                .frame(height: length)
            Color.black
            LinearGradient(colors: [.black, .black.opacity(1 - hidden.below / length)], startPoint: .top, endPoint: .bottom)
                .frame(height: length)
        }
    }
}

extension View {
    /// Fades a scroll view's content out at an edge with more behind it, as a recycled list does.
    func fadesHiddenEdges(length: CGFloat = EdgeFade.length) -> some View {
        modifier(FadesHiddenEdges(length: length))
    }

    /// Fades a scroll view's content out under the window's top bar, as the transcript does.
    func fadesUnderTopBar() -> some View {
        mask {
            GeometryReader { proxy in
                ZStack(alignment: .topTrailing) {
                    VStack(spacing: 0) {
                        Color.clear.frame(height: proxy.safeAreaInsets.top)
                        LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                            .frame(height: 20)
                        Color.black
                    }
                    Color.black
                        .frame(width: TranscriptScroller.indicatorWidth)
                        .padding(.top, proxy.safeAreaInsets.top)
                }
                .ignoresSafeArea()
            }
        }
    }
}
