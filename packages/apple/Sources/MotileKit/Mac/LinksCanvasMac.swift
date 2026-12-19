#if os(macOS)
import AppKit

/// The links canvas on the Mac: the pointer, the trackpad's scroll and pinch, and the keys go to
/// the model; the cursor, the haptics, the menus and the assistive elements come from its frames.
final class LinksCanvasView: LinksSurface, CursorOwner {
    private var tracking: NSTrackingArea?
    /// Sees the window's pointer events before they are routed, so the canvas has every one over
    /// it but those over its controls, whatever lies in the view tree above it.
    private var monitor: Any?
    /// A press began on the canvas: its drag and its release are the canvas's wherever they go.
    private var pressing = false
    /// The wheel was pressed on the canvas, which pans it until it is let go.
    private var panning = false
    /// The pointer was over the canvas at its last move.
    private var inside = false
    /// Takes the pointer, the wheel and the keys; a preview only shows, and a click on it is its card's.
    var takesInput = true

    private static let events: NSEvent.EventTypeMask = [
        .mouseMoved, .leftMouseDown, .leftMouseDragged, .leftMouseUp, .rightMouseDown, .otherMouseDown, .otherMouseDragged, .otherMouseUp,
        .scrollWheel, .magnify,
    ]

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        guard window != nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: Self.events) { [weak self] event in
            guard let self else { return event }
            return self.handle(event) ? nil : event
        }
    }

    override var acceptsFirstResponder: Bool { takesInput }

    override func hitTest(_ point: NSPoint) -> NSView? {
        takesInput ? super.hitTest(point) : nil
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// Keeps the window sending the pointer's moves while it is over the canvas.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    private func point(_ event: NSEvent) -> CGPoint {
        convert(event.locationInWindow, from: nil)
    }

    private static func modifiers(_ flags: NSEvent.ModifierFlags) -> LinksModifiers {
        LinksModifiers(shift: flags.contains(.shift), alt: flags.contains(.option), ctrl: flags.contains(.control), cmd: flags.contains(.command))
    }

    // MARK: The pointer

    /// Whether the canvas takes the event at `point`: it is shown there, and no modal, dropdown or
    /// control of its own lies over it.
    private func takes(at point: CGPoint) -> Bool {
        guard let window, window.isKeyWindow, !isHiddenOrHasHiddenAncestor, visibleRect.contains(point) else { return false }
        guard Modals.noneShown, !DropdownBackdrop.isShown(in: window) else { return false }
        return !(model?.control(at: point) ?? false)
    }

    /// Hands the event to the model; says whether it was the canvas's, which keeps it from the views.
    private func handle(_ event: NSEvent) -> Bool {
        guard takesInput, let model, event.window === window else { return false }
        let at = point(event)
        let modifiers = Self.modifiers(event.modifierFlags)
        switch event.type {
        case .leftMouseDragged:
            guard pressing else { return false }
            model.pointer("move", at: at, modifiers: modifiers)
            return true
        case .leftMouseUp:
            guard pressing else { return false }
            pressing = false
            model.pointer("up", at: at, modifiers: modifiers)
            return true
        case .otherMouseDragged:
            guard panning else { return false }
            model.pointer("move", at: at, button: .middle, modifiers: modifiers)
            return true
        case .otherMouseUp:
            guard panning else { return false }
            panning = false
            model.pointer("up", at: at, button: .middle, modifiers: modifiers)
            return true
        case .mouseMoved:
            let over = takes(at: at)
            defer { inside = over }
            if over {
                model.pointer("hover", at: at, modifiers: modifiers)
            } else if inside {
                model.pointer("exit", at: at)
            }
            return false
        default:
            break
        }
        guard takes(at: at) else { return false }
        switch event.type {
        case .leftMouseDown:
            pressing = true
            window?.makeFirstResponder(self)
            model.pointer("down", at: at, modifiers: modifiers)
        case .rightMouseDown:
            window?.makeFirstResponder(self)
            model.pointer("down", at: at, button: .secondary, modifiers: modifiers)
        case .otherMouseDown:
            guard event.buttonNumber == 2, !pressing else { return false }
            panning = true
            model.pointer("down", at: at, button: .middle, modifiers: modifiers)
        case .scrollWheel:
            let wheel = !event.hasPreciseScrollingDeltas
            let lines: CGFloat = wheel ? 10 : 1
            let (dx, dy) = (event.scrollingDeltaX * lines, event.scrollingDeltaY * lines)
            model.scroll(at: at, dx: dx, dy: dy, modifiers: modifiers, zoom: wheel && wheelZooms)
        case .magnify:
            model.pinch(at: at, scale: 1 + event.magnification)
        default:
            return false
        }
        return true
    }

    override func mouseExited(with event: NSEvent) {
        guard inside, !pressing else { return }
        inside = false
        model?.pointer("exit", at: point(event))
    }

    /// The monitor has the presses; these keep AppKit from passing them on.
    override func mouseDown(with event: NSEvent) {}

    override func mouseDragged(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {}

    override func rightMouseDown(with event: NSEvent) {}

    override func otherMouseDown(with event: NSEvent) {}

    func cursor(at point: CGPoint) -> NSCursor {
        switch model?.cursor {
        case "pointer": .pointingHand
        case "grab": .openHand
        case "grabbing": .closedHand
        case "crosshair": .crosshair
        case "not_allowed": .operationNotAllowed
        default: .arrow
        }
    }

    func cursorChanged() {
        PointerCursor.refresh()
    }

    // MARK: Keys

    override func keyDown(with event: NSEvent) {
        guard let key = Self.key(event), model?.key(key, modifiers: Self.modifiers(event.modifierFlags)) == true else {
            return super.keyDown(with: event)
        }
    }

    /// ⌘Z, ⌘A, ⌘+, ⌘− and ⌘0 are the canvas's while it has the keys, before the menus have them.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self, event.modifierFlags.contains(.command), let key = Self.key(event) else {
            return super.performKeyEquivalent(with: event)
        }
        guard model?.key(key, modifiers: Self.modifiers(event.modifierFlags)) == true else { return super.performKeyEquivalent(with: event) }
        return true
    }

    override func keyUp(with event: NSEvent) {
        guard let key = Self.key(event), key == "space" else { return super.keyUp(with: event) }
        model?.key(key, modifiers: Self.modifiers(event.modifierFlags), down: false)
    }

    /// The core's name for the key: its letter, digit or sign, or what it does.
    private static func key(_ event: NSEvent) -> String? {
        let named: [UInt16: String] = [
            51: "backspace", 117: "delete", 53: "escape", 48: "tab", 123: "left", 124: "right", 125: "down", 126: "up",
            36: "return", 76: "enter", 49: "space",
        ]
        if let name = named[event.keyCode] { return name }
        guard let character = event.charactersIgnoringModifiers?.lowercased().first else { return nil }
        return String(character)
    }

    // MARK: What frames ask for

    func play(_ haptic: String) {
        let pattern: NSHapticFeedbackManager.FeedbackPattern = haptic == "snap" ? .alignment : .levelChange
        NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
    }

    /// Opens the frame's menu where it says, in the view.
    func present(_ menu: LinksFrame.Menu) {
        let shown = NSMenu(items: menu.items) { [weak self] command in self?.model?.command(command) }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            shown.popUp(positioning: nil, at: CGPoint(x: menu.x, y: menu.y), in: self)
        }
    }

    // MARK: Accessibility

    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityRole() -> NSAccessibility.Role? { .group }

    override func accessibilityLabel() -> String? { "Connected servers" }

    override func accessibilityChildren() -> [Any]? {
        if let builtElements { return builtElements }
        let made: [AnyObject] = (model?.elements ?? []).map { element in
            let made = NSAccessibilityElement()
            made.setAccessibilityParent(self)
            made.setAccessibilityRole(element.id.hasPrefix("link:") ? .button : .group)
            made.setAccessibilityLabel(element.label)
            made.setAccessibilityValue(element.value)
            made.setAccessibilityFrameInParentSpace(element.rect)
            made.setAccessibilityCustomActions(element.actions.map { action in
                NSAccessibilityCustomAction(name: action.title) { [weak self] in
                    self?.model?.command(action.command)
                    return true
                }
            })
            return made
        }
        builtElements = made
        return made
    }
}

extension NSMenu {
    /// A menu of the canvas's items: separators, submenus, and items that send their command.
    convenience init(items: [LinksFrame.MenuItem], send: @escaping (CanvasJSON) -> Void) {
        self.init()
        autoenablesItems = false
        for item in items {
            guard item.separator != true else {
                addItem(.separator())
                continue
            }
            let command = item.command
            let made = ActionMenuItem(title: item.title ?? "") { command.map(send) }
            made.isEnabled = item.disabled != true
            made.state = item.checked == true ? .on : .off
            made.image = item.symbol.flatMap(Symbol.init(lucide:)).map { .symbol($0, size: .md) }
            if let children = item.children, !children.isEmpty { made.submenu = NSMenu(items: children, send: send) }
            addItem(made)
        }
    }
}
#endif
