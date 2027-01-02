#if os(iOS)
import AVFoundation
import AVKit
import SwiftUI
import UIKit

/// The server's screen, drawn by the stream's layer, used as a trackpad: a finger moves the
/// server's pointer and the zoomed picture along with it near the edges, a tap clicks, a hold right
/// clicks, or drags once the finger moves, two fingers scroll, tap to right click, or pinch to zoom
/// in and move about. Once tapped it takes a hardware keyboard's keys.
struct ScreenPicture: UIViewRepresentable {
    let screenID: String
    let screenSize: CGSize?
    /// It can be seen. It starts fitted again each time it comes back into view.
    var visible = true
    var focus: ScreenFocus?
    /// The picture zoomed in on the focus, which it doesn't again when it opens next.
    var zoomedIn: (ScreenFocus) -> Void = { _ in }
    var serverPointer: CGPoint?
    /// The server is a Mac, whose keys the key bar names so.
    var mac = true
    let control: ScreenControl
    let input: (JSON) -> Void

    func makeUIView(context: Context) -> ScreenPictureView {
        ScreenPictureView()
    }

    func updateUIView(_ view: ScreenPictureView, context: Context) {
        control.picture = view
        view.input = input
        view.screenSize = screenSize
        view.screenID = screenID
        view.zoomedIn = zoomedIn
        view.visible = visible
        view.focus = focus
        view.serverPointer = serverPointer
        view.heldKeys.mac = mac
    }

    static func dismantleUIView(_ view: ScreenPictureView, coordinator: ()) {
        view.screenID = nil
    }
}

final class ScreenPictureView: UIView, UIGestureRecognizerDelegate {
    private let displayView = ScreenDisplayView()
    private var display: AVSampleBufferDisplayLayer { displayView.display }
    private let cursor = UIImageView(image: PlatformImage.symbol(.mousePointer2, size: .md).withRenderingMode(.alwaysTemplate))
    private let keyboard = ScreenKeyboard()
    /// The modifiers the keyboard's key bar holds for the next key.
    let heldKeys = ScreenHeldKeys()
    private let pinch = UIPinchGestureRecognizer()
    private let scroll = UIPanGestureRecognizer()
    var input: (JSON) -> Void = { _ in }
    var screenSize: CGSize? {
        didSet { if screenSize != oldValue { setNeedsLayout() } }
    }
    var visible = true {
        didSet {
            guard visible, !oldValue else { return }
            zoom = 1
            middle = CGPoint(x: 0.5, y: 0.5)
            setNeedsLayout()
        }
    }
    var focus: ScreenFocus? {
        didSet { if focus != oldValue { setNeedsLayout() } }
    }
    private var zoomedFocus: ScreenFocus?
    var zoomedIn: (ScreenFocus) -> Void = { _ in }
    /// Where the server says its pointer is, which the pointer here goes to while no finger moves it.
    var serverPointer: CGPoint? {
        didSet { if serverPointer != oldValue { followServer() } }
    }
    var screenID: String? {
        didSet {
            guard screenID != oldValue else { return }
            if let oldValue { ScreenStreams.shared.stream(oldValue).detach(display) }
            attach()
        }
    }

    /// Where the server's pointer is, as parts of its screen from the top left corner.
    private var pointer = CGPoint(x: 0.5, y: 0.5)
    private var buttons = 0
    /// When a finger last moved the pointer.
    private var pointedAt = Date.distantPast
    private var zoom: CGFloat = 1
    /// The part of the screen in the middle of the view, as parts of it.
    private var middle = CGPoint(x: 0.5, y: 0.5)
    private var lastDrag = CGPoint.zero
    private var lastScroll = CGPoint.zero
    private var holdStart = CGPoint.zero
    /// The finger held down moved, which makes the hold a drag instead of a right click.
    private var holdDrags = false
    private var twoFingers = TwoFingers.undecided
    /// The zoom and the pinch's scale when it started zooming, and the point of the screen under the fingers.
    private var pinchStart: (zoom: CGFloat, scale: CGFloat, anchor: CGPoint)?
    /// Where the keyboard is, on its screen, while it shows.
    private var keyboardFrame: (frame: CGRect, screen: UIScreen?)?

    /// Two fingers scroll, unless they pinch first, which zooms in or out about them and moves the
    /// picture with them.
    private enum TwoFingers {
        case undecided, scrolling, zooming
    }

    private static let zooms: ClosedRange<CGFloat> = 1...6
    /// How near the view's edges the pointer comes before the zoomed picture moves along with it.
    private static let edgeReach: CGFloat = 44
    /// How long after a finger moved the pointer the server's word for where it is waits.
    private static let ownPointerFor: TimeInterval = 0.6
    /// How far a held finger moves before it drags, and how far two fingers before they scroll.
    private static let dragSlop: CGFloat = 8
    private static let scrollSlop: CGFloat = 12
    /// How much two fingers pinch before they zoom.
    private static let pinchSlop: CGFloat = 0.08

    init() {
        super.init(frame: .zero)
        clipsToBounds = true
        display.videoGravity = .resizeAspect
        displayView.isUserInteractionEnabled = false
        addSubview(displayView)
        cursor.tintColor = Theme.foreground
        cursor.layer.shadowColor = UIColor.black.cgColor
        cursor.layer.shadowOpacity = 0.6
        cursor.layer.shadowRadius = 1.5
        cursor.layer.shadowOffset = .zero
        addSubview(cursor)
        keyboard.picture = self
        keyboard.bar = keyBar()
        addSubview(keyboard)
        addGestures()
        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardMoves), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardMoves), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        attach()
        if window == nil, hasKeys { _ = resignFirstResponder() }
    }

    private func attach() {
        guard let screenID else { return }
        let stream = ScreenStreams.shared.stream(screenID)
        if window != nil { stream.attach(display) } else { stream.detach(display) }
    }

    // MARK: Drawing

    /// The part of the view the keyboard leaves uncovered, which the picture keeps to. The view
    /// keeps its size under the keyboard, as SwiftUI's own avoidance counts the key bar a step late.
    private var uncovered: CGRect {
        guard let keyboardFrame else { return bounds }
        let keys = keyboardFrame.screen.map { convert(keyboardFrame.frame, from: $0.coordinateSpace) } ?? keyboardFrame.frame
        guard bounds.intersects(keys) else { return bounds }
        return CGRect(x: bounds.minX, y: bounds.minY, width: bounds.width, height: max(keys.minY - bounds.minY, 0))
    }

    /// Where the picture is in the view at its own size: the screen fitted to it.
    private var picture: CGRect {
        let uncovered = uncovered
        guard let screenSize else { return uncovered }
        return AVMakeRect(aspectRatio: screenSize, insideRect: uncovered)
    }

    /// Where the picture is zoomed in, with `middle` in the view's middle as far as it can be
    /// without leaving room around it.
    private var zoomed: CGRect {
        let picture = picture
        let room = uncovered
        let size = CGSize(width: picture.width * zoom, height: picture.height * zoom)
        let x = Self.placed(room.midX - middle.x * size.width, size.width, within: room.minX, room.maxX)
        let y = Self.placed(room.midY - middle.y * size.height, size.height, within: room.minY, room.maxY)
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    /// Where a span that would start at `start` starts: in the middle of the room when it is
    /// smaller, else covering it.
    private static func placed(_ start: CGFloat, _ length: CGFloat, within low: CGFloat, _ high: CGFloat) -> CGFloat {
        guard length > high - low else { return (low + high - length) / 2 }
        return min(max(start, high - length), low)
    }

    /// Takes `middle` back to where the picture can be.
    private func keepCenter() {
        let zoomed = zoomed
        let room = uncovered
        guard zoomed.width > 0, zoomed.height > 0 else { return }
        middle = CGPoint(x: (room.midX - zoomed.minX) / zoomed.width, y: (room.midY - zoomed.minY) / zoomed.height)
    }

    /// The part of the screen the view shows, as parts of it.
    private func seen(in zoomed: CGRect) -> CGRect {
        let shown = uncovered.intersection(zoomed)
        return CGRect(
            x: (shown.minX - zoomed.minX) / zoomed.width, y: (shown.minY - zoomed.minY) / zoomed.height, width: shown.width / zoomed.width,
            height: shown.height / zoomed.height)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        zoomInOnFocus()
        let zoomed = zoomed
        displayView.frame = zoomed
        let side = cursor.image?.size ?? .zero
        let shown = CGPoint(x: zoomed.minX + pointer.x * zoomed.width, y: zoomed.minY + pointer.y * zoomed.height)
        // The arrow's tip is at its square's top left corner, a little inside it.
        cursor.frame = CGRect(origin: CGPoint(x: shown.x - side.width * 0.2, y: shown.y - side.height * 0.2), size: side)
    }

    /// Moves the picture out of the keyboard's way along with it.
    @objc private func keyboardMoves(_ note: Notification) {
        guard let info = note.userInfo, let end = info[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
        let screen = note.object as? UIScreen
        // A hidden keyboard's frame lies under the screen as it is turned now, and over it once it turns.
        let hidden = note.name == UIResponder.keyboardWillHideNotification || screen.map { end.minY >= $0.bounds.maxY } == true
        keyboardFrame = hidden ? nil : (end, screen)
        let duration = info[UIResponder.keyboardAnimationDurationUserInfoKey] as? TimeInterval ?? 0
        let curve = info[UIResponder.keyboardAnimationCurveUserInfoKey] as? UInt ?? 0
        setNeedsLayout()
        UIView.animate(withDuration: duration, delay: 0, options: [UIView.AnimationOptions(rawValue: curve << 16), .beginFromCurrentState]) {
            self.layoutIfNeeded()
        }
    }

    /// Zooms in until the focus fills most of the view, with it and the pointer in the middle, once
    /// it is seen and the screen's size is known.
    private func zoomInOnFocus() {
        let room = uncovered
        guard visible, let focus, focus != zoomedFocus, screenSize != nil, !room.isEmpty else { return }
        zoomedFocus = focus
        let zoomedIn = zoomedIn
        DispatchQueue.main.async { zoomedIn(focus) }
        let area = focus.area
        guard area.width > 0, area.height > 0 else { return }
        let picture = picture
        let fits = min(room.width / (area.width * picture.width), room.height / (area.height * picture.height)) * 0.9
        zoom = min(max(fits, Self.zooms.lowerBound), Self.zooms.upperBound)
        middle = CGPoint(x: area.midX, y: area.midY)
        keepCenter()
        pointer = CGPoint(x: area.midX, y: area.midY)
        pointedAt = Date()
        send()
    }

    /// Takes the pointer to where the server says it is, unless a finger is moving it.
    private func followServer() {
        guard let serverPointer, buttons == 0, !holdDrags, Date().timeIntervalSince(pointedAt) > Self.ownPointerFor else { return }
        pointer = serverPointer
        setNeedsLayout()
    }

    // MARK: Fingers

    private func addGestures() {
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(tappedWithTwo))
        twoFingerTap.numberOfTouchesRequired = 2
        let pan = UIPanGestureRecognizer(target: self, action: #selector(moved))
        pan.maximumNumberOfTouches = 1
        scroll.addTarget(self, action: #selector(scrolled))
        scroll.minimumNumberOfTouches = 2
        scroll.maximumNumberOfTouches = 2
        scroll.allowedScrollTypesMask = .all
        pinch.addTarget(self, action: #selector(pinched))
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
        hold.minimumPressDuration = 0.35
        for recognizer in [tap, twoFingerTap, pan, scroll, pinch, hold] {
            recognizer.delegate = self
            addGestureRecognizer(recognizer)
        }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith second: UIGestureRecognizer) -> Bool {
        Set<UIGestureRecognizer>([first, second]) == Set<UIGestureRecognizer>([pinch, scroll])
    }

    private func send() {
        input(["type": "pointer", "x": pointer.x, "y": pointer.y, "buttons": buttons])
    }

    private func click(_ button: Int) {
        _ = becomeFirstResponder()
        buttons = button
        send()
        buttons = 0
        send()
    }

    @objc private func tapped() { click(1) }
    @objc private func tappedWithTwo() { click(4) }

    /// Moves the pointer by the finger's travel, as on a trackpad, finer the more it is zoomed, from
    /// inside the part shown, and the zoomed picture along with it as it nears the view's edges.
    private func move(by travel: CGPoint) {
        let zoomed = zoomed
        guard zoomed.width > 0, zoomed.height > 0 else { return }
        pointer = ScreenPointer.moved(
            pointer, by: CGSize(width: travel.x / zoomed.width, height: travel.y / zoomed.height), seen: seen(in: zoomed),
            reach: CGSize(width: Self.edgeReach / zoomed.width, height: Self.edgeReach / zoomed.height))
        followPointer(in: zoomed)
        pointedAt = Date()
        setNeedsLayout()
        send()
    }

    /// Moves the zoomed picture as far as it takes to keep the pointer clear of the view's edges.
    private func followPointer(in zoomed: CGRect) {
        guard zoom > 1 else { return }
        let at = CGPoint(x: zoomed.minX + pointer.x * zoomed.width, y: zoomed.minY + pointer.y * zoomed.height)
        let room = uncovered
        let reach = min(Self.edgeReach, room.width / 4, room.height / 4)
        let dx = min(at.x - (room.minX + reach), 0) + max(at.x - (room.maxX - reach), 0)
        let dy = min(at.y - (room.minY + reach), 0) + max(at.y - (room.maxY - reach), 0)
        guard dx != 0 || dy != 0 else { return }
        middle.x += dx / zoomed.width
        middle.y += dy / zoomed.height
        keepCenter()
    }

    @objc private func moved(_ pan: UIPanGestureRecognizer) {
        let at = pan.translation(in: self)
        if pan.state == .began { lastDrag = .zero }
        move(by: CGPoint(x: at.x - lastDrag.x, y: at.y - lastDrag.y))
        lastDrag = at
    }

    /// A hold clicks with the right button when the finger lifts where it held, and drags with the
    /// left once it moves.
    @objc private func held(_ hold: UILongPressGestureRecognizer) {
        let at = hold.location(in: self)
        switch hold.state {
        case .began:
            holdStart = at
            lastDrag = at
            holdDrags = false
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case .changed:
            if !holdDrags {
                guard hypot(at.x - holdStart.x, at.y - holdStart.y) > Self.dragSlop else { return }
                holdDrags = true
                _ = becomeFirstResponder()
                buttons = 1
                send()
            }
            move(by: CGPoint(x: at.x - lastDrag.x, y: at.y - lastDrag.y))
            lastDrag = at
        case .ended where !holdDrags:
            click(4)
        default:
            guard holdDrags else { return }
            holdDrags = false
            buttons = 0
            send()
        }
    }

    /// The next two fingers scroll or zoom anew once neither recognizer goes on.
    private func twoFingersEnded() {
        let active: (UIGestureRecognizer) -> Bool = { $0.state == .began || $0.state == .changed }
        guard !active(pinch), !active(scroll) else { return }
        twoFingers = .undecided
        pinchStart = nil
    }

    @objc private func scrolled(_ pan: UIPanGestureRecognizer) {
        let at = pan.translation(in: self)
        switch pan.state {
        case .began:
            lastScroll = .zero
        case .changed:
            break
        default:
            return twoFingersEnded()
        }
        if twoFingers == .undecided, hypot(at.x, at.y) > Self.scrollSlop { twoFingers = .scrolling }
        guard twoFingers == .scrolling else { return }
        defer { lastScroll = at }
        guard let screenSize, zoomed.width > 0 else { return }
        let scale = screenSize.width / zoomed.width
        let (dx, dy) = (-(at.x - lastScroll.x) * scale, -(at.y - lastScroll.y) * scale)
        guard dx != 0 || dy != 0 else { return }
        input(["type": "scroll", "x": pointer.x, "y": pointer.y, "dx": dx, "dy": dy])
    }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        guard pinch.state == .began || pinch.state == .changed else { return twoFingersEnded() }
        guard pinch.numberOfTouches >= 2 else { return }
        let at = pinch.location(in: self)
        if twoFingers == .undecided, abs(pinch.scale - 1) > Self.pinchSlop {
            twoFingers = .zooming
            let zoomed = zoomed
            let anchor = CGPoint(x: (at.x - zoomed.minX) / zoomed.width, y: (at.y - zoomed.minY) / zoomed.height)
            pinchStart = (zoom, pinch.scale, anchor)
        }
        guard twoFingers == .zooming, let start = pinchStart else { return }
        zoom = min(max(start.zoom * pinch.scale / start.scale, Self.zooms.lowerBound), Self.zooms.upperBound)
        let picture = picture
        let size = CGSize(width: picture.width * zoom, height: picture.height * zoom)
        // The point of the screen the fingers started on stays under them.
        let room = uncovered
        middle = CGPoint(x: (room.midX - at.x) / size.width + start.anchor.x, y: (room.midY - at.y) / size.height + start.anchor.y)
        keepCenter()
        setNeedsLayout()
    }

    // MARK: Keys

    private var hasKeys: Bool { isFirstResponder || keyboard.isFirstResponder }

    override var canBecomeFirstResponder: Bool { true }

    /// Shows the screen's keyboard, whose text goes to the server, or puts it away.
    func toggleKeyboard() {
        if keyboard.isFirstResponder {
            _ = keyboard.resignFirstResponder()
        } else {
            _ = keyboard.becomeFirstResponder()
        }
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !press(presses, down: true) { super.pressesBegan(presses, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !press(presses, down: false) { super.pressesEnded(presses, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if !press(presses, down: false) { super.pressesCancelled(presses, with: event) }
    }

    /// Sends a hardware keyboard's keys to the server, and says whether it took them.
    fileprivate func press(_ presses: Set<UIPress>, down: Bool) -> Bool {
        let codes = presses.compactMap { $0.key.flatMap { ScreenKeys.code(hidUsage: $0.keyCode.rawValue) } }
        for code in codes { input(["type": "key", "code": code, "down": down]) }
        return !codes.isEmpty
    }

    /// Types what the keyboard typed, or with modifiers held, presses the key of its character with them.
    fileprivate func type(_ text: String) {
        guard text != "\n" else { return tap("Enter") }
        if !heldKeys.codes.isEmpty, text.count == 1, let code = TerminalKeys.code(of: text) {
            return tap(code, shift: text != text.lowercased())
        }
        input(["type": "text", "text": text])
    }

    /// Presses a key, with the modifiers the key bar holds, which it then lets go.
    fileprivate func tap(_ code: String, shift: Bool = false) {
        let modifiers = heldKeys.codes + (shift ? ["ShiftLeft"] : [])
        heldKeys.release()
        for modifier in modifiers { input(["type": "key", "code": modifier, "down": true]) }
        input(["type": "key", "code": code, "down": true])
        input(["type": "key", "code": code, "down": false])
        for modifier in modifiers.reversed() { input(["type": "key", "code": modifier, "down": false]) }
    }

    private func keyBar() -> UIView {
        let bar = ScreenKeyBar(
            held: heldKeys, key: { [weak self] code in self?.tap(code) }, paste: { [weak self] in self?.paste() })
        let host = UIHostingController(rootView: bar)
        host.sizingOptions = .intrinsicContentSize
        host.safeAreaRegions = []
        host.view.backgroundColor = .clear
        host.view.autoresizingMask = .flexibleWidth
        host.view.frame.size = host.view.intrinsicContentSize
        return host.view
    }

    /// Types the text copied on this device on the screen, and copies it there too.
    private func paste() {
        guard let text = Platform.copiedText else { return }
        input(ScreenModel.copied(text))
        ScreenModel.pasted(text).forEach(input)
    }
}

/// The stream's layer as a view's, which moves along with the keyboard.
private final class ScreenDisplayView: UIView {
    override class var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }
    var display: AVSampleBufferDisplayLayer { layer as! AVSampleBufferDisplayLayer }
}

/// The keyboard on the screen, whose text and keys go to the server.
private final class ScreenKeyboard: UIView, UIKeyInput {
    weak var picture: ScreenPictureView?
    var bar: UIView?
    var autocorrectionType = UITextAutocorrectionType.no
    var autocapitalizationType = UITextAutocapitalizationType.none
    var spellCheckingType = UITextSpellCheckingType.no
    var smartQuotesType = UITextSmartQuotesType.no
    var smartDashesType = UITextSmartDashesType.no
    var smartInsertDeleteType = UITextSmartInsertDeleteType.no

    override var canBecomeFirstResponder: Bool { true }
    override var inputAccessoryView: UIView? { bar }
    var hasText: Bool { true }

    func insertText(_ text: String) { picture?.type(text) }
    func deleteBackward() { picture?.tap("Backspace") }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if picture?.press(presses, down: true) != true { super.pressesBegan(presses, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if picture?.press(presses, down: false) != true { super.pressesEnded(presses, with: event) }
    }
}

/// The server's screen in the system's picture in picture, above other apps and while Motile is in
/// the background. It only watches. It is made ready while the screen is shown, so that a tap starts
/// it at once, as iOS wants.
final class ScreenPictureInPicture: NSObject, AVPictureInPictureControllerDelegate, AVPictureInPictureSampleBufferPlaybackDelegate {
    static let shared = ScreenPictureInPicture()

    private let display = AVSampleBufferDisplayLayer()
    private var host: UIView?
    private var controller: AVPictureInPictureController?
    private var possible: NSKeyValueObservation?
    private var screenID: String?
    private weak var store: AppStore?
    /// The views showing the screen it is ready for.
    private var shownBy: Set<UUID> = []
    private let viewer = UUID()
    /// The thread it was started from, which its button back to the app opens on the Screen tab.
    private var threadID: String?
    /// How wide the picture is asked for: what a window of picture in picture shows at most.
    private static let width: CGFloat = 1280

    private var active: Bool { controller?.isPictureInPictureActive == true }

    /// Gets ready while `view` shows the server's screen, from the frames it is sent.
    func prepare(_ screenID: String, by view: UUID, store: AppStore) {
        shownBy.insert(view)
        guard self.screenID != screenID, !active else { return }
        tearDown()
        let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        guard AVPictureInPictureController.isPictureInPictureSupported(), let window else { return }
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        // The layer has to be in the window for the system to take it, if only as a speck.
        let host = UIView(frame: CGRect(x: 0, y: 0, width: 2, height: 2))
        host.isUserInteractionEnabled = false
        display.frame = host.bounds
        display.videoGravity = .resizeAspect
        host.layer.addSublayer(display)
        window.addSubview(host)
        self.host = host
        self.screenID = screenID
        self.store = store
        ScreenStreams.shared.stream(screenID).attach(display)
        let controller = AVPictureInPictureController(contentSource: .init(sampleBufferDisplayLayer: display, playbackDelegate: self))
        controller.delegate = self
        controller.requiresLinearPlayback = true
        self.controller = controller
    }

    func release(by view: UUID) {
        shownBy.remove(view)
        if shownBy.isEmpty, !active { tearDown() }
    }

    /// Starts at once when it is ready, or as soon as it is.
    func start(_ screenID: String, store: AppStore) {
        guard !active else { return }
        threadID = store.panelTarget?.threadID
        if self.screenID != screenID || controller == nil {
            prepare(screenID, by: viewer, store: store)
            shownBy.remove(viewer)
        }
        guard let controller else { return store.showFailure("Picture in picture can't start here.") }
        try? AVAudioSession.sharedInstance().setActive(true)
        let size = store.screen.shown[screenID]?.size ?? CGSize(width: 16, height: 10)
        store.screen.watch(viewer, screenID: screenID, pixels: CGSize(width: Self.width, height: Self.width * size.height / size.width), background: true)
        if controller.isPictureInPicturePossible { return controller.startPictureInPicture() }
        possible = controller.observe(\.isPictureInPicturePossible, options: [.new]) { [weak self] controller, _ in
            guard controller.isPictureInPicturePossible else { return }
            DispatchQueue.main.async {
                guard self?.controller === controller, !controller.isPictureInPictureActive else { return }
                self?.possible = nil
                controller.startPictureInPicture()
            }
        }
    }

    private func ended() {
        possible = nil
        store?.screen.unwatch(viewer)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        if shownBy.isEmpty { tearDown() }
    }

    private func tearDown() {
        possible = nil
        controller?.stopPictureInPicture()
        controller = nil
        if let screenID { ScreenStreams.shared.stream(screenID).detach(display) }
        store?.screen.unwatch(viewer)
        host?.removeFromSuperview()
        display.removeFromSuperlayer()
        host = nil
        screenID = nil
    }

    func pictureInPictureControllerDidStartPictureInPicture(_ controller: AVPictureInPictureController) {
        guard controller === self.controller else { return }
        store?.rightPanel.removeScreen()
    }

    func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController) {
        guard controller === self.controller else { return }
        ended()
    }

    func pictureInPictureController(_ controller: AVPictureInPictureController, failedToStartPictureInPictureWithError error: Error) {
        guard controller === self.controller else { return }
        ended()
        store?.showFailure("Picture in picture didn't start.", description: error.localizedDescription)
    }

    func pictureInPictureController(
        _ controller: AVPictureInPictureController, restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void
    ) {
        if let store, let screenID, let threadID, store.selectedThread?.id != threadID {
            store.openThread(serverId: ScreenID.server(screenID), threadId: threadID)
        }
        store?.rightPanel.open(.screen)
        completionHandler(true)
    }

    func pictureInPictureController(_ controller: AVPictureInPictureController, setPlaying playing: Bool) {}

    func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController) -> CMTimeRange {
        CMTimeRange(start: .negativeInfinity, duration: .positiveInfinity)
    }

    func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController) -> Bool { false }

    func pictureInPictureController(_ controller: AVPictureInPictureController, didTransitionToRenderSize newRenderSize: CMVideoDimensions) {}

    func pictureInPictureController(_ controller: AVPictureInPictureController, skipByInterval skipInterval: CMTime) async {}
}
#endif
