import Foundation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// How wide a row's child is with nothing in it wrapped, for the components that fill a column's width.
enum ProgramWidest {
    /// In a row of the width `row`; `infinity` for what holds something with no width of its own, as a chart.
    static func width(_ node: UiNode, row: CGFloat, env: ProgramEnv) -> CGFloat {
        switch node.kind {
        case .table(let table):
            return ProgramTable.measured(node, table, env: env).widest
        case .carousel(let carousel):
            return ProgramCarousel(carousel, width: row).track
        case .list(let list):
            let lane = ProgramList.Lane(list: list.marker, wide: list.wide, timeline: list.timeline, narrow: env.narrow)
            return list.items.map { item in
                guard case .listItem(let content) = item.kind else { return ProgramLayout.natural(item, row: row, env: env.inner) }
                return listItem(content, lane: lane, row: row, env: env)
            }.max() ?? 0
        case .listItem(let item):
            return listItem(item, lane: ProgramList.Lane(list: .bullet, wide: false, timeline: false, narrow: env.narrow), row: row, env: env)
        case .flashcard(let card):
            let hint = text(ProgramText.plain(card.hint, look: ProgramStyle.look(.tick), color: Theme.foreground))
            return max(hint, max(face(card.front, row: row, env: env), face(card.back, row: row, env: env)) + 2 * ProgramFlashcard.sides)
        case .quote(let quote):
            let cite = quote.cite.map { rich($0, look: ProgramStyle.look(.small)) } ?? 0
            return ProgramQuote.inset + max(rich(quote.text, look: ProgramStyle.look(.body)), cite)
        case .code(let code):
            return self.code(CodeContent(language: code.language, code: code.code, spans: nil))
        case .markdown(let markdown):
            return markdown.blocks.map { block in
                switch block {
                case .prose(let prose): prosed(Typesetter.prose(prose.prose))
                case .code(let code): self.code(CodeContent(language: code.language, code: code.code, spans: nil))
                }
            }.max() ?? 0
        case .radioGroup(let group):
            return radioGroup(group)
        case .timer(let timer):
            return ProgramFields.timerWidth(timer)
        case .svg(let svg):
            return ProgramLayout.scene(svg.canvas, width: row)?.size.width ?? 0
        case .math(let math):
            return ProgramLayout.scene(math.canvas, width: row)?.size.width ?? 0
        default:
            return .infinity
        }
    }

    private static func text(_ text: NSAttributedString) -> CGFloat { ProgramText.width(text) }

    private static func rich(_ rich: UiRich, look: ProgramStyle.Look, options: ProgramText.Options = .init()) -> CGFloat {
        text(ProgramText.set(rich, look: look, color: Theme.foreground, options: options))
    }

    private static func listItem(_ item: UiKind.ListItem, lane: ProgramList.Lane, row: CGFloat, env: ProgramEnv) -> CGFloat {
        let (laneWidth, gap) = lane.room(for: item.marker)
        let title = rich(item.title, look: ProgramStyle.look(item.style), options: .init(weight: item.medium ? .medium : nil))
        let description = item.description.map { rich($0, look: ProgramStyle.look(.small)) } ?? 0
        let children = item.children.map { ProgramLayout.natural($0, row: row, env: env.inner) }
        return laneWidth + gap + max(title, description, children.max() ?? 0)
    }

    private static func face(_ slot: UiSlot, row: CGFloat, env: ProgramEnv) -> CGFloat {
        let word = slot.text.map { rich($0, look: ProgramStyle.look(slot.style)) } ?? 0
        return max(word, slot.children.map { ProgramLayout.natural($0, row: row, env: env.inner) }.max() ?? 0)
    }

    private static func code(_ content: CodeContent) -> CGFloat {
        text(ProgramCode.text(content)) + 2 * ProgramCode.inset
    }

    /// The widest line of prose, of which a table is one.
    private static func prosed(_ prose: NSAttributedString) -> CGFloat {
        ceil(TextMeasure.widths(of: prose, wrappingAt: 1_000_000).advance)
    }

    private static func radioGroup(_ group: UiKind.RadioGroup) -> CGFloat {
        let label = group.label.map { text(ProgramText.plain($0, look: ProgramStyle.look(.label), color: Theme.foreground)) } ?? 0
        let options: CGFloat = switch group.variant {
        case .cards: .infinity
        case .list:
            group.options.map { option in
                let detail = option.description.map { text(PickRowView.detail($0)) } ?? 0
                return PickMarkView.side + PickText.gap + max(text(PickRowView.title(option.label)), detail)
            }.max() ?? 0
        case .pills:
            group.options.map { ControlView.width(title: $0.label, symbol: false, size: .regular) }.reduce(0, +)
                + ProgramFields.choiceGap * CGFloat(max(0, group.options.count - 1))
        }
        return max(label, options)
    }
}
