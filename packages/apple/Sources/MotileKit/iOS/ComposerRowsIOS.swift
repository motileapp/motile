#if os(iOS)
import SwiftUI

/// Places the composer's text and the row of its buttons. Collapsed, they are one line: the text
/// between the button that attaches and the one that sends. Otherwise the text is above the row.
struct ComposerRows: Layout {
    let collapsed: Bool

    private static let sideInset: CGFloat = 14
    private static let topInset: CGFloat = 4
    /// The room the attach button takes at the row's start, and the send button at its end: a square
    /// as tall as the folded composer.
    private static let buttonRoom = floatingHeight

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 0
        guard subviews.count == 2 else { return CGSize(width: width, height: 0) }
        let text = subviews[0].sizeThatFits(ProposedViewSize(width: textWidth(in: width), height: nil))
        let row = subviews[1].sizeThatFits(ProposedViewSize(width: width, height: nil))
        return CGSize(width: width, height: collapsed ? max(text.height, row.height) : Self.topInset + text.height + row.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let textProposal = ProposedViewSize(width: textWidth(in: bounds.width), height: nil)
        let text = subviews[0].sizeThatFits(textProposal)
        let row = subviews[1].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
        subviews[1].place(
            at: CGPoint(x: bounds.minX, y: bounds.maxY - row.height), proposal: ProposedViewSize(width: bounds.width, height: row.height))
        let origin = collapsed
            ? CGPoint(x: bounds.minX + Self.buttonRoom, y: bounds.midY - text.height / 2)
            : CGPoint(x: bounds.minX + Self.sideInset, y: bounds.minY + Self.topInset)
        subviews[0].place(at: origin, proposal: textProposal)
    }

    private func textWidth(in width: CGFloat) -> CGFloat {
        max(0, width - 2 * (collapsed ? Self.buttonRoom : Self.sideInset))
    }
}

/// The row of the composer's buttons: the one that attaches, the model's name with the effort and
/// the server, which opens the thread's settings, and the ones that stop and send. Collapsed, the text
/// is in the middle of the row instead of the names.
struct ComposerTouchControls: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    let collapsed: Bool

    var body: some View {
        HStack(spacing: 0) {
            AttachMenu()
            // Stays drawn while hidden, so that it moves with the composer as the keyboard comes and goes.
            settings
                .opacity(collapsed ? 0.001 : 1)
                .allowsHitTesting(!collapsed)
                .accessibilityHidden(collapsed)
            ComposerSendButtons()
        }
    }

    /// A narrow row names the model without its account, then leaves out the server, then the effort,
    /// so that the send button always has its place.
    private var settings: some View {
        let short = store.composerModel(scope)?.shortName ?? store.composerModelLabel(scope)
        return ViewThatFits(in: .horizontal) {
            settingsButton(store.composerModelLabel(scope), effort: true, server: true)
            settingsButton(short, effort: true, server: true)
            settingsButton(short, effort: true, server: false)
            settingsButton(short, effort: false, server: false)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, 8)
    }

    private func settingsButton(_ title: String, effort shown: Bool, server: Bool) -> some View {
        let model = store.composerModel(scope)
        let logo = model.map { AnyView(AgentIcon(agent: $0.agent, size: ControlSize.regular.symbol)) }
        let effort = store.composerEffort(scope).flatMap { $0.isEmpty ? nil : ComposerView.effortSymbol($0) }
        let fill = store.composerContextFill(scope)
        let ring = fill.usedPercent.map { AnyView(ContextRing(usedPercent: $0, color: fill.tone.color, size: ControlSize.regular.smallSymbol)) }
        return ActionButton(
            title, picture: logo, detail: shown ? effort : nil, detailMark: ring, place: server ? store.composerServer(scope)?.shortName : nil,
            proxied: store.composerProxied(scope), pinned: store.composerPinned(scope), variant: .ghost, gap: 5
        ) {
            store.threadSettingsScope = scope
            store.showsThreadSettings = true
        }
        .fixedSize()
        .accessibilityLabel("Thread settings")
    }
}
#endif
