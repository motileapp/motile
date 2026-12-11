#if os(macOS)
import AppKit
import SwiftUI

/// Puts the code view in SwiftUI.
struct CodeViewRepresentable: NSViewRepresentable {
    let document: CodeDocument
    var collapsed: Set<String> = []
    var reveal: (path: String, count: Int)?
    var lines: CodeLines?
    var marks = CodeMarks()
    let find: CodeFind
    let findRequest: CodeFindRequest
    var onToggle: (String) -> Void = { _ in }
    var onOpenFile: (String) -> Void = { _ in }
    var onViewed: (String) -> Void = { _ in }
    var onComment: (CodeSheet.Place) -> Void = { _ in }
    var onMedia: (CodeFile) -> Void = { _ in }
    var onOpenMedia: (CodeFile) -> Void = { _ in }

    func makeNSView(context: Context) -> CodeView { CodeView() }

    func updateNSView(_ view: CodeView, context: Context) {
        view.putAway(context.environment.putAway)
        view.onToggle = onToggle
        view.onOpenFile = onOpenFile
        view.onViewed = onViewed
        view.onComment = onComment
        view.onMedia = onMedia
        view.onOpenMedia = onOpenMedia
        view.mark(marks)
        view.show(document, collapsed: collapsed)
        if let reveal { view.reveal(reveal.path, count: reveal.count) }
        if let lines { view.reveal(lines) }
        view.find(find, findRequest)
    }
}

/// Shows the files of a diff one under the other, or one whole file. Only the lines on screen
/// are drawn, so a document of any length costs what is seen of it.
final class CodeView: NSView {
    var onToggle: (String) -> Void = { _ in }
    var onOpenFile: (String) -> Void = { _ in }
    var onViewed: (String) -> Void = { _ in }
    var onComment: (CodeSheet.Place) -> Void = { _ in }
    var onMedia: (CodeFile) -> Void = { _ in }
    var onOpenMedia: (CodeFile) -> Void = { _ in }

    private let scrollView = NSScrollView()
    private let canvas = CodeCanvas()
    private let pinned = PinnedHeading()
    fileprivate lazy var finder = CodeFinder(sheet: canvas.sheet)
    private var revealed = 0
    private var wanted: String?
    private var linesRevealed = 0
    private var wantedLines: CodeLines?
    private var lastX: CGFloat = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        // The pinned heading leaves through the top, under the bar above.
        clipsToBounds = true
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.documentView = canvas
        scrollView.contentView.postsBoundsChangedNotifications = true
        addSubview(scrollView)
        pinned.canvas = canvas
        pinned.isHidden = true
        addSubview(pinned)
        canvas.owner = self
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scrollView.contentView)
        NotificationCenter.default.addObserver(self, selector: #selector(coloured(_:)), name: .codeColoured, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(pictured(_:)), name: .codeMedia, object: nil)
        sheet.wantsMedia = { [weak self] file in self?.onMedia(file) }
        finder.visible = { [weak self] in self?.scrollView.contentView.bounds ?? .zero }
        finder.scroll = { [weak self] point in self?.scroll(to: point) }
        finder.redraw = { [weak self] in self?.canvas.needsDisplay = true }
        finder.openFile = { [weak self] path in self?.onToggle(path) }
        finder.takeKeys = { [weak self] in
            guard let self else { return }
            window?.makeFirstResponder(canvas)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    override var isFlipped: Bool { true }

    private var sheet: CodeSheet { canvas.sheet }

    override func layout() {
        super.layout()
        scrollView.frame = bounds
        if sheet.fit(width: scrollView.contentSize.width) { canvas.needsDisplay = true }
        canvas.fit(to: scrollView.contentSize)
        place()
    }

    func mark(_ marks: CodeMarks) {
        guard sheet.marks != marks else { return }
        sheet.marks = marks
        canvas.needsDisplay = true
        pinned.needsDisplay = true
    }

    func show(_ document: CodeDocument, collapsed: Set<String>) {
        guard sheet.document !== document || sheet.collapsed != collapsed else { return }
        let same = sheet.document?.id == document.id
        let anchor = same ? sheet.anchor(at: scrollView.contentView.bounds.minY) : nil
        canvas.set(document, collapsed: collapsed, size: scrollView.contentSize)
        let y = anchor.map { sheet.offset(of: $0) } ?? 0
        let x = same ? scrollView.contentView.bounds.minX : 0
        scroll(to: NSPoint(x: x, y: y))
        bringWantedIntoView()
        finder.laidOut()
    }

    func find(_ find: CodeFind, _ request: CodeFindRequest) {
        finder.find = find
        find.selectedText = { [weak self] in self?.sheet.selectedText }
        finder.update(request)
    }

    /// Brings the file's heading to the top, now or once the document that has it is shown.
    func reveal(_ path: String, count: Int) {
        guard count != revealed else { return }
        revealed = count
        wanted = path
        bringWantedIntoView()
    }

    /// Selects the lines and brings them into view with a few above them, now or once the file is shown.
    func reveal(_ lines: CodeLines) {
        guard lines.count != linesRevealed else { return }
        linesRevealed = lines.count
        wantedLines = lines
        bringWantedIntoView()
    }

    private func bringWantedIntoView() {
        if let lines = wantedLines, let top = sheet.select(lines) {
            wantedLines = nil
            canvas.needsDisplay = true
            scroll(to: NSPoint(x: 0, y: top - CodeSheet.lineHeight * 3))
        }
        guard let path = wanted, let top = sheet.top(ofFile: path) else { return }
        wanted = nil
        scroll(to: NSPoint(x: 0, y: top))
    }

    private func scroll(to point: NSPoint) {
        let limit = max(0, canvas.frame.height - scrollView.contentSize.height)
        scrollView.contentView.scroll(to: NSPoint(x: max(0, point.x), y: min(max(0, point.y), limit)))
        scrollView.reflectScrolledClipView(scrollView.contentView)
        place()
    }

    @objc private func scrolled() {
        place()
        pointerMoved()
        // What stays at the left edge is drawn again where the edge is now.
        let x = scrollView.contentView.bounds.minX
        guard x != lastX else { return }
        lastX = x
        canvas.needsDisplay = true
    }

    @objc private func coloured(_ notification: Notification) {
        guard notification.object as AnyObject? === sheet.document, let file = notification.userInfo?["file"] as? Int else { return }
        sheet.recolour(file: file)
        canvas.needsDisplay = true
    }

    /// A picture has arrived and takes the room it needs, while what is at the top stays there.
    @objc private func pictured(_ notification: Notification) {
        guard let document = sheet.document, document.files.contains(where: { $0.media === notification.object as AnyObject? }) else { return }
        let anchor = sheet.anchor(at: scrollView.contentView.bounds.minY)
        canvas.set(document, collapsed: sheet.collapsed, size: scrollView.contentSize)
        guard let anchor else { return }
        scroll(to: NSPoint(x: scrollView.contentView.bounds.minX, y: sheet.offset(of: anchor)))
    }

    /// Keeps the heading of the file whose lines are at the top in view, until the next file's
    /// heading pushes it out.
    private func place() {
        let visible = scrollView.contentView.bounds
        guard let heading = sheet.pinnedHeading(at: visible.minY) else {
            pinned.isHidden = true
            return
        }
        pinned.isHidden = false
        pinned.file = heading.file
        pinned.frame = NSRect(x: 0, y: heading.offset, width: scrollView.contentSize.width, height: CodeSheet.headingHeight)
        pinned.needsDisplay = true
    }

    /// Lights the heading under the pointer, and its button, where the pointer is now.
    fileprivate func pointerMoved() {
        guard let window else { return }
        let point = convert(window.mouseLocationOutsideOfEventStream, from: nil)
        let lit = bounds.contains(point) ? heading(at: point) : nil
        guard lit != sheet.lit else { return }
        sheet.lit = lit
        canvas.needsDisplay = true
        pinned.needsDisplay = true
    }

    /// The heading at the point, and the part of it there.
    private func heading(at point: NSPoint) -> CodeSheet.LitHeading? {
        if !pinned.isHidden, pinned.frame.contains(point) {
            return CodeSheet.LitHeading(file: pinned.file, press: sheet.headingPress(at: point.x, width: pinned.bounds.width, file: pinned.file))
        }
        let visible = canvas.visibleRect
        let inCanvas = canvas.convert(point, from: self)
        guard sheet.document?.headed == true, let block = sheet.block(at: inCanvas.y), inCanvas.y < block.linesTop else { return nil }
        return CodeSheet.LitHeading(file: block.file, press: sheet.headingPress(at: inCanvas.x - visible.minX, width: visible.width, file: block.file))
    }

    fileprivate func pressedHeading(of file: Int, at x: CGFloat, width: CGFloat) {
        guard let document = sheet.document else { return }
        let path = document.files[file].path
        switch sheet.headingPress(at: x, width: width, file: file) {
        case .open: return onOpenFile(path)
        case .viewed: return onViewed(path)
        case .toggle: break
        }
        // A file that is closed from under its pinned heading leaves the view at its heading.
        if let top = sheet.top(ofFile: path), top < scrollView.contentView.bounds.minY {
            scroll(to: NSPoint(x: scrollView.contentView.bounds.minX, y: top))
        }
        onToggle(path)
    }
}

/// The heading of the file whose lines are at the top of the view, over them.
private final class PinnedHeading: NSView {
    weak var canvas: CodeCanvas?
    var file = 0

    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        canvas?.sheet.drawHeading(of: file, in: bounds, lineAbove: false)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with event: NSEvent) { canvas?.owner?.pointerMoved() }
    override func mouseExited(with event: NSEvent) { canvas?.owner?.pointerMoved() }

    override func mouseDown(with event: NSEvent) {
        canvas?.owner?.pressedHeading(of: file, at: convert(event.locationInWindow, from: nil).x, width: bounds.width)
    }
}

/// Draws the sheet, and selects in it with the pointer.
private final class CodeCanvas: NSView, NSMenuItemValidation, CursorOwner {
    let sheet = CodeSheet()
    weak var owner: CodeView?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    // The numbers stay at the left edge while the lines move sideways, so every scroll draws anew.
    override class var isCompatibleWithResponsiveScrolling: Bool { false }

    override func viewDidChangeEffectiveAppearance() {
        sheet.forgetLines()
        needsDisplay = true
    }

    func set(_ document: CodeDocument, collapsed: Set<String>, size: NSSize) {
        sheet.set(document, collapsed: collapsed, width: size.width)
        fit(to: size)
        needsDisplay = true
    }

    func fit(to size: NSSize) {
        let wanted = NSSize(width: max(size.width, sheet.contentSize.width), height: max(size.height, sheet.contentSize.height))
        guard frame.size != wanted else { return }
        setFrameSize(wanted)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        sheet.draw(visible: visibleRect, dirty: dirtyRect, in: context)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    /// The line under the pointer shows that it can be commented on, while the pointer is on
    /// the numbers.
    override func mouseMoved(with event: NSEvent) {
        owner?.pointerMoved()
        let point = convert(event.locationInWindow, from: nil)
        var hovered: (file: Int, line: Int)?
        if isUnderPointer(event), sheet.marks.commentable, sheet.inGutter(point.x - visibleRect.minX), let block = sheet.block(at: point.y),
            point.y >= block.linesTop, let place = sheet.place(at: point), sheet.commentable(place) != nil
        {
            hovered = (place.file, place.line)
        }
        guard hovered?.file != sheet.hovered?.file || hovered?.line != sheet.hovered?.line else { return }
        sheet.hovered = hovered
        needsDisplay = true
    }

    func cursor(at point: CGPoint) -> NSCursor {
        if sheet.hovered != nil { return .pointingHand }
        return sheet.selectsText(at: point, x: point.x - visibleRect.minX) ? .iBeam : .arrow
    }

    override func mouseExited(with event: NSEvent) {
        owner?.pointerMoved()
        guard sheet.hovered != nil else { return }
        sheet.hovered = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let point = convert(event.locationInWindow, from: nil)
        guard let block = sheet.block(at: point.y) else { return }
        if sheet.document?.headed == true, point.y < block.linesTop {
            owner?.pressedHeading(of: block.file, at: point.x - visibleRect.minX, width: visibleRect.width)
            return
        }
        if sheet.onMedia(point, of: block), let file = sheet.document?.files[block.file] {
            owner?.onOpenMedia(file)
            return
        }
        if sheet.marks.commentable, sheet.inGutter(point.x - visibleRect.minX), let place = sheet.place(at: point),
            sheet.commentable(place) != nil
        {
            owner?.onComment(place)
            return
        }
        guard let start = sheet.place(at: point) else { return }
        // A press on the numbers selects whole lines, as a third click does.
        let reach: CodeSheet.Reach =
            event.clickCount >= 3 || sheet.inGutter(point.x - visibleRect.minX) ? .line : event.clickCount == 2 ? .word : .letter
        let shifted = event.modifierFlags.contains(.shift) ? sheet.extending(to: start) : nil
        let anchor = shifted ?? sheet.span(at: start, by: reach)
        sheet.selection = sheet.selected(from: anchor, to: start, by: reach)
        needsDisplay = true
        while let next = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]), next.type == .leftMouseDragged {
            autoscroll(with: next)
            guard let end = sheet.place(at: convert(next.locationInWindow, from: nil), within: start.file) else { continue }
            sheet.selection = sheet.selected(from: anchor, to: end, by: reach)
            needsDisplay = true
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        window?.makeFirstResponder(self)
        let menu = NSMenu()
        menu.addItem(withTitle: "Copy", action: #selector(copy(_:)), keyEquivalent: "")
        menu.addItem(withTitle: "Select All", action: #selector(selectAll(_:)), keyEquivalent: "")
        return menu
    }

    /// The file Select All selects: the one with the selection, else the one under the pointer or
    /// at the top of the view.
    private var fileToSelect: Int? {
        if let selection = sheet.selection { return selection.from.file }
        let pointer = window.map { convert($0.mouseLocationOutsideOfEventStream, from: nil) }
        let y = pointer.flatMap { visibleRect.contains($0) ? $0.y : nil } ?? visibleRect.minY
        return sheet.block(at: y)?.file
    }

    @objc func copy(_ sender: Any?) {
        guard let text = sheet.selectedText else { return }
        Platform.copy(text)
    }

    override func selectAll(_ sender: Any?) {
        guard let file = fileToSelect else { return }
        sheet.selectAll(file: file)
        needsDisplay = true
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): sheet.selectedText != nil
        case #selector(selectAll(_:)): fileToSelect.map { sheet.blocks[$0].rows > 0 } ?? false
        default: true
        }
    }

    override func becomeFirstResponder() -> Bool {
        owner?.finder.find?.codeFocused = true
        return true
    }

    override func resignFirstResponder() -> Bool {
        owner?.finder.find?.codeFocused = false
        return true
    }

    /// Esc drops the selection, else closes the find bar.
    override func keyDown(with event: NSEvent) {
        guard event.keyCode == 53 else { return super.keyDown(with: event) }
        if sheet.selection != nil {
            sheet.selection = nil
            needsDisplay = true
        } else if let find = owner?.finder.find, find.shown {
            find.close()
        } else {
            super.keyDown(with: event)
        }
    }
}
#endif
