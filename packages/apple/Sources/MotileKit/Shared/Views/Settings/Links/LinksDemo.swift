import Foundation

/// Steps the demo drivers take on the links canvas shown last, to reach each of its states:
///
///     link <a> <b>          links two servers, by their names, both ways
///     one-way <a> <b>       leaves only a → b
///     select <a> <b>        selects their link, which shows its bar
///     pick <a>              taps a's card, which selects it
///     drag <a> <b>          drags a line from a's card and holds it snapped to b's, one way
///     both                  moves the line held onto the "Both ways" pill, by touch a fingertip below it
///     cut <a> <b>           cuts across their link with the scissors and holds the trail
///     release               lets go of what is held
///     tool <name>           takes a tool of the toolbar's: select, cut, …
///     group | ungroup       groups the selected servers; ungroups the group shown first
///     hover-settings        holds the pointer over the first group's settings button
///     press-settings        presses the first group's settings button
///     all | unlink | arrange | fit | undo | clear   the toolbar's commands
@MainActor
enum LinksDemo {
    private static var held: CGPoint?

    static func run(_ step: String, store: AppStore) {
        guard let model = LinksCanvasModel.shown else { return }
        let words = step.split(separator: " ").map(String.init)
        guard let verb = words.first else { return }
        let named = words.dropFirst().compactMap { name in store.linkableServers.first { $0.shortName == name || $0.name == name }?.id }
        let pair = named.count == 2 ? (named[0], named[1]) : nil
        switch verb {
        case "link":
            guard let (a, b) = pair else { return }
            model.command("link_to", ["from": a, "to": b])
        case "one-way":
            guard let (a, b) = pair, let row = row(a, b, in: model) else { return }
            model.command("set_direction", ["a": row.a, "b": row.b, "direction": row.a == a ? "a_to_b" : "b_to_a"])
        case "select":
            guard let (a, b) = pair, let row = row(a, b, in: model) else { return }
            model.command("select_link", ["a": row.a, "b": row.b])
        case "drag":
            guard let (a, b) = pair, let from = frame("server:\(a)", in: model), let to = frame("server:\(b)", in: model) else { return }
            let (start, end) = model.touch ? touchDrag(from: from, to: to) : (CGPoint(x: from.maxX - 1, y: from.midY), CGPoint(x: to.minX - 14, y: to.midY + 6))
            if model.touch { run("pick \(words[1])", store: store) }
            if !model.touch { model.pointer("hover", at: start) }
            model.pointer("down", at: start, touch: model.touch)
            model.pointer("move", at: CGPoint(x: (start.x + end.x) / 2, y: (start.y + end.y) / 2), touch: model.touch)
            model.pointer("move", at: end, touch: model.touch)
            held = end
        case "pick":
            guard let id = named.first, let card = frame("server:\(id)", in: model) else { return }
            let at = CGPoint(x: card.midX, y: card.midY)
            model.pointer("down", at: at, touch: model.touch)
            model.pointer("up", at: at, touch: model.touch)
        case "both":
            guard held != nil, let pill = frame("both_ways", in: model) else { return }
            let at = CGPoint(x: pill.midX, y: model.touch ? pill.maxY + 20 : pill.midY)
            model.pointer("move", at: at, touch: model.touch)
            held = at
        case "cut":
            guard let (a, b) = pair, let link = frame("link:\(a):\(b)", in: model) ?? frame("link:\(b):\(a)", in: model) else { return }
            if model.tool != "cut" { model.command("tool", ["tool": "cut"]) }
            let start = CGPoint(x: link.midX - 30, y: link.midY - 60)
            let end = CGPoint(x: link.midX + 30, y: link.midY + 60)
            model.pointer("down", at: start, touch: model.touch)
            model.pointer("move", at: CGPoint(x: link.midX, y: link.midY), touch: model.touch)
            model.pointer("move", at: end, touch: model.touch)
            held = end
        case "release":
            guard let held else { return }
            model.pointer("up", at: held, touch: model.touch)
            self.held = nil
            if model.tool == "cut" { model.command("tool", ["tool": "cut"]) }
        case "tool":
            guard words.count == 2 else { return }
            model.command("tool", ["tool": words[1]])
        case "hover-settings":
            guard let button = model.elements.first(where: { $0.id.hasPrefix("group-settings:") })?.rect else { return }
            model.pointer("hover", at: CGPoint(x: button.midX, y: button.midY))
        case "press-settings":
            guard let button = model.elements.first(where: { $0.id.hasPrefix("group-settings:") })?.rect else { return }
            let at = CGPoint(x: button.midX, y: button.midY)
            model.pointer("down", at: at, touch: model.touch)
            model.pointer("up", at: at, touch: model.touch)
        case "group": model.command("group_selected")
        case "ungroup":
            guard let element = model.elements.first(where: { $0.id.hasPrefix("group:") }) else { return }
            model.command("ungroup", ["group": String(element.id.dropFirst("group:".count))])
        case "all": model.command("link_all")
        case "unlink": model.command("unlink_all")
        case "arrange": model.command("arrange")
        case "fit": model.command("fit")
        case "undo": model.command("undo")
        case "clear": model.command("clear")
        default: break
        }
    }

    /// By touch, from the handle on the middle of `from`'s side facing `to` to a finger on `to`'s
    /// side facing it, a little off its middle.
    private static func touchDrag(from: CGRect, to: CGRect) -> (CGPoint, CGPoint) {
        let (dx, dy) = (to.midX - from.midX, to.midY - from.midY)
        guard abs(dy) > abs(dx) else {
            let start = CGPoint(x: dx > 0 ? from.maxX : from.minX, y: from.midY)
            return (start, CGPoint(x: dx > 0 ? to.minX + 8 : to.maxX - 8, y: to.midY + 12))
        }
        let start = CGPoint(x: from.midX, y: dy > 0 ? from.maxY : from.minY)
        return (start, CGPoint(x: to.midX + 20, y: dy > 0 ? to.minY + 8 : to.maxY - 8))
    }

    /// The phone list's row of the two servers, which says which of them is `a`.
    private static func row(_ one: String, _ other: String, in model: LinksCanvasModel) -> LinksFrame.Pair? {
        model.pairs.first { Set([$0.a, $0.b]) == Set([one, other]) }
    }

    private static func frame(_ id: String, in model: LinksCanvasModel) -> CGRect? {
        model.elements.first { $0.id == id }?.rect
    }
}
