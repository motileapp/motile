#if os(macOS)
import AVKit
import SwiftUI

/// The images and videos of the composer, of a message or of the whole thread, one at a time
/// over the whole window. ← and → go through them, and Esc or a click beside the picture closes
/// it. An image zooms as it does in Preview. Its buttons sit in the window's top bar, and a right
/// click on it copies or saves it. An image can be marked up, to put in the composer.
struct MediaViewer: View {
    private static let playedHere: Set<String> = ["mp4", "mov", "m4v"]

    @Environment(AppStore.self) private var store
    let viewing: Viewing
    @State private var loaded: Loaded?
    /// Why it can't be shown.
    @State private var failure: String?
    @State private var fraction: Double?
    @State private var keys: Any?
    @State private var playerReady = false
    /// The video's size as it is shown, turned as it was filmed, which the player takes the shape of.
    @State private var videoSize: CGSize?
    @State private var fullScreen = false
    @State private var file: URL?
    /// The checkerboard behind a picture with see-through parts.
    @State private var checker: Pictures.Checker?
    /// An SVG's own size, which is its actual size: it is drawn far larger, to stay sharp zoomed.
    @State private var svgSize: CGSize?
    /// The picture's size in points, known before it is decoded.
    @State private var pictureSize: CGSize?
    @State private var copies = 0
    @State private var markup: MarkupSession?
    @State private var discarding: Discarding?
    @State private var markupFailed = false

    init(viewing: Viewing) {
        self.viewing = viewing
        guard let item = viewing.item, let shown = Self.decoded(item) else { return }
        _loaded = State(initialValue: shown.loaded)
        _checker = State(initialValue: shown.checker)
        _svgSize = State(initialValue: shown.svgSize)
        _pictureSize = State(initialValue: shown.pictureSize)
    }

    private struct Discarding: Identifiable {
        var id: Int { 0 }
    }

    private enum Loaded {
        case image(CGImage, scale: CGFloat)
        case video(AVPlayer)
    }

    var body: some View {
        GeometryReader { window in
            viewer(bar: window.safeAreaInsets.top)
        }
    }

    /// `bar` is the height of the window's top bar, which the name and the buttons are drawn in.
    private func viewer(bar: CGFloat) -> some View {
        let item = viewing.item
        return ZStack {
            ViewerCoverView()
                .ignoresSafeArea()
            Color.themeScrim
                .ignoresSafeArea()
                .allowsHitTesting(false)
            // Under the top bar only, so that the top bar moves the window and its buttons don't.
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { if markup == nil { store.closeViewer() } }
            content(item)
            if viewing.count > 1, markup == nil {
                HStack {
                    roundButton(.chevronLeft, help: help("Previous", "viewer.previous")) { store.viewNext(-1) }
                    Spacer()
                    roundButton(.chevronRight, help: help("Next", "viewer.next")) { store.viewNext(1) }
                }
                .padding(.horizontal, 14)
            }
        }
        // One row in the top bar places the name and the buttons, so they share a middle. The name
        // is centered on the window and keeps clear of the buttons however many of them show.
        .overlay(alignment: .top) {
            ZStack {
                HStack(spacing: 8) {
                    if let item {
                        Text(item.name)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    if viewing.count > 1 {
                        Text("\(viewing.index + 1) of \(viewing.count)")
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
                .font(.ui(.sm, weight: .medium))
                .pill()
                .allowsHitTesting(false)
                .padding(.horizontal, markup == nil ? Self.nameInset : Self.markupNameInset)
                if let markup {
                    markupButtons(markup)
                        .padding(.trailing, Self.cornerInset)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                } else {
                    HStack(spacing: 0) {
                        let pill = item.map { file != nil || $0.shownIn != nil } ?? false
                        if let item, pill {
                            ButtonPill { pillButtons(item) }
                        }
                        roundButton(.x, help: help("Close", "viewer.close"), margin: .beside(leading: pill ? Self.buttonGap : 0)) {
                            store.closeViewer()
                        }
                    }
                    .padding(.trailing, Self.cornerInset)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .frame(height: ControlSize.large.height)
            .padding(.top, Self.cornerInset)
            .offset(y: -bar)
        }
        .overlay(alignment: .bottom) {
            if let markup {
                VStack(spacing: 10) {
                    if markupFailed {
                        Text("This image couldn't be marked up.")
                            .font(.ui(.sm))
                            .pill()
                    }
                    MarkupBar(session: markup)
                }
                .padding(.bottom, Self.cornerInset + 8)
                .appearing(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.snappy(duration: 0.25), value: markup == nil)
        .asking($discarding) { _ in
            Confirmation(
                title: "Discard Your Marks?", message: "The image stays as it was.",
                answers: [Answer(title: "Discard", variant: .danger) { discardMarkup() }])
        }
        .task(id: item) {
            endMarkup()
            load(item)
        }
        .onChange(of: file) { MarkupSession.read(item?.video == false ? file : nil) }
        .onReceive(NotificationCenter.default.publisher(for: .mediaProgress)) { note in
            guard case .media(let id) = item?.source, note.userInfo?["id"] as? String == id else { return }
            fraction = note.userInfo?["fraction"] as? Double
        }
        .onReceive(NotificationCenter.default.publisher(for: .serverConnected)) { _ in
            guard failure != nil else { return }
            load(item)
        }
        .onAppear {
            keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                handle(event) ? nil : event
            }
        }
        .onDisappear {
            if let keys { NSEvent.removeMonitor(keys) }
            keys = nil
            pause()
            markup?.close()
            MarkupSession.read(nil)
        }
    }

    /// What can be done with what is shown, in the pill beside Close.
    @ViewBuilder private func pillButtons(_ item: ViewedMedia) -> some View {
        if let file {
            if markable {
                pillButton(.pencilLine, help: help("Mark up", "viewer.markUp"), first: true) { startMarkup() }
            }
            CopyButton(
                help: help(Self.copyTitle(item), "viewer.copy"), variant: .overlayGhost, size: PillButton.size,
                symbolSize: ControlSize.large.smallSymbol, round: true, copies: copies,
                margin: PillButton.margin(first: !markable, last: false)
            ) { MediaFiles.copy(file, video: item.video, named: item.name) }
            pillButton(.download, help: help("Save as", "viewer.save"), last: item.shownIn == nil) { MediaFiles.save(file, named: item.name) }
        }
        if item.shownIn != nil {
            moreMenu(item)
        }
    }

    /// An image that is here can be marked up.
    private var markable: Bool {
        guard case .image = loaded else { return false }
        return file != nil
    }

    private func markupButtons(_ markup: MarkupSession) -> some View {
        HStack(spacing: 8) {
            ActionButton("Cancel", help: help("Cancel", "markup.cancel"), variant: .overlay, size: .large, round: true) { cancelMarkup() }
            ActionButton(
                markup.attachment == nil ? "Add to Message" : "Done", help: store.shortcuts.label("markup.done", in: shortcutContext) ?? "", variant: .primary, size: .large,
                pending: markup.finishing, round: true
            ) { finishMarkup() }
            .disabled(!markup.changed && markup.attachment != nil)
        }
    }

    private static var markupFolder: URL {
        FileManager.default.temporaryDirectory.appending(path: "motile-attachments/markup", directoryHint: .isDirectory)
    }

    /// Marks up the image shown, or goes on with the marks it was given in the composer, over the
    /// image before them.
    private func startMarkup() {
        guard case .image(let image, let scale) = loaded, let file, let item = viewing.item else { return }
        markupFailed = false
        guard let saved = item.attachment.flatMap({ id in store.attachments.first { $0.id == id }?.markup }) else {
            markup = MarkupSession(source: file, name: item.name, attachment: item.attachment, width: image.width, height: image.height, saved: nil)
            return
        }
        Pictures.decode(saved.original, id: "view:\(saved.original.path)", maxPixels: 8192) { original in
            guard viewing.item == item, let original else { return }
            loaded = .image(original, scale: scale)
            markup = MarkupSession(
                source: saved.original, name: saved.name, attachment: item.attachment, width: original.width, height: original.height, saved: saved)
        }
    }

    private func cancelMarkup() {
        guard let markup else { return }
        guard !markup.changed else { return discarding = Discarding() }
        discardMarkup()
    }

    /// Leaves the marks, and shows the image as it was when they were drawn over another.
    private func discardMarkup() {
        let reload = markup?.source != file
        endMarkup()
        if reload { load(viewing.item) }
    }

    private func endMarkup() {
        markup?.close()
        markup = nil
    }

    private func finishMarkup() {
        guard let markup, !markup.finishing, markup.changed || markup.attachment == nil else { return }
        markupFailed = false
        markup.finish(into: Self.markupFolder) { result in
            guard let result else { return markupFailed = true }
            store.attachMarkup(result, replacing: markup.attachment)
            endMarkup()
            store.uncoverThread()
        }
    }

    /// While an image is marked up, the keys pick its tools and colours. A pin's note takes them
    /// while it is written, but for the key that deselects it.
    private func handleMarkup(_ command: String?, _ event: NSEvent, _ markup: MarkupSession) -> Bool {
        guard discarding == nil else { return false }
        if command == "markup.cancel" {
            markup.selected == nil ? cancelMarkup() : markup.deselect()
            return true
        }
        guard markup.selected == nil else { return false }
        switch command {
        case "markup.undo": markup.undo()
        case "markup.redo": markup.redo()
        case "markup.done": finishMarkup()
        case let command? where command.hasPrefix(Self.zoomCommand): return ZoomingScrollView.zoom(command)
        case let command? where command.hasPrefix(Self.inkCommand):
            let ink = String(command.dropFirst(Self.inkCommand.count))
            guard markup.inks.contains(ink) else { return true }
            markup.ink = ink
        case let command? where MarkupTool(command: command) != nil:
            markup.tool = MarkupTool(command: command) ?? markup.tool
        default: return !event.modifierFlags.contains(.command)
        }
        return true
    }

    private static let inkCommand = "markup.ink."
    private static let zoomCommand = "image."

    /// The text with the keys of the command after it, as they are while the viewer is open.
    private func help(_ text: String, _ command: String) -> String {
        store.shortcuts.help(text, command, in: shortcutContext)
    }

    /// What holds for the keybindings' conditions while the viewer is open.
    private var shortcutContext: Set<String> {
        var context = markup == nil ? Shortcuts.viewing : Shortcuts.markingUp
        if case .image = loaded { context.insert(Shortcuts.imageShown) }
        return context
    }

    @ViewBuilder private func content(_ item: ViewedMedia?) -> some View {
        switch loaded {
        case .image(let image, let scale):
            ZoomableImage(
                image: image,
                size: svgSize ?? pictureSize ?? CGSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale),
                margin: markup == nil ? ZoomingScrollView.viewerMargin : Self.markupMargin,
                largestFit: Self.largestFit(svgSize, opening: item?.drawnSize),
                menu: menu,
                clickedBeside: { if markup == nil { store.closeViewer() } },
                markup: markup,
                checker: checker,
                edgeRoom: Self.edgeRoom
            )
            .id(item?.identity)
            .ignoresSafeArea()
        case .video(let player):
            // The player is only as large as the video, so a click beside it closes the viewer.
            if let videoSize {
                PlayerView(player: player, ready: $playerReady, fullScreen: $fullScreen, menu: menu)
                    .aspectRatio(videoSize, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
                    .overlay {
                        if !playerReady {
                            Spinner(size: ControlSize.large.symbol)
                                .foregroundStyle(Color.themeMutedForegroundOverPicture)
                        }
                    }
                    .padding(.horizontal, ZoomingScrollView.viewerMargin.width)
                    .padding(.vertical, ZoomingScrollView.viewerMargin.height)
            } else {
                Spinner(size: ControlSize.large.symbol)
                    .foregroundStyle(Color.themeMutedForegroundOverPicture)
            }
        case nil:
            Group {
                if let failure {
                    Text(failure)
                } else if let item, let fraction {
                    Text("Downloading \(item.name) · \(Int(fraction * 100))%").monospacedDigit()
                } else {
                    Spinner(size: ControlSize.large.symbol)
                }
            }
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForegroundOverPicture)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 48)
        }
    }

    /// The room between the pill and Close, which Close takes presses in.
    private static let buttonGap: CGFloat = 8
    /// The room between the corner's buttons and the window's top and trailing edges.
    fileprivate static let cornerInset: CGFloat = 16
    /// How far past its top and bottom a zoomed-in picture scrolls: clear of the buttons over it,
    /// and as far again from them.
    private static let edgeRoom = 2 * cornerInset + ControlSize.large.height
    /// The room on each side of the name: what the pill of four and Close take and a gap, the same
    /// on both sides so the name stays centered and doesn't move when the buttons come in.
    private static var nameInset: CGFloat {
        cornerInset + 5 * ControlSize.large.height + buttonGap + cornerInset
    }

    /// The room around a picture being marked up, which keeps it clear of the bar under it.
    private static let markupMargin = CGSize(
        width: ZoomingScrollView.viewerMargin.width, height: cornerInset + 8 + ControlSize.large.height + 12 + 12)
    /// The same beside Cancel and Add to Message.
    private static let markupNameInset: CGFloat = 300

    private static var scale: CGFloat { NSScreen.main?.backingScaleFactor ?? 2 }

    private struct Decoded {
        let loaded: Loaded
        let checker: Pictures.Checker?
        let svgSize: CGSize?
        let pictureSize: CGSize?
        let sharp: Bool
    }

    /// What is decoded of an image already, to show at once at its size and on its checkerboard:
    /// the sharp picture from when it was viewed before, or else a smaller one, while the sharp one
    /// is decoded to take its place.
    private static func decoded(_ item: ViewedMedia) -> Decoded? {
        guard !item.video, case .media(let id) = item.source else { return nil }
        let sharpKey = Pictures.viewKey(id)
        let sharp = Pictures.cached(sharpKey).map { (key: sharpKey, image: $0) }
        guard let (key, image) = sharp ?? Pictures.preview(id) else { return nil }
        return Decoded(
            loaded: .image(image, scale: scale),
            checker: Pictures.isSeenThrough(key) ? Pictures.checker(behind: key) : nil,
            svgSize: Pictures.svgSize(key),
            pictureSize: item.knownPixels.map { CGSize(width: $0.width / scale, height: $0.height / scale) },
            sharp: sharp != nil)
    }

    /// How much a picture is enlarged to fit at most: an SVG up to the size its row shows it at.
    static func largestFit(_ svgSize: CGSize?, opening drawn: CGSize?) -> CGFloat {
        guard let svgSize, let drawn, svgSize.width > 0 else { return ZoomingScrollView.viewerLargestFit }
        return max(1, drawn.width / svgSize.width)
    }

    private static func copyTitle(_ item: ViewedMedia) -> String {
        item.video ? "Copy Video" : "Copy Image"
    }

    /// What a right click on the picture offers, as the corner's buttons do.
    private func menu() -> [MenuAction] {
        guard let file, let item = viewing.item else { return [] }
        return [
            MenuAction(title: Self.copyTitle(item), symbol: .copy) {
                MediaFiles.copy(file, video: item.video, named: item.name)
                copies += 1
            },
            MenuAction(title: MediaFiles.saveTitle, symbol: .download) { MediaFiles.save(file, named: item.name) },
        ]
    }

    /// What else can be done with an image or a video of the open thread.
    private func moreMenu(_ item: ViewedMedia) -> some View {
        var items = [MenuItem("Show in Chat", symbol: .messageSquareText) { store.showInChat(item) }]
        if case .media(let id) = item.source {
            items.append(MenuItem("Add to Message", symbol: .paperclip) { store.addToMessage(id, name: item.name) })
        }
        return EndMenu(
            icon: .ellipsis, help: "More", variant: .overlayGhost, size: PillButton.size,
            symbolSize: ControlSize.large.smallSymbol, round: true, margin: PillButton.margin(first: file == nil, last: true), items: items)
    }

    private func roundButton(_ symbol: Symbol, help: String, margin: EdgeInsets = EdgeInsets(), action: @escaping () -> Void) -> some View {
        ActionButton(
            icon: symbol, help: help, variant: .overlay, size: .large, symbolSize: ControlSize.large.smallSymbol, round: true,
            margin: margin, action: action
        )
    }

    private func pillButton(
        _ symbol: Symbol, help: String, first: Bool = false, last: Bool = false, action: @escaping () -> Void
    ) -> some View {
        ActionButton(
            icon: symbol, help: help, variant: .overlayGhost, size: PillButton.size,
            symbolSize: ControlSize.large.smallSymbol, round: true, margin: PillButton.margin(first: first, last: last), action: action
        )
    }

    /// The player's own full screen and the save panel take the keys while they are up.
    private func handle(_ event: NSEvent) -> Bool {
        guard !fullScreen, !(event.window is NSPanel) else { return false }
        let flags = event.modifierFlags
        let command = ShortcutMonitor.shared.command(of: event, in: shortcutContext)
        if let markup { return handleMarkup(command, event, markup) }
        switch command {
        case "viewer.markUp":
            guard markable else { return true }
            startMarkup()
        case "viewer.copy":
            guard let file, let item = viewing.item else { return false }
            MediaFiles.copy(file, video: item.video, named: item.name)
            copies += 1
        case "viewer.save":
            guard let file, let item = viewing.item else { return false }
            MediaFiles.save(file, named: item.name)
        case "viewer.close": store.closeViewer()
        case let command? where command.hasPrefix(Self.zoomCommand): return ZoomingScrollView.zoom(command)
        case "viewer.previous": store.viewNext(-1)
        case "viewer.next": store.viewNext(1)
        case "viewer.playPause":
            guard case .video(let player) = loaded else { return true }
            player.timeControlStatus == .paused ? player.play() : player.pause()
        default: return !flags.contains(.command)
        }
        return true
    }

    private func pause() {
        guard case .video(let player) = loaded else { return }
        player.pause()
    }

    private func load(_ item: ViewedMedia?) {
        pause()
        (loaded, failure, fraction, playerReady, videoSize, file, checker, svgSize, pictureSize) =
            (nil, nil, nil, false, nil, nil, nil, nil, nil)
        guard let item else { return }
        let scale = Self.scale
        let ready = Self.decoded(item)
        if let ready { (loaded, checker, svgSize, pictureSize) = (ready.loaded, ready.checker, ready.svgSize, ready.pictureSize) }
        let show = { (file: URL) in
            self.file = file
            guard item.video else {
                guard ready?.sharp != true else { return }
                let id = if case .media(let media) = item.source { Pictures.viewKey(media) } else { "view:\(file.path)" }
                return Pictures.decode(file, id: id, maxPixels: 8192) { image in
                    guard viewing.item == item else { return }
                    checker = Pictures.isSeenThrough(id) ? Pictures.checker(behind: id) : nil
                    svgSize = Pictures.svgSize(id)
                    loaded = image.map { .image($0, scale: scale) } ?? loaded
                    failure = loaded == nil ? "This image couldn't be shown." : nil
                }
            }
            // A video the Mac's player can't play opens in the app the Mac has for it.
            guard Self.playedHere.contains(file.pathExtension.lowercased()) else {
                NSWorkspace.shared.open(file)
                return store.closeViewer()
            }
            let asset = AVURLAsset(url: file)
            let player = AVPlayer(playerItem: AVPlayerItem(asset: asset))
            loaded = .video(player)
            Task {
                let size = await Self.shownSize(of: asset)
                guard case .video(let shown) = loaded, shown === player else { return }
                guard let size else { return (loaded, failure) = (nil, "This video couldn't be played.") }
                videoSize = size
                player.play()
            }
        }
        switch item.source {
        case .file(let file): show(file)
        case .media(let id):
            store.fetchMedia(id) { fetched in
                guard viewing.item == item else { return }
                switch fetched {
                case .success(let file): show(file)
                case .failure(let error): failure = FileRowView.firstSentence(of: error.localizedDescription)
                }
            }
        }
    }
}

extension MediaViewer {
    /// The size of the asset's video as it is shown, turned as it was filmed.
    fileprivate static func shownSize(of asset: AVURLAsset) async -> CGSize? {
        guard let track = try? await asset.loadTracks(withMediaType: .video).first,
            let (natural, transform) = try? await track.load(.naturalSize, .preferredTransform)
        else { return nil }
        let size = natural.applying(transform)
        guard size.width != 0, size.height != 0 else { return nil }
        return CGSize(width: abs(size.width), height: abs(size.height))
    }
}

/// The Mac's player with its controls and its full-screen button. `ready` is set once it draws
/// its first frame, `fullScreen` while it fills the screen.
private struct PlayerView: NSViewRepresentable {
    let player: AVPlayer
    @Binding var ready: Bool
    @Binding var fullScreen: Bool
    let menu: () -> [MenuAction]

    func makeNSView(context: Context) -> MenuPlayerView {
        let view = MenuPlayerView()
        view.controlsStyle = .floating
        view.showsFullScreenToggleButton = true
        view.delegate = context.coordinator
        context.coordinator.watch(view)
        return view
    }

    func updateNSView(_ view: MenuPlayerView, context: Context) {
        context.coordinator.parent = self
        view.menuActions = menu
        guard view.player !== player else { return }
        view.player = player
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, AVPlayerViewDelegate {
        var parent: PlayerView
        private var ready: NSKeyValueObservation?

        init(_ parent: PlayerView) { self.parent = parent }

        func watch(_ view: AVPlayerView) {
            ready = view.observe(\.isReadyForDisplay, options: [.initial, .new]) { [weak self] view, _ in
                let ready = view.isReadyForDisplay
                DispatchQueue.main.async { self?.parent.ready = ready }
            }
        }

        func playerViewWillEnterFullScreen(_ playerView: AVPlayerView) { parent.fullScreen = true }

        func playerViewDidExitFullScreen(_ playerView: AVPlayerView) { parent.fullScreen = false }
    }
}

/// The Mac's player, with what a right click on it offers.
private final class MenuPlayerView: AVPlayerView {
    var menuActions: () -> [MenuAction] = { [] }

    override func menu(for event: NSEvent) -> NSMenu? {
        let actions = menuActions()
        return actions.isEmpty ? super.menu(for: event) : NSMenu(actions)
    }
}

/// A `CGImage` or an `NSImage`, at `size` in points when it isn't zoomed.
struct ZoomableImage: NSViewRepresentable {
    let image: AnyObject
    let size: CGSize
    let margin: CGSize
    var radius: CGFloat = 0
    /// The most it is enlarged to fit, as a multiple of `size`.
    var largestFit: CGFloat = 1
    /// Whether the keybindings' zoom keys are this image's.
    var keys = true
    /// What a right click on the picture offers.
    var menu: () -> [MenuAction] = { [] }
    var clickedBeside: () -> Void = {}
    /// Takes the pointer to draw marks while it is set.
    var markup: MarkupSession?
    /// The checkerboard all of the view shows behind it, with a frame at its edges.
    var checker: Pictures.Checker?
    /// How far past its top and bottom it scrolls once it is taller than the view, at least its margin.
    var edgeRoom: CGFloat = 0

    func makeNSView(context: Context) -> ZoomingScrollView {
        ZoomingScrollView(margin: margin, radius: radius, largestFit: largestFit)
    }

    func updateNSView(_ view: ZoomingScrollView, context: Context) {
        view.putAway(context.environment.putAway)
        view.keys = keys
        view.menuActions = menu
        view.clickedBeside = clickedBeside
        view.largestFit = largestFit
        view.edgeRoom = edgeRoom
        view.show(image, size: size)
        view.markup = markup
        view.margin = margin
        view.checker = checker
    }
}

/// An image that fits the window until it is zoomed: by pinching, a double click, or the
/// keybindings' zoom keys. Zoomed, it is moved by scrolling or dragging, or
/// only by scrolling while it is marked up, when dragging draws.
final class ZoomingScrollView: NSScrollView {
    /// The room around a picture that fits: clear of the corner's buttons by a gap.
    static let viewerMargin = CGSize(width: 64, height: MediaViewer.cornerInset + ControlSize.large.height + 8)
    /// A small image is enlarged to fit the viewer, up to twice its size.
    static let viewerLargestFit: CGFloat = 2
    /// How much smaller than fitting, or than its real size if that is smaller, an image zooms out.
    private static let zoomOut: CGFloat = 4

    var keys = true {
        didSet { claimKeys() }
    }
    var menuActions: () -> [MenuAction] = { [] }
    var clickedBeside: () -> Void = {}
    /// The room around the picture when it fits: more while it is marked up, to clear the bar.
    var margin: CGSize {
        didSet {
            placeEdges()
            guard margin != oldValue else { return }
            let wasFitted = abs(magnification - fitFor(oldValue)) < 0.001
            limitZoom()
            guard wasFitted else { return }
            animator().magnification = fit
        }
    }
    private let radius: CGFloat
    var largestFit: CGFloat
    private let picture = FlippedView()
    /// The checkerboard behind the picture, which stays put while the picture zooms and scrolls.
    private let grid = NSView()
    private var pressedBeside = false
    private var canvas: MarkupCanvas?

    var markup: MarkupSession? {
        get { canvas?.session }
        set {
            guard newValue !== canvas?.session else { return }
            canvas?.removeFromSuperview()
            canvas = newValue.map(MarkupCanvas.init)
            if let canvas {
                canvas.frame = picture.bounds
                canvas.autoresizingMask = [.width, .height]
                picture.addSubview(canvas)
            }
            window?.invalidateCursorRects(for: self)
        }
    }

    var checker: Pictures.Checker? {
        didSet {
            guard checker != oldValue else { return }
            paintChecker()
        }
    }

    /// Fills the view with the checkerboard, which stays put while the picture zooms over it, and
    /// frames the picture as thinly however far it is zoomed.
    private func paintChecker() {
        grid.layer?.backgroundColor = checker?.pattern().cgColor
        picture.layer?.borderColor = checker?.frame.cgColor
        picture.layer?.borderWidth = checker == nil ? 0 : 1 / magnification
    }

    private var fit: CGFloat { fitFor(margin) }

    var edgeRoom: CGFloat = 0 {
        didSet { placeEdges() }
    }

    /// A picture taller than the view scrolls past its top and bottom, so that they can be brought
    /// clear of the buttons over the view.
    private func placeEdges() {
        let down = max(margin.height, edgeRoom)
        contentInsets = NSEdgeInsets(top: down, left: 0, bottom: down, right: 0)
    }

    /// Zooms out to a quarter of fitting, or of its real size if that is smaller, and in to eight
    /// times its real size, or four times the size that fills the view if that is more.
    private func limitZoom() {
        minMagnification = smallest
        maxMagnification = max(8, fitFor(margin, largest: .infinity) * 4)
    }

    private func fitFor(_ margin: CGSize, largest: CGFloat? = nil) -> CGFloat {
        let size = picture.frame.size
        guard size.width > 0, size.height > 0, bounds.width > 0 else { return 1 }
        let width = (bounds.width - 2 * margin.width) / size.width
        let height = (bounds.height - 2 * margin.height) / size.height
        return max(0.01, min(largest ?? largestFit, width, height))
    }

    /// An image enlarged to fit can still be shown at its real size, and either can be zoomed out
    /// to a quarter of that.
    private var smallest: CGFloat { min(fit, 1) / Self.zoomOut }

    private var fitted: Bool { abs(magnification - fit) < 0.001 }

    init(margin: CGSize, radius: CGFloat, largestFit: CGFloat) {
        self.margin = margin
        self.radius = radius
        self.largestFit = largestFit
        super.init(frame: .zero)
        contentView = CenteringClipView()
        placeEdges()
        grid.wantsLayer = true
        addSubview(grid, positioned: .below, relativeTo: contentView)
        documentView = picture
        picture.wantsLayer = true
        picture.layer?.masksToBounds = true
        picture.layer?.cornerCurve = CALayerCornerCurve.continuous
        picture.layer?.minificationFilter = .trilinear
        drawsBackground = false
        allowsMagnification = true
        automaticallyAdjustsContentInsets = false
        (minMagnification, maxMagnification) = (1, 8)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// Shows the picture, fitted, or in place of one of the same size without moving or zooming.
    func show(_ image: AnyObject, size: CGSize) {
        guard picture.layer?.contents as AnyObject? !== image else { return }
        picture.layer?.contents = image
        guard picture.frame.size != size else { return }
        picture.setFrameSize(size)
        limitZoom()
        magnification = fit
    }

    override func setFrameSize(_ size: NSSize) {
        let wasFitted = fitted
        super.setFrameSize(size)
        grid.frame = bounds
        limitZoom()
        guard wasFitted || magnification < smallest else { return }
        magnification = fit
    }

    override func reflectScrolledClipView(_ clipView: NSClipView) {
        super.reflectScrolledClipView(clipView)
        picture.layer?.cornerRadius = radius / magnification
        paintChecker()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        super.hitTest(point) == nil ? nil : self
    }

    override func resetCursorRects() {
        guard canvas != nil else { return super.resetCursorRects() }
        addCursorRect(bounds, cursor: .crosshair)
    }

    /// Where the pointer is on the canvas, in the image's pixels, and how far from a pin it may be.
    private func marking(_ event: NSEvent) -> (session: MarkupSession, point: CGPoint, slop: CGFloat)? {
        guard let canvas else { return nil }
        let point = canvas.pixel(canvas.convert(event.locationInWindow, from: nil))
        return (canvas.session, point, canvas.pixels(6, zoom: magnification))
    }

    override func mouseDown(with event: NSEvent) {
        pressedBeside = false
        if let marking = marking(event) { return marking.session.down(at: marking.point, slop: marking.slop) }
        pressedBeside = !onPicture(event)
        guard event.clickCount == 2, !pressedBeside else { return }
        toggleZoom(at: contentView.convert(event.locationInWindow, from: nil))
    }

    override func mouseDragged(with event: NSEvent) {
        if let marking = marking(event) { return marking.session.drag(to: marking.point) }
        guard !pressedBeside else { return }
        var origin = contentView.bounds.origin
        origin.x -= event.deltaX / magnification
        origin.y -= event.deltaY / magnification
        contentView.setBoundsOrigin(contentView.constrainBoundsRect(NSRect(origin: origin, size: contentView.bounds.size)).origin)
    }

    override func mouseUp(with event: NSEvent) {
        if let marking = marking(event) { return marking.session.up(at: marking.point) }
        guard pressedBeside, !onPicture(event) else { return }
        clickedBeside()
    }

    override func scrollWheel(with event: NSEvent) {
        guard event.modifierFlags.contains(.command), !event.hasPreciseScrollingDeltas, event.scrollingDeltaY != 0 else {
            return super.scrollWheel(with: event)
        }
        let target = magnification * exp(event.scrollingDeltaY * log(1.12))
        setMagnification(min(max(target, smallest), maxMagnification), centeredAt: contentView.convert(event.locationInWindow, from: nil))
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let actions = menuActions()
        guard onPicture(event), !actions.isEmpty else { return nil }
        return NSMenu(actions)
    }

    override func smartMagnify(with event: NSEvent) {
        guard canvas == nil else { return }
        toggleZoom(at: contentView.convert(event.locationInWindow, from: nil))
    }

    /// Runs a zoom command of the keybindings on the image that has the keys. Whether there was one.
    static func zoom(_ command: String) -> Bool {
        guard let view = withKeys, view.window?.isKeyWindow == true else { return false }
        switch command {
        case "image.zoomIn": view.zoom(to: view.magnification * 1.5)
        case "image.zoomOut": view.zoom(to: view.magnification / 1.5)
        case "image.actualSize": view.zoom(to: 1)
        case "image.zoomToFit": view.zoom(to: view.fit)
        default: return false
        }
        return true
    }

    /// Whether an image in the key window takes the zoom keys.
    static var takesKeys: Bool { withKeys?.window?.isKeyWindow == true }

    private static weak var withKeys: ZoomingScrollView?

    private func claimKeys() {
        if keys, window != nil {
            Self.withKeys = self
        } else if Self.withKeys === self {
            Self.withKeys = nil
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        claimKeys()
    }

    private func onPicture(_ event: NSEvent) -> Bool {
        picture.bounds.contains(picture.convert(event.locationInWindow, from: nil))
    }

    private func toggleZoom(at point: NSPoint) {
        animator().setMagnification(fitted ? max(1, fit * 2) : fit, centeredAt: point)
    }

    private func zoom(to magnification: CGFloat) {
        let center = NSPoint(x: contentView.bounds.midX, y: contentView.bounds.midY)
        animator().setMagnification(min(max(magnification, smallest), maxMagnification), centeredAt: center)
    }
}

/// Keeps a picture smaller than the window in its middle.
/// Centres a picture that fits with the scroll view's insets around it; a larger one scrolls past
/// its edges by those insets.
private final class CenteringClipView: NSClipView {
    override func constrainBoundsRect(_ proposed: NSRect) -> NSRect {
        var rect = super.constrainBoundsRect(proposed)
        guard let document = documentView, rect.width > 0 else { return rect }
        let insets = (superview as? NSScrollView)?.contentInsets ?? NSEdgeInsetsZero
        let scale = frame.width / rect.width
        let across = (insets.left + insets.right) / scale
        let down = (insets.top + insets.bottom) / scale
        if rect.width >= document.frame.width + across { rect.origin.x = (document.frame.width - rect.width) / 2 }
        if rect.height >= document.frame.height + down { rect.origin.y = (document.frame.height - rect.height) / 2 }
        return rect
    }
}

private extension View {
    /// Words in a capsule over the picture, as the round buttons beside them are drawn.
    func pill() -> some View {
        foregroundStyle(Color.themeForeground)
            .padding(.horizontal, 10)
            .frame(height: 24)
            .background(Color.themeOverlayButton, in: Capsule())
            .overlay { Capsule().strokeBorder(Color.themeBorderOverlayButton, lineWidth: 1) }
    }
}
#endif
