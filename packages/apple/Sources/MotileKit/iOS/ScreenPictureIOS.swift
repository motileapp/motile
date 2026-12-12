#if os(iOS)
import AVFoundation
import AVKit
import SwiftUI
import UIKit

/// The server's screen, drawn by the stream's layer, used as a trackpad: a finger moves the
/// server's pointer, a tap clicks, two fingers scroll or tap to right click, a pinch zooms in and
/// a hold then a drag drags. Once tapped it takes a hardware keyboard's keys.
struct ScreenPicture: UIViewRepresentable {
    let screenID: String
    let screenSize: CGSize?
    var focus: ScreenFocus?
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
        view.focus = focus
    }

    static func dismantleUIView(_ view: ScreenPictureView, coordinator: ()) {
        view.screenID = nil
    }
}

final class ScreenPictureView: UIView, UIGestureRecognizerDelegate {
    private let display = AVSampleBufferDisplayLayer()
    private let cursor = UIImageView(image: PlatformImage.symbol(.mousePointer2, size: .md).withRenderingMode(.alwaysTemplate))
    private let keyboard = ScreenKeyboard()
    var input: (JSON) -> Void = { _ in }
    var screenSize: CGSize? {
        didSet { if screenSize != oldValue { setNeedsLayout() } }
    }
    var focus: ScreenFocus? {
        didSet { if focus != oldValue { setNeedsLayout() } }
    }
    private var zoomedFocus: ScreenFocus?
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
    private var zoom: CGFloat = 1
    private var zoomAtStart: CGFloat = 1
    private var lastDrag = CGPoint.zero
    private var lastScroll = CGPoint.zero
    private static let zooms: ClosedRange<CGFloat> = 1...4

    init() {
        super.init(frame: .zero)
        clipsToBounds = true
        display.videoGravity = .resizeAspect
        layer.addSublayer(display)
        cursor.tintColor = Theme.foreground
        cursor.layer.shadowColor = UIColor.black.cgColor
        cursor.layer.shadowOpacity = 0.6
        cursor.layer.shadowRadius = 1.5
        cursor.layer.shadowOffset = .zero
        addSubview(cursor)
        keyboard.picture = self
        addSubview(keyboard)
        addGestures()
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

    /// Where the picture is in the view at its own size: the screen fitted to it.
    private var picture: CGRect {
        guard let screenSize else { return bounds }
        return AVMakeRect(aspectRatio: screenSize, insideRect: bounds)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        zoomInOnFocus()
        let picture = picture
        let point = CGPoint(x: picture.minX + pointer.x * picture.width, y: picture.minY + pointer.y * picture.height)
        // Zoomed in about the pointer, then moved back as far as it takes to leave no room around it.
        var zoomed = CGRect(
            x: point.x - (point.x - picture.minX) * zoom, y: point.y - (point.y - picture.minY) * zoom, width: picture.width * zoom,
            height: picture.height * zoom)
        zoomed.origin.x += Self.shift(zoomed.minX, zoomed.maxX, within: bounds.minX, bounds.maxX)
        zoomed.origin.y += Self.shift(zoomed.minY, zoomed.maxY, within: bounds.minY, bounds.maxY)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        display.frame = zoomed
        CATransaction.commit()
        let side = cursor.image?.size ?? .zero
        let shown = CGPoint(x: zoomed.minX + pointer.x * zoomed.width, y: zoomed.minY + pointer.y * zoomed.height)
        // The arrow's tip is at its square's top left corner, a little inside it.
        cursor.frame = CGRect(origin: CGPoint(x: shown.x - side.width * 0.2, y: shown.y - side.height * 0.2), size: side)
    }

    /// Zooms in until the focus fills most of the view, with the pointer in its middle, once the
    /// screen's size is known.
    private func zoomInOnFocus() {
        guard let focus, focus != zoomedFocus, screenSize != nil, !bounds.isEmpty else { return }
        zoomedFocus = focus
        let area = focus.area
        guard area.width > 0, area.height > 0 else { return }
        let picture = picture
        let fits = min(bounds.width / (area.width * picture.width), bounds.height / (area.height * picture.height)) * 0.9
        zoom = min(max(fits, Self.zooms.lowerBound), Self.zooms.upperBound)
        pointer = CGPoint(x: area.midX, y: area.midY)
        input(["type": "pointer", "x": pointer.x, "y": pointer.y, "buttons": buttons])
    }

    /// How far a span that may be larger than the room is moved to cover it, or to lie inside it.
    private static func shift(_ start: CGFloat, _ end: CGFloat, within low: CGFloat, _ high: CGFloat) -> CGFloat {
        if end - start >= high - low { return start > low ? low - start : end < high ? high - end : 0 }
        return start < low ? low - start : end > high ? high - end : 0
    }

    // MARK: Fingers

    private func addGestures() {
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(tappedWithTwo))
        twoFingerTap.numberOfTouchesRequired = 2
        let pan = UIPanGestureRecognizer(target: self, action: #selector(moved))
        pan.maximumNumberOfTouches = 1
        let scroll = UIPanGestureRecognizer(target: self, action: #selector(scrolled))
        scroll.minimumNumberOfTouches = 2
        scroll.maximumNumberOfTouches = 2
        scroll.allowedScrollTypesMask = .all
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(pinched))
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
        hold.minimumPressDuration = 0.35
        for recognizer in [tap, twoFingerTap, pan, scroll, pinch, hold] {
            recognizer.delegate = self
            addGestureRecognizer(recognizer)
        }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith second: UIGestureRecognizer) -> Bool {
        let both = Set([ObjectIdentifier(Swift.type(of: first)), ObjectIdentifier(Swift.type(of: second))])
        return both == Set([ObjectIdentifier(UIPinchGestureRecognizer.self), ObjectIdentifier(UIPanGestureRecognizer.self)])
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

    /// Moves the pointer by the finger's travel, as on a trackpad, finer the more it is zoomed.
    private func move(by travel: CGPoint) {
        let picture = picture
        guard picture.width > 0, picture.height > 0 else { return }
        pointer.x = min(max(pointer.x + travel.x / (picture.width * zoom), 0), 1)
        pointer.y = min(max(pointer.y + travel.y / (picture.height * zoom), 0), 1)
        setNeedsLayout()
        send()
    }

    @objc private func moved(_ pan: UIPanGestureRecognizer) {
        let at = pan.translation(in: self)
        if pan.state == .began { lastDrag = .zero }
        move(by: CGPoint(x: at.x - lastDrag.x, y: at.y - lastDrag.y))
        lastDrag = at
    }

    @objc private func held(_ hold: UILongPressGestureRecognizer) {
        let at = hold.location(in: self)
        switch hold.state {
        case .began:
            lastDrag = at
            buttons = 1
            send()
        case .changed:
            move(by: CGPoint(x: at.x - lastDrag.x, y: at.y - lastDrag.y))
            lastDrag = at
        default:
            buttons = 0
            send()
        }
    }

    @objc private func scrolled(_ pan: UIPanGestureRecognizer) {
        let at = pan.translation(in: self)
        if pan.state == .began { lastScroll = .zero }
        defer { lastScroll = at }
        guard let screenSize, picture.width > 0 else { return }
        let scale = screenSize.width / (picture.width * zoom)
        let (dx, dy) = (-(at.x - lastScroll.x) * scale, -(at.y - lastScroll.y) * scale)
        guard dx != 0 || dy != 0 else { return }
        input(["type": "scroll", "x": pointer.x, "y": pointer.y, "dx": dx, "dy": dy])
    }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        if pinch.state == .began { zoomAtStart = zoom }
        zoom = min(max(zoomAtStart * pinch.scale, Self.zooms.lowerBound), Self.zooms.upperBound)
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

    fileprivate func type(_ text: String) {
        guard text != "\n" else { return tap("Enter") }
        input(["type": "text", "text": text])
    }

    fileprivate func tap(_ code: String) {
        input(["type": "key", "code": code, "down": true])
        input(["type": "key", "code": code, "down": false])
    }
}

/// The keyboard on the screen, whose text and keys go to the server.
private final class ScreenKeyboard: UIView, UIKeyInput {
    weak var picture: ScreenPictureView?
    var autocorrectionType = UITextAutocorrectionType.no
    var autocapitalizationType = UITextAutocapitalizationType.none
    var spellCheckingType = UITextSpellCheckingType.no
    var smartQuotesType = UITextSmartQuotesType.no
    var smartDashesType = UITextSmartDashesType.no
    var smartInsertDeleteType = UITextSmartInsertDeleteType.no

    override var canBecomeFirstResponder: Bool { true }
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
