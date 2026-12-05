#if os(iOS)
import UIKit
import UIKit.UIGestureRecognizerSubclass

/// The links canvas on iOS: a finger, or two that pinch, a pointer's hover and scroll, and a
/// keyboard's keys go to the model; the haptics, the menus and the assistive elements come from
/// its frames. It keeps the touches that start on it, so a list it lies in doesn't scroll.
final class LinksCanvasView: LinksSurface, UIEditMenuInteractionDelegate {
    private lazy var editMenu = UIEditMenuInteraction(delegate: self)
    private var shownMenu: LinksFrame.Menu?
    private let light = UIImpactFeedbackGenerator(style: .light)
    private let medium = UIImpactFeedbackGenerator(style: .medium)

    override init(frame: CGRect) {
        super.init(frame: frame)
        addGestureRecognizer(LinksTouches(canvas: self))
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:))))
        let scroll = UIPanGestureRecognizer(target: self, action: #selector(scrolled(_:)))
        scroll.allowedScrollTypesMask = .continuous
        scroll.allowedTouchTypes = []
        addGestureRecognizer(scroll)
        let wheel = UIPanGestureRecognizer(target: self, action: #selector(wheeled(_:)))
        wheel.allowedScrollTypesMask = .discrete
        wheel.allowedTouchTypes = []
        addGestureRecognizer(wheel)
        addInteraction(editMenu)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    static func modifiers(_ flags: UIKeyModifierFlags) -> LinksModifiers {
        LinksModifiers(shift: flags.contains(.shift), alt: flags.contains(.alternate), ctrl: flags.contains(.control), cmd: flags.contains(.command))
    }

    @objc private func hovered(_ recognizer: UIHoverGestureRecognizer) {
        let point = recognizer.location(in: self)
        switch recognizer.state {
        case .began, .changed: model?.pointer("hover", at: point, modifiers: Self.modifiers(recognizer.modifierFlags))
        default: model?.pointer("exit", at: point)
        }
    }

    private var scrolledTo = CGPoint.zero

    @objc private func scrolled(_ recognizer: UIPanGestureRecognizer) {
        scroll(recognizer, zoom: false)
    }

    /// A mouse's wheel, which zooms the canvas while it fills the screen.
    @objc private func wheeled(_ recognizer: UIPanGestureRecognizer) {
        scroll(recognizer, zoom: wheelZooms)
    }

    private func scroll(_ recognizer: UIPanGestureRecognizer, zoom: Bool) {
        if recognizer.state == .began { scrolledTo = .zero }
        let moved = recognizer.translation(in: self)
        defer { scrolledTo = moved }
        guard recognizer.state == .changed else { return }
        model?.scroll(
            at: recognizer.location(in: self), dx: moved.x - scrolledTo.x, dy: moved.y - scrolledTo.y,
            modifiers: Self.modifiers(recognizer.modifierFlags), zoom: zoom)
    }

    func cursorChanged() {}

    // MARK: Keys

    override var canBecomeFirstResponder: Bool { true }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var unused = Set<UIPress>()
        for press in presses {
            guard let key = press.key, let name = Self.name(key),
                model?.key(name, modifiers: Self.modifiers(key.modifierFlags)) == true
            else {
                unused.insert(press)
                continue
            }
        }
        guard !unused.isEmpty else { return }
        super.pressesBegan(unused, with: event)
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        for press in presses {
            guard let key = press.key, Self.name(key) == "space" else { continue }
            model?.key("space", modifiers: Self.modifiers(key.modifierFlags), down: false)
        }
        super.pressesEnded(presses, with: event)
    }

    private static func name(_ key: UIKey) -> String? {
        let named: [UIKeyboardHIDUsage: String] = [
            .keyboardDeleteOrBackspace: "backspace", .keyboardDeleteForward: "delete", .keyboardEscape: "escape", .keyboardTab: "tab",
            .keyboardLeftArrow: "left", .keyboardRightArrow: "right", .keyboardUpArrow: "up", .keyboardDownArrow: "down",
            .keyboardReturnOrEnter: "return", .keypadEnter: "enter", .keyboardSpacebar: "space",
        ]
        if let name = named[key.keyCode] { return name }
        guard let character = key.charactersIgnoringModifiers.lowercased().first else { return nil }
        return String(character)
    }

    // MARK: What frames ask for

    func play(_ haptic: String) {
        let generator = haptic == "snap" ? light : medium
        generator.impactOccurred()
        generator.prepare()
    }

    /// Opens the frame's menu at the point it says.
    func present(_ menu: LinksFrame.Menu) {
        shownMenu = menu
        editMenu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: menu.x, y: menu.y)))
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let shownMenu else { return nil }
        return UIMenu(children: elements(shownMenu.items))
    }

    /// The items, the runs between separators each a section of their own.
    private func elements(_ items: [LinksFrame.MenuItem]) -> [UIMenuElement] {
        var sections: [[UIMenuElement]] = [[]]
        for item in items {
            guard item.separator != true else {
                sections.append([])
                continue
            }
            sections[sections.count - 1].append(element(item))
        }
        let filled = sections.filter { !$0.isEmpty }
        guard filled.count > 1 else { return filled.first ?? [] }
        return filled.map { UIMenu(options: .displayInline, children: $0) }
    }

    private func element(_ item: LinksFrame.MenuItem) -> UIMenuElement {
        let image = item.symbol.flatMap(Symbol.init(lucide:)).map { UIImage.symbol($0, size: .md) }
        if let children = item.children, !children.isEmpty {
            return UIMenu(title: item.title ?? "", image: image, children: elements(children))
        }
        var attributes: UIMenuElement.Attributes = []
        if item.destructive == true { attributes.insert(.destructive) }
        if item.disabled == true { attributes.insert(.disabled) }
        let command = item.command
        return UIAction(title: item.title ?? "", image: image, attributes: attributes, state: item.checked == true ? .on : .off) { [weak self] _ in
            guard let command else { return }
            self?.model?.command(command)
        }
    }

    // MARK: Accessibility

    override var isAccessibilityElement: Bool {
        get { false }
        set {}
    }

    override var accessibilityElements: [Any]? {
        get {
            if let builtElements { return builtElements }
            let made: [AnyObject] = (model?.elements ?? []).map { element in
                let made = UIAccessibilityElement(accessibilityContainer: self)
                made.accessibilityLabel = element.label
                made.accessibilityValue = element.value
                made.accessibilityFrameInContainerSpace = element.rect
                made.accessibilityTraits = element.id.hasPrefix("link:") ? .button : []
                made.accessibilityCustomActions = element.actions.map { action in
                    UIAccessibilityCustomAction(name: action.title) { [weak self] _ in
                        self?.model?.command(action.command)
                        return true
                    }
                }
                return made
            }
            builtElements = made
            return made
        }
        set {}
    }
}

/// Every touch that starts on the canvas, from its first moment: one finger is the pointer, a
/// second lands as a pinch that cancels what the first did. It begins at once, before a scroll
/// around the canvas can, and nothing else takes its touches from it.
private final class LinksTouches: UIGestureRecognizer {
    private weak var canvas: LinksCanvasView?
    private var tracked: [UITouch] = []
    /// Two fingers pinch: how far apart they were and where their middle was, last.
    private var pinch: (distance: CGFloat, middle: CGPoint)?
    /// A pinch ended with fingers still down: nothing happens until they all lift.
    private var spent = false

    init(canvas: LinksCanvasView) {
        self.canvas = canvas
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
    }

    override func canBePrevented(by preventing: UIGestureRecognizer) -> Bool { false }

    private var model: LinksCanvasModel? { canvas?.model }

    private func point(_ touch: UITouch) -> CGPoint { touch.location(in: canvas) }

    private func modifiers(_ event: UIEvent) -> LinksModifiers { LinksCanvasView.modifiers(event.modifierFlags) }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        tracked.append(contentsOf: touches)
        state = state == .possible ? .began : .changed
        guard !spent, pinch == nil else { return }
        if tracked.count == 1, let touch = tracked.first {
            canvas?.becomeFirstResponder()
            let direct = touch.type == .direct || touch.type == .pencil
            let button: LinksButton = event.buttonMask.contains(.button(3)) ? .middle : .primary
            model?.pointer("down", at: point(touch), button: button, modifiers: modifiers(event), touch: direct)
            return
        }
        model?.pointer("cancel", at: point(tracked[0]))
        pinch = measure()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .changed
        guard !spent else { return }
        guard let last = pinch else {
            guard let touch = tracked.first else { return }
            let direct = touch.type == .direct || touch.type == .pencil
            model?.pointer("move", at: point(touch), modifiers: modifiers(event), touch: direct)
            return
        }
        guard let now = measure() else { return }
        pinch = now
        let scale = last.distance > 0 ? now.distance / last.distance : 1
        model?.pinch(at: now.middle, scale: scale, dx: now.middle.x - last.middle.x, dy: now.middle.y - last.middle.y)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        let alone = tracked.count == 1 && pinch == nil && !spent
        if alone, let touch = tracked.first {
            let direct = touch.type == .direct || touch.type == .pencil
            model?.pointer("up", at: point(touch), modifiers: modifiers(event), touch: direct)
        }
        lift(touches)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        if pinch == nil, !spent, let touch = tracked.first { model?.pointer("cancel", at: point(touch)) }
        lift(touches)
    }

    private func lift(_ touches: Set<UITouch>) {
        tracked.removeAll { touches.contains($0) }
        if pinch != nil, tracked.count < 2 {
            pinch = nil
            spent = !tracked.isEmpty
        }
        guard tracked.isEmpty else { return }
        state = .ended
    }

    override func reset() {
        tracked = []
        pinch = nil
        spent = false
    }

    private func measure() -> (distance: CGFloat, middle: CGPoint)? {
        guard tracked.count >= 2 else { return nil }
        let one = point(tracked[0])
        let other = point(tracked[1])
        return (hypot(one.x - other.x, one.y - other.y), CGPoint(x: (one.x + other.x) / 2, y: (one.y + other.y) / 2))
    }
}
#endif
