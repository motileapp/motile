#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What the thread's agent works towards, at the end of its transcript: a line like a tool call's,
/// which opens onto the whole goal, with the button that clears it after it.
final class GoalLineView: FlippedView {
    var onToggle: (() -> Void)?
    var onClear: (() -> Void)?
    var onSelect: (() -> Void)?

    private static let clearGap: CGFloat = 2
    /// The room between the title and the goal.
    private static let detailGap = "  "

    private let header = FlippedView()
    private let highlight = SurfaceView()
    private let icon = SymbolView()
    private let title = TextLabel(font: ToolRowView.titleFont, color: Theme.mutedForeground)
    private let chevron = SymbolView(tint: Theme.mutedStrongerForeground)
    private var clear: RowButton!
    private let surface = SurfaceView()
    private let detail = RowTextView.make()
    private var goal: ThreadGoal?
    private var detailHeight: (width: CGFloat, height: CGFloat)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        highlight.radius = 6
        clear = RowButton(
            title: "", tooltip: "", radius: RowButton.metrics.radius, hover: Theme.backgroundAccentLarger,
            insets: PlatformEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        ) { [weak self] in self?.onClear?() }
        surface.fill = Theme.backgroundSecondary
        surface.radius = Radius.md
        surface.clipsContent()
        surface.addSubview(detail)
        [header, clear, surface].forEach(addSubview)
        [highlight, icon, title, chevron].forEach(header.addSubview)
        detail.onSelect = { [weak self] in self?.onSelect?() }
        header.onHover = { [weak self] point in self?.highlight.fill = point == nil ? .clear : Theme.backgroundAccentLarger }
        header.onPress = { [weak self] _ in self?.onToggle?() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ goal: ThreadGoal) {
        guard goal != self.goal else { return }
        self.goal = goal
        icon.show(goal.symbol, size: ToolRowView.iconSize)
        icon.tint = goal.tint
        title.attributed = Self.title(goal)
        title.breaks = .byTruncatingTail
        clear.rename(goal.action, tip: goal.actionHelp)
        clear.danger = goal.state == .active
        detail.content = Self.detail(goal)
        detailHeight = nil
        header.describe("\(goal.title). \(goal.detail)", button: true)
    }

    func clearSelection() { detail.clearSelection() }

    /// Lays it out from `inset` in a column `width` wide, and says how tall it is.
    func layout(width: CGFloat, inset: CGFloat, open: Bool) -> CGFloat {
        let (line, bleed) = (ToolRowView.line, ToolRowView.bleed)
        let middle = { (height: CGFloat) in (1 + (line - height) / 2).rounded() }
        let (iconSide, chevronSide) = (ToolRowView.iconSide, ToolRowView.chevronSide)
        let clearWidth = clear.width
        let titleX = bleed + ToolRowView.titleX
        let room = width - inset + bleed - titleX - chevronSide - bleed - Self.clearGap - clearWidth
        icon.frame = CGRect(x: bleed, y: middle(iconSide), width: iconSide, height: iconSide)
        title.frame = CGRect(x: titleX, y: middle(scaled(18)), width: max(0, min(title.naturalWidth + 4, room)), height: scaled(18))
        chevron.show(open ? .chevronDown : .chevronRight, size: .xs)
        chevron.frame = CGRect(x: title.frame.maxX + 2, y: middle(chevronSide), width: chevronSide, height: chevronSide)
        header.frame = CGRect(x: inset - bleed, y: 0, width: (chevron.frame.midX + 5.5 + bleed).rounded(), height: ToolRowView.rowHeight)
        highlight.frame = CGRect(x: 0, y: 1, width: header.frame.width, height: line)
        clear.frame = CGRect(x: header.frame.maxX + Self.clearGap, y: 1, width: clearWidth, height: line)
        surface.isHidden = !open
        guard open else { return ToolRowView.rowHeight }

        let wordsIn = ((title.natural.width - title.attributed.size().width) / 2).rounded()
        let boxX = inset + ToolRowView.titleX + wordsIn
        let padding = CGSize(width: 12, height: 8)
        let inner = width - boxX - 2 * padding.width
        let height = detailHeight(forWidth: inner)
        detail.place(CGRect(x: padding.width, y: padding.height, width: inner, height: height))
        surface.frame = CGRect(x: boxX, y: ToolRowView.rowHeight + 3, width: width - boxX, height: height + 2 * padding.height)
        return surface.frame.maxY + 6
    }

    private func detailHeight(forWidth width: CGFloat) -> CGFloat {
        if let detailHeight, detailHeight.width == width { return detailHeight.height }
        let height = detail.height(forWidth: width)
        detailHeight = (width, height)
        return height
    }

    private static func title(_ goal: ThreadGoal) -> NSAttributedString {
        let cut = NSMutableParagraphStyle()
        cut.lineBreakMode = .byTruncatingTail
        let words = { (text: String, color: PlatformColor) in
            NSAttributedString(string: text, attributes: [.font: ToolRowView.titleFont, .foregroundColor: color, .paragraphStyle: cut])
        }
        let title = NSMutableAttributedString(attributedString: words(goal.title + detailGap, goal.tint))
        title.append(words(goal.text, Theme.mutedForeground))
        return title
    }

    private static func detail(_ goal: ThreadGoal) -> NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 3
        return NSAttributedString(
            string: goal.detail, attributes: [.font: PlatformFont.ui(.sm), .foregroundColor: Theme.mutedForeground, .paragraphStyle: style])
    }
}

private extension ThreadGoal {
    var symbol: Symbol {
        switch state {
        case .active: .target
        case .met: .circleCheck
        case .failed: .triangleAlert
        }
    }

    var tint: PlatformColor {
        switch state {
        case .active: Theme.foreground
        case .met: Theme.success
        case .failed: Theme.warning
        }
    }
}
