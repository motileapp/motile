import Foundation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A page the bot saved, as a card with its title and what it is for, which opens the page.
final class PageCardRowView: RowView {
    private static let gap: CGFloat = 6
    private static let cardHeight = FileCard.height
    private static let tileSide = scaled(36)
    private static let inset = (cardHeight - tileSide) / 2
    private static let lineHeight = scaled(16)
    /// The button is as far from the card's side as from its top and bottom.
    private static let buttonMargin = (cardHeight - RowButton.metrics.height) / 2

    static var height: CGFloat { cardHeight + gap * 2 }

    private let holder = PageCardHolder()
    private let card = SurfaceView()
    private let tile = SurfaceView()
    private let icon = SymbolView(.layoutDashboard, size: ControlSize.large.symbol, tint: Theme.mutedForeground)
    private let title = TextLabel(font: .ui(.sm, weight: .medium), color: Theme.foreground)
    private let detail = TextLabel(font: .ui(.xs), color: Theme.mutedForeground)
    private var openButton: RowButton!
    private var slug = ""
    private var botID: String?

    override init(frame: CGRect) {
        super.init(frame: frame)
        card.fill = Theme.backgroundSecondary
        card.stroke = Theme.border
        card.radius = Radius.lg
        addSubview(holder)
        holder.addSubview(card)
        tile.radius = Radius.md
        tile.fill = Theme.backgroundSecondaryAccent
        card.addSubview(tile)
        tile.addSubview(icon)
        card.addSubview(title)
        card.addSubview(detail)
        openButton = RowButton(
            title: "Open",
            tooltip: "Open the page",
            radius: RowButton.metrics.radius,
            bordered: true,
            hover: Theme.backgroundSecondaryAccent,
            rest: Theme.background,
            insets: PlatformEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        ) { [weak self] in self?.open() }
        openButton.takesFirstClick = true
        card.addSubview(openButton)
        holder.button = openButton
        holder.pointer = .hand
        holder.takesFirstClick = true
        holder.onPress = { [weak self] _ in self?.open() }
        holder.onHover = { [weak self] point in
            guard let self else { return }
            let lit = point.map { self.holder.takesPress(at: $0) } ?? false
            self.card.fill = lit ? Theme.backgroundSecondaryAccent : Theme.backgroundSecondary
            self.tile.fill = lit ? Theme.backgroundSecondaryAccentStronger : Theme.backgroundSecondaryAccent
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func configure(_ row: RowModel) {
        super.configure(row)
        guard case .page(let page) = row.kind else { return }
        slug = page.slug
        botID = page.botID
        title.string = page.title
        detail.string = page.text
        holder.describe("\(page.title), \(page.text)", button: true)
        openButton.dim()
    }

    private func open() {
        owner?.openPage(slug: slug, botID: botID)
    }

    override func layout(width: CGFloat) -> CGFloat {
        let room = margins(above: Self.gap, below: Self.gap)
        holder.frame = CGRect(x: 0, y: room.above, width: min(width, FileCard.widest), height: Self.cardHeight)
        card.frame = holder.bounds
        let bounds = card.bounds
        tile.frame = CGRect(x: Self.inset, y: Self.inset, width: Self.tileSide, height: Self.tileSide)
        icon.frame = tile.bounds
        let buttonWidth = openButton.width
        openButton.frame = CGRect(
            x: bounds.width - Self.buttonMargin - buttonWidth, y: Self.buttonMargin, width: buttonWidth, height: RowButton.metrics.height
        )
        let x = tile.frame.maxX + Self.inset - 4
        let end = openButton.frame.minX - Self.inset
        let top = ((bounds.height - Self.lineHeight * 2 - 2) / 2).rounded()
        title.frame = CGRect(x: x, y: top, width: max(0, end - x), height: Self.lineHeight)
        detail.frame = CGRect(x: x, y: top + Self.lineHeight + 2, width: max(0, end - x), height: Self.lineHeight)
        return room.above + Self.cardHeight + room.below
    }
}

/// The card's press and hover, which leave its button to itself, as a file card's do.
private final class PageCardHolder: FlippedView {
    weak var button: PlatformView?

    override func takesPress(at point: CGPoint) -> Bool {
        guard bounds.contains(point) else { return false }
        guard let button, !button.isHidden else { return true }
        return !button.frame.contains(point)
    }
}
