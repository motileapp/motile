#if os(iOS)
import SwiftUI

/// Places the composer's text and the row of its buttons. Collapsed, they are one line: the text
/// between the button that attaches and the row's settings, then compact, beside the one that sends.
/// Otherwise the text is above the row. The third view is as wide as the compact settings.
struct ComposerRows: Layout {
    let collapsed: Bool
    /// The microphone's width beside the send button.
    var micRoom: CGFloat = 0

    private static let sideInset: CGFloat = 14
    private static let topInset: CGFloat = 4
    /// Collapsed, the text's words start this far from the attach button's circle.
    private static let attachGap: CGFloat = 4
    private static let collapsedTextStart = floatingHeight - ComposerView.edge + attachGap - ComposerTextView.horizontalInset

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 0
        guard subviews.count == 3 else { return CGSize(width: width, height: 0) }
        let text = subviews[0].sizeThatFits(ProposedViewSize(width: textWidth(in: width, subviews: subviews), height: nil))
        let row = subviews[1].sizeThatFits(ProposedViewSize(width: width, height: nil))
        return CGSize(width: width, height: collapsed ? max(text.height, row.height) : Self.topInset + text.height + row.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 3 else { return }
        let textProposal = ProposedViewSize(width: textWidth(in: bounds.width, subviews: subviews), height: nil)
        let text = subviews[0].sizeThatFits(textProposal)
        let row = subviews[1].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
        subviews[1].place(
            at: CGPoint(x: bounds.minX, y: bounds.maxY - row.height), proposal: ProposedViewSize(width: bounds.width, height: row.height))
        subviews[2].place(at: bounds.origin, proposal: .unspecified)
        let origin = collapsed
            ? CGPoint(x: bounds.minX + Self.collapsedTextStart, y: bounds.midY - text.height / 2)
            : CGPoint(x: bounds.minX + Self.sideInset, y: bounds.minY + Self.topInset)
        subviews[0].place(at: origin, proposal: textProposal)
    }

    private func textWidth(in width: CGFloat, subviews: Subviews) -> CGFloat {
        guard collapsed else { return max(0, width - 2 * Self.sideInset) }
        let settings = subviews[2].sizeThatFits(.unspecified).width
        return max(0, width - Self.collapsedTextStart - ComposerView.sendRoom - micRoom - settings)
    }
}

/// The row of the composer's buttons: the one that attaches, the thread's settings, the microphone
/// and the ones that stop and send. While it records, the settings give way to the voice, the plus
/// turns into the way to drop it and the microphone into the way to stop. Collapsed, the text is in the middle of the row and the settings are compact.
struct ComposerTouchControls: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    let collapsed: Bool

    var body: some View {
        let dictating = store.dictation.phase(in: scope) != nil
        HStack(spacing: 0) {
            ZStack {
                AttachMenu(turned: dictating)
                    .opacity(dictating ? 0 : 1)
                    .allowsHitTesting(!dictating)
                    .accessibilityHidden(dictating)
                let hold = dictating ? store.dictation.hold : nil
                ActionButton(
                    "", picture: AnyView(DictationFirstGlyph(turned: dictating, hold: hold, plusSize: .xl)), help: "Cancel dictation",
                    variant: hold?.variant ?? .ghost, round: true, tint: hold == nil ? .themeForeground : hold?.tint,
                    margin: ComposerView.margin(leading: ComposerView.edge)
                ) {
                    store.dictation.cancel()
                }
                .opacity(dictating ? 1 : 0)
                .allowsHitTesting(dictating)
                .accessibilityHidden(!dictating)
            }
            ZStack {
                settings
                    .opacity(dictating || inChat ? 0 : 1)
                    .allowsHitTesting(!dictating && !inChat)
                if dictating {
                    DictationBar()
                }
            }
            if store.dictation.available { ComposerMicButton() }
            ComposerSendButtons()
        }
    }

    /// A bot runs the model its settings give it, and a group chat's members each their own.
    private var inChat: Bool { scope == .main && store.selectedChat }

    /// A narrow row names the model without its account, then leaves out the server, then the effort,
    /// so that the send button always has its place.
    private var settings: some View {
        let label = store.composerModelLabel(scope)
        let short = store.composerModel(scope)?.shortName ?? label
        return ViewThatFits(in: .horizontal) {
            ComposerSettingsButton(title: label, effort: true, server: true, compact: collapsed)
            ComposerSettingsButton(title: short, effort: true, server: true, compact: collapsed)
            ComposerSettingsButton(title: short, effort: true, server: false, compact: collapsed)
            ComposerSettingsButton(title: short, effort: false, server: false, compact: collapsed)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, 8)
    }
}

/// The model's name with its symbol, the effort, how full the context is and the server, which opens
/// the thread's settings. Compact, only the symbols and the server, all muted, which slide into place as it opens.
struct ComposerSettingsButton: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    let title: String
    let effort: Bool
    let server: Bool
    let compact: Bool

    var body: some View {
        let model = store.composerModel(scope)
        let logo = model.map {
            AnyView(AgentIcon(agent: $0.agent, size: ControlSize.regular.symbol, muted: compact))
        }
        let effortSymbol = store.composerEffort(scope).flatMap { $0.isEmpty ? nil : ComposerView.effortSymbol($0) }
        let fill = store.composerContextFill(scope)
        let ring = fill.usedPercent.map { AnyView(ContextRing(usedPercent: $0, color: compact ? Color.themeMutedStrongerForeground : fill.tone.color, size: ControlSize.regular.smallSymbol)) }
        ActionButton(
            title, picture: logo, detail: effort ? effortSymbol : nil, detailMark: ring,
            place: server ? store.composerServer(scope)?.shortName : nil, proxied: store.composerProxied(scope),
            pinned: store.composerPinned(scope), variant: .ghost, gap: 5, compact: compact
        ) {
            store.threadSettingsScope = scope
            store.showsThreadSettings = true
        }
        .fixedSize()
        .accessibilityLabel("Thread settings")
        .allowsHitTesting(!compact)
        .accessibilityHidden(compact)
    }
}

/// As wide as the settings are compact, unseen, for the collapsed text to end before them. A bot's
/// or a group's chat shows none.
struct ComposerSettingsRoom: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope

    var body: some View {
        if scope == .main && store.selectedChat {
            Color.clear.frame(width: 0, height: 0)
        } else {
            room
        }
    }

    private var room: some View {
        ComposerSettingsButton(title: store.composerModelLabel(scope), effort: true, server: true, compact: true)
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
#endif
