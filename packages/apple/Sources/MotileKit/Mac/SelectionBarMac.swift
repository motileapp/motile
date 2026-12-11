#if os(macOS)
import AppKit

/// What a selection of a reply can do, shown over it once the pointer lets it go: a popover's card
/// of buttons, each a symbol and words in the colour of text.
final class SelectionBar: FlippedView {
    struct Action {
        let symbol: Symbol
        let title: String
        let run: () -> Void
    }

    static let control = ControlSize.regular
    /// The room around the buttons, alike on every side.
    static let inset: CGFloat = 4
    static let height = control.height + 2 * inset
    /// Concentric with its buttons' corners.
    static let radius = control.radius + inset
    /// What is drawn between two buttons' lights. Their presses meet across it.
    static let gap: CGFloat = 2

    private let face = SurfaceView()
    private var buttons: [SelectionBarButton] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        face.fill = Surface.popover.platform
        face.stroke = Surface.popover.platformBorder
        face.radius = Self.radius
        face.drop = (.md, .shadow)
        addSubview(face)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(_ actions: [Action]) {
        buttons.forEach { $0.removeFromSuperview() }
        buttons = actions.enumerated().map { index, action in
            SelectionBarButton(action, leading: index == 0 ? 0 : Self.gap / 2, trailing: index == actions.count - 1 ? 0 : Self.gap / 2)
        }
        buttons.forEach { addSubview($0) }
        frame.size = CGSize(width: buttons.reduce(2 * Self.inset) { $0 + $1.width }, height: Self.height)
        layoutNow()
    }

    override var frame: CGRect {
        didSet { layoutNow() }
    }

    override func layoutNow() {
        face.frame = bounds
        var x = Self.inset
        for button in buttons {
            button.frame = CGRect(x: x, y: Self.inset, width: button.width, height: Self.control.height)
            x += button.width
        }
    }
}

/// A button of the selection bar, lit as a menu's row is under the pointer.
private final class SelectionBarButton: FlippedView {
    private static let control = SelectionBar.control
    private static let font = PlatformFont.ui(control.textSize)
    private static let titleHeight = scaled(16)

    private let highlight = SurfaceView()
    private let symbol: SymbolView
    private let title = TextLabel(font: SelectionBarButton.font, color: Theme.foreground)
    /// How far its light stands in from its sides, toward its neighbours.
    private let lightLeading: CGFloat
    private let lightTrailing: CGFloat

    init(_ action: SelectionBar.Action, leading: CGFloat, trailing: CGFloat) {
        lightLeading = leading
        lightTrailing = trailing
        symbol = SymbolView(action.symbol, size: Self.control.symbol, tint: Theme.foreground)
        super.init(frame: .zero)
        highlight.radius = Self.control.radius
        addSubview(highlight)
        addSubview(symbol)
        title.string = action.title
        addSubview(title)
        describe(action.title, button: true)
        onPress = { _ in action.run() }
        onHover = { [weak self] point in self?.highlight.fill = point == nil ? .clear : Surface.popover.platform(.row) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private var leading: CGFloat { Self.control.padding - Self.control.symbolOutset }

    private var words: CGFloat { ceil(title.string.size(withAttributes: [.font: Self.font]).width) }

    var width: CGFloat {
        lightLeading + leading + Self.control.symbolSide + Self.control.gap + words + Self.control.padding + lightTrailing
    }

    override var frame: CGRect {
        didSet { layoutNow() }
    }

    override func layoutNow() {
        highlight.frame = CGRect(x: lightLeading, y: 0, width: bounds.width - lightLeading - lightTrailing, height: bounds.height)
        let side = Self.control.symbolSide
        symbol.frame = CGRect(x: highlight.frame.minX + leading, y: ((bounds.height - side) / 2).rounded(), width: side, height: side)
        // The Mac's field draws its words a little in from its sides.
        let room = max(0, (title.natural.width - words) / 2)
        let x = symbol.frame.maxX + Self.control.gap - room
        title.frame = CGRect(x: x, y: ((bounds.height - Self.titleHeight) / 2).rounded(), width: words + 2 * room, height: Self.titleHeight)
    }
}
#endif
