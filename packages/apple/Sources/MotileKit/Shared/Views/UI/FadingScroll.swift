import SwiftUI

/// Content as tall as it is up to `maxHeight`, past which it scrolls, fading out at an edge
/// with more behind it. `padding` insets the content inside the scrolling edges, and the fade
/// stays within it. A mouse wheel over it scrolls it alone, never what it lies in, even at its ends.
/// `onCard` fades by drawing the card over its ends instead of masking them off screen. Its card
/// covers its corners.
struct FadingScroll<Content: View>: View {
    let maxHeight: CGFloat
    var anchor: UnitPoint = .top
    var padding: CGFloat = 0
    var onCard = false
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
                    .fadesHiddenEdges(length: padding > 0 ? padding : EdgeFade.length, onCard: onCard)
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

/// How much of a scroll view's content is hidden past its top and its bottom, or its leading and
/// trailing edges.
private struct HiddenEdges: Equatable {
    var above: CGFloat = 0
    var below: CGFloat = 0
}

private struct FadesHiddenEdges: ViewModifier {
    let axis: Axis
    let length: CGFloat
    /// How much has to be hidden at an edge before its fade is at its strongest.
    let ramp: CGFloat
    let onCard: Bool
    @State private var hidden = HiddenEdges()

    @ViewBuilder
    func body(content: Content) -> some View {
        if onCard, axis == .vertical {
            tracked(content).overlay { cardEnds.allowsHitTesting(false) }
        } else {
            tracked(content).mask { mask }
        }
    }

    /// The card drawn over each end as much as is hidden past it.
    private var cardEnds: some View {
        let card = Color.themeCard
        return VStack(spacing: 0) {
            LinearGradient(colors: [card.opacity(hidden.above / ramp), card.opacity(0)], startPoint: .top, endPoint: .bottom)
                .frame(height: length)
            Spacer(minLength: 0)
            LinearGradient(colors: [card.opacity(0), card.opacity(hidden.below / ramp)], startPoint: .top, endPoint: .bottom)
                .frame(height: length)
        }
    }

    @ViewBuilder
    private func tracked(_ content: Content) -> some View {
        if #available(macOS 15, *) {
            content.onScrollGeometryChange(for: HiddenEdges.self) { geometry in
                let vertical = axis == .vertical
                let offset = vertical ? geometry.contentOffset.y : geometry.contentOffset.x
                let content = vertical ? geometry.contentSize.height : geometry.contentSize.width
                let container = vertical ? geometry.containerSize.height : geometry.containerSize.width
                let before = vertical ? geometry.contentInsets.top : geometry.contentInsets.leading
                let after = vertical ? geometry.contentInsets.bottom : geometry.contentInsets.trailing
                let above = offset + before
                let below = content + after - offset - container
                return HiddenEdges(above: min(ramp, max(0, above)), below: min(ramp, max(0, below)))
            } action: { _, edges in
                hidden = edges
            }
        } else {
            content
        }
    }

    @ViewBuilder
    private var mask: some View {
        let start = Color.black.opacity(1 - hidden.above / ramp)
        let end = Color.black.opacity(1 - hidden.below / ramp)
        if axis == .vertical {
            VStack(spacing: 0) {
                LinearGradient(colors: [start, .black], startPoint: .top, endPoint: .bottom)
                    .frame(height: length)
                Color.black
                LinearGradient(colors: [.black, end], startPoint: .top, endPoint: .bottom)
                    .frame(height: length)
            }
        } else {
            // Taller than the strip, so what is drawn just past its top and bottom still shows.
            HStack(spacing: 0) {
                LinearGradient(colors: [start, .black], startPoint: .leading, endPoint: .trailing)
                    .frame(width: length)
                Color.black
                LinearGradient(colors: [.black, end], startPoint: .leading, endPoint: .trailing)
                    .frame(width: length)
            }
            .padding(.vertical, -length)
        }
    }
}

extension View {
    /// Fades a scroll view's content out at an edge with more behind it, as a recycled list does. The
    /// fade is at its strongest once `ramp` is hidden, the whole `length` unless given.
    func fadesHiddenEdges(_ axis: Axis = .vertical, length: CGFloat = EdgeFade.length, ramp: CGFloat? = nil, onCard: Bool = false) -> some View {
        modifier(FadesHiddenEdges(axis: axis, length: length, ramp: ramp ?? length, onCard: onCard))
            .barTintHidden(axis == .horizontal)
    }

    /// Keeps a scroll view that touches a system bar from drawing the bar's tint, which would be
    /// masked with it. What scrolls sideways never goes under the bar, so it needs none.
    @ViewBuilder
    func barTintHidden(_ hidden: Bool = true) -> some View {
        if #available(iOS 26, macOS 26, *) {
            scrollEdgeEffectHidden(hidden)
        } else {
            self
        }
    }

    /// Fades a scroll view's content out from `height` above its bottom down to it, as the
    /// transcript does behind the composer.
    func fadesBehindComposer(height: CGFloat) -> some View {
        mask {
            VStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                    .frame(height: max(0, height))
            }
        }
    }

    /// Fades a scroll view's content out under the window's top bar, as the transcript does.
    /// `overBackground` draws the page's background over it instead of masking it, for a page on
    /// the background, which a mask would draw again off screen every frame it scrolls.
    @ViewBuilder
    func fadesUnderTopBar(overBackground: Bool = false) -> some View {
        if overBackground {
            overlay {
                GeometryReader { proxy in
                    VStack(spacing: 0) {
                        Color.themeBackground.frame(height: proxy.safeAreaInsets.top)
                        LinearGradient(colors: [.themeBackground, .themeBackground.opacity(0)], startPoint: .top, endPoint: .bottom)
                            .frame(height: 20)
                            .padding(.trailing, TranscriptScroller.indicatorWidth)
                        Spacer(minLength: 0)
                    }
                    .ignoresSafeArea()
                }
                .allowsHitTesting(false)
            }
        } else {
            maskedUnderTopBar()
        }
    }

    private func maskedUnderTopBar() -> some View {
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
