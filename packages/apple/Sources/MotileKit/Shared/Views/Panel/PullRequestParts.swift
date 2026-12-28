import SwiftUI

extension ButtonVariant {
    /// The look of a button as the core names it.
    init(style: String) {
        switch style {
        case "primary": self = .primary
        case "danger": self = .danger
        default: self = .secondary
        }
    }
}

struct BranchName: View {
    let name: String
    /// Off in a list's rows: a selectable text costs more to lay out, and the row is a button.
    var selectable = true

    var body: some View {
        if selectable {
            chip.textSelection(.enabled)
        } else {
            chip
        }
    }

    private var chip: some View {
        Chip(name, monospaced: true)
            .truncationMode(.middle)
    }
}

/// A reviewer, with a dot in the colour of their latest verdict.
struct ReviewerChip: View {
    let reviewer: PullRequestPage.Reviewer

    var body: some View {
        Chip(reviewer.name, dot: reviewer.tone == .neutral ? Color.themeMutedStrongerForeground : reviewer.tone.color)
            .tooltip("\(reviewer.name): \(reviewer.label)")
    }
}

/// The reactions to a comment or a review, each one a toggle, and a menu to add another.
struct ReactionBar: View {
    let reactions: [PullRequestPage.Reaction]
    /// Has the user react so, or take it back.
    let react: (String, Bool) -> Void

    private static let gap: CGFloat = 4

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Array(reactions.enumerated()), id: \.element.id) { index, reaction in
                ActionButton(
                    "\(reaction.emoji) \(reaction.count)", help: reaction.mine ? "Take your reaction back" : "React so too",
                    variant: reaction.mine ? .accent : .secondary, size: .small, round: true,
                    margin: .sharing(Self.gap, at: index, of: reactions.count + 1)
                ) {
                    react(reaction.kind, !reaction.mine)
                }
                .monospacedDigit()
            }
            ReactionPicker(
                reactions: reactions, size: .small, margin: .sharing(Self.gap, at: reactions.count, of: reactions.count + 1), react: react
            )
        }
    }
}

/// The menu of GitHub's reactions, to add one or take it back.
struct ReactionPicker: View {
    let reactions: [PullRequestPage.Reaction]
    var size = ControlSize.regular
    var margin = EdgeInsets()
    let react: (String, Bool) -> Void

    var body: some View {
        ActionMenu(icon: .smilePlus, help: "Add a reaction", size: size, margin: margin) {
            ForEach(PullRequestPage.Reaction.all, id: \.kind) { choice in
                let mine = reactions.first { $0.kind == choice.kind }?.mine ?? false
                Button("\(choice.emoji)  \(mine ? "Take Back" : "React")") { react(choice.kind, !mine) }
            }
        }
    }
}

/// What the last action did or why it couldn't, under the tab's bar.
struct PullRequestNoticeBar: View {
    @Environment(AppStore.self) private var store
    let notice: PullRequestNotice
    /// Closes it; the pull request tabs' own notice without it.
    var dismiss: (() -> Void)?

    private static let lineHeight = scaled(17)

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: 8) {
                Image(notice.failed ? .circleAlert : .circleCheck, size: .sm)
                    .foregroundStyle(notice.failed ? Color.themeDestructive : Color.themeSuccess)
                    .frame(height: Self.lineHeight)
                Text(notice.text)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeForeground)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(minHeight: Self.lineHeight)
                Spacer(minLength: 4)
                HStack(spacing: 0) {
                    if let url = notice.url {
                        ActionButton("Open", variant: .link, size: .small, margin: .beside(trailing: 2)) { Platform.open(url) }
                    }
                    ActionButton(icon: .x, help: "Close", size: .small) { (dismiss ?? store.rightPanel.dismissPullRequestNotice)() }
                }
                .frame(height: Self.lineHeight)
            }
            .padding(.leading, 12)
            .padding(.trailing, 6)
            .padding(.vertical, 8)
            .background((notice.failed ? Color.themeDestructive : Color.themeSuccess).wash())
            PanelLine()
        }
    }
}

extension EnvironmentValues {
    /// Opens a link of the text before the text itself does, saying whether it did.
    @Entry var opensLink: ((URL) -> Bool)?
}

/// Markdown from the pull request, drawn as the transcript draws a reply.
struct PullRequestTextView: View {
    let blocks: [PullRequestText]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                switch block {
                case .prose(let text):
                    ProseText(text: text)
                case .code(let code):
                    ProseText(text: code)
                        .padding(10)
                        .box(in: RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
                }
            }
        }
    }
}

/// The sheet that edits the description, with how it will look.
struct DescriptionEditor: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let original: String
    let save: (String) -> Void
    @State private var text = ""
    @State private var previewing = false
    @State private var preview: [PullRequestText] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Edit Description")
                    .font(.ui(.lg, weight: .semibold))
                Spacer()
                Segmented([("Write", false), ("Preview", true)], selection: $previewing)
            }
            if previewing {
                ScrollView {
                    if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text("Nothing to preview")
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        PullRequestTextView(blocks: preview)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(12)
                .frame(maxHeight: .infinity)
                .box(in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            } else {
                TextArea("Say what this changes and why", text: $text, lines: 4, fills: true)
            }
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4)) {
                    save(text)
                    close()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(text == original)
            }
        }
        .padding(20)
        #if os(macOS)
        .frame(width: 560, height: 440)
        #else
        .presentationDetents([.large])
        #endif
        .onAppear { text = original }
        .task(id: previewing) {
            guard previewing else { return }
            store.core.send("markdown", ["text": text], read: { PullRequestText.blocks($0.objects("blocks")) }) { result in
                if case .success(let blocks) = result { preview = blocks }
            }
        }
    }
}

extension PullRequest.State {
    var title: String {
        switch self {
        case .open: "Open"
        case .draft: "Draft"
        case .merged: "Merged"
        case .closed: "Closed"
        }
    }
}

extension PullRequestPage.Tone {
    var color: Color {
        switch self {
        case .success: .themeSuccess
        case .danger: .themeDestructive
        case .warning: .themeWarning
        case .process: .themeProcess
        case .pending: .themePending
        case .neutral: .themeMutedForeground
        case .merged: .themeMerged
        }
    }
}

/// Text set by `Typesetter`, drawn in a text view of the transcript's, as tall as it needs, or as its first `lines`.
struct ProseText: View {
    let text: NSAttributedString
    var lines = 0

    var body: some View {
        ProseTextView(text: text, lines: lines).padding(.horizontal, -RowTextView.overhang)
    }
}

private struct ProseTextView {
    let text: NSAttributedString
    let lines: Int

    fileprivate static func height(of view: RowTextView, proposal: ProposedViewSize) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 2 * RowTextView.overhang else { return nil }
        return CGSize(width: width, height: view.height(forWidth: width - 2 * RowTextView.overhang))
    }
}

#if os(macOS)
extension ProseTextView: NSViewRepresentable {
    func makeNSView(context: Context) -> RowTextView {
        RowTextView.make(lines: lines)
    }

    func updateNSView(_ view: RowTextView, context: Context) {
        view.putAway(context.environment.putAway)
        view.onLink = context.environment.opensLink
        view.content = text
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView view: RowTextView, context: Context) -> CGSize? {
        Self.height(of: view, proposal: proposal)
    }
}
#else
extension ProseTextView: UIViewRepresentable {
    func makeUIView(context: Context) -> RowTextView {
        RowTextView.make(lines: lines)
    }

    func updateUIView(_ view: RowTextView, context: Context) {
        view.onLink = context.environment.opensLink
        view.content = text
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView view: RowTextView, context: Context) -> CGSize? {
        Self.height(of: view, proposal: proposal)
    }
}
#endif
