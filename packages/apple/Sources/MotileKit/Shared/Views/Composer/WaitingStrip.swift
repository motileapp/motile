import SwiftUI

/// The tool call the agent waits with, above the composer: it is allowed or refused, and one
/// that asks questions is answered. The calls behind it wait their turn.
struct WaitingStrip: View {
    @Environment(AppStore.self) private var store
    let approval: Approval
    let count: Int

    static let padding: CGFloat = 12
    private static let targetInset: CGFloat = 10
    private static let targetInsetVertical: CGFloat = 8
    /// Eight lines of a command, after which it scrolls inside its box.
    private static let targetHeight = LineRoom.height(lines: 8, font: Theme.inlineCodeFont, lineHeight: Theme.codeLineHeight) + targetInsetVertical * 2

    var body: some View {
        content
            .font(.ui(.xs))
            .frame(maxWidth: .infinity, alignment: .leading)
            .modifier(ComposerStrip(edge: .top, height: nil))
    }

    @ViewBuilder private var content: some View {
        if let card = approval.card {
            AskCardView(approval: approval, card: card, count: count)
                .id(approval.id)
                .padding(Self.padding)
        } else if approval.questions.isEmpty {
            call
        } else {
            QuestionsView(approval: approval)
                .id(approval.id)
                .padding(Self.padding)
        }
    }

    private var call: some View {
        VStack(alignment: .leading, spacing: 12) {
            WaitingTitle(approval.title, symbol: approval.symbol, place: count > 1 ? "1 of \(count)" : nil)
                .foregroundStyle(Color.themeWarning)
            if !approval.target.isEmpty {
                FadingScroll(maxHeight: Self.targetHeight) {
                    ProseText(text: approval.typesetTarget)
                        .padding(.horizontal, Self.targetInset)
                        .padding(.vertical, Self.targetInsetVertical)
                }
                .box(in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            }
            HStack(spacing: 0) {
                Spacer()
                ActionButton(approval.refuseLabel, glass: true, margin: .sharing(ComposerStrip.gap, at: 0, of: 2)) { store.answer(approval, allow: false) }
                ActionButton(approval.allowLabel, variant: .warning, glass: true, margin: .sharing(ComposerStrip.gap, at: 1, of: 2)) { store.answer(approval, allow: true) }
            }
        }
        .padding(Self.padding)
    }
}

/// What a waiting strip is about, and which of several it is.
struct WaitingTitle: View {
    let title: String
    let symbol: Symbol
    let place: String?

    init(_ title: String, symbol: Symbol, place: String?) {
        self.title = title
        self.symbol = symbol
        self.place = place
    }

    var body: some View {
        HStack(spacing: 6) {
            Image(symbol, size: .sm)
            Text(title)
                .font(.ui(.xs, weight: .semibold))
                .lineLimit(1)
            if let place {
                Text(place)
                    .font(.ui(.xs))
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize()
            }
        }
    }
}

/// What moves with a thread to another server, and what stays.
let movedThreadNote = "Your commits and uncommitted changes move with it. Ignored files, like .env, stay here."
/// What moves with a thread that has no project.
let movedFolderNote = "The files in its folder move with it."

/// An agent's ask to link its server to another, or to move its thread to one: what it asks and
/// why, and the ways to answer, which link the servers first where that is needed.
private struct AskCardView: View {
    @Environment(AppStore.self) private var store
    let approval: Approval
    let card: ApprovalCard
    let count: Int
    /// The answer on its way, while the servers are linked and the ask answered.
    @State private var answering: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            WaitingTitle(approval.title, symbol: symbol, place: count > 1 ? "1 of \(count)" : nil)
                .foregroundStyle(Color.themeWarning)
            if let reason, !reason.isEmpty {
                Text(reason)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
            notes
            HStack(spacing: 0) {
                Spacer(minLength: 0)
                buttons
            }
        }
    }

    private var symbol: Symbol {
        if case .move = card { return .arrowRightLeft }
        return .link2
    }

    private var reason: String? {
        switch card {
        case .link(let ask): ask.reason
        case .move(let ask): ask.reason
        }
    }

    @ViewBuilder private var notes: some View {
        switch card {
        case .link(let ask):
            note(.link, "This lets \(ask.fromName)'s agents work on \(ask.toName), with no more access than they already have.")
        case .move(let ask):
            note(.arrowRightLeft, movedThreadNote)
            if let first = ask.linksFirst { note(.link2, first) }
        }
    }

    private func note(_ symbol: Symbol, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(symbol, size: .sm)
                .levelWithFirstLine(.xs)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.ui(.xs))
        .foregroundStyle(Color.themeMutedForeground)
    }

    @ViewBuilder private var buttons: some View {
        switch card {
        case .link(let ask):
            let answers = ask.choices.reversed()
            HStack(spacing: 0) {
                ActionButton(approval.refuseLabel, glass: true, margin: .sharing(ComposerStrip.gap, at: 0, of: answers.count + 1)) {
                    answer(nil)
                }
                ForEach(Array(answers.enumerated()), id: \.element.id) { index, choice in
                    ActionButton(
                        choice.label, icon: choice.direction == "both" ? .arrowRightLeft : .arrowRight, help: choice.detail,
                        variant: index == answers.count - 1 ? .warning : .secondary,
                        pending: answering == choice.direction, glass: true, margin: .sharing(ComposerStrip.gap, at: index + 1, of: answers.count + 1)
                    ) {
                        answer(choice.direction)
                    }
                }
            }
            .disabled(answering != nil)
        case .move:
            HStack(spacing: 0) {
                ActionButton(approval.refuseLabel, glass: true, margin: .sharing(ComposerStrip.gap, at: 0, of: 2)) { move(false) }
                ActionButton(
                    approval.allowLabel, variant: .warning, pending: answering == "move", glass: true, margin: .sharing(ComposerStrip.gap, at: 1, of: 2)
                ) {
                    move(true)
                }
            }
            .disabled(answering != nil)
        }
    }

    private func answer(_ direction: String?) {
        answering = direction ?? "refuse"
        store.answerLink(approval, direction: direction) { answering = nil }
    }

    private func move(_ allow: Bool) {
        answering = allow ? "move" : "keep"
        store.answerMove(approval, allow: allow) { answering = nil }
    }
}
