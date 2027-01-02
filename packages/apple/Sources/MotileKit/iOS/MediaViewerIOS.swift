#if os(iOS)
import AVKit
import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

/// The images and videos of the composer, of a message or of the whole thread, one at a time
/// over the whole screen, with its name and a close button on glass at the top left and copy and
/// share at the bottom right. A swipe goes through them, a pinch or a double tap zooms an image, a tap hides or shows the
/// buttons, and a pull down closes it. An image can be marked up, to put in the composer: one finger
/// draws, two move and zoom it.
struct MediaViewer: View {
    private static let barGap: CGFloat = 6

    @Environment(AppStore.self) private var store
    @Environment(ViewerPresentation.self) private var presentation
    let viewing: Viewing
    /// The place swiped to, once the swipe has settled.
    @State private var page: Int
    @State private var zoomed = false
    @State private var shared: URL?
    @State private var chrome = true
    @State private var copied = false
    /// The image shown, decoded, which marking up starts from.
    @State private var picture: CGImage?
    @State private var markup: MarkupSession?
    /// The image before its marks, when a marked-up attachment is marked up again.
    @State private var markupPicture: CGImage?
    @State private var discarding = false
    @State private var markupFailed = false
    /// The checkerboard behind the picture shown: on the light one, the viewer's chrome is light.
    @State private var checker: Pictures.Checker?
    /// Where the screen ends, in global coordinates, which the buttons at the bottom slide out past.
    @State private var screenBottom: CGFloat = 0

    init(viewing: Viewing) {
        self.viewing = viewing
        _page = State(initialValue: viewing.index)
    }

    var body: some View {
        let item = viewing.item
        ZStack {
            MediaPager(places: viewing.loaded, newestFirst: viewing.newestFirst, index: $page, swipes: markup == nil) { position in
                let current = position == page
                return Group {
                    if let item = viewing.item(at: position) {
                        MediaPage(
                            item: item, shown: current, zoomed: $zoomed,
                            file: current ? $shared : .constant(nil), picture: current ? $picture : .constant(nil),
                            shownChecker: current ? $checker : .constant(nil), room: room,
                            markup: current ? markup : nil, markupPicture: current ? markupPicture : nil,
                            controls: current && markup != nil ? Self.markupControls : EdgeInsets(), tapped: toggleChrome
                        )
                        .id(item.identity)
                    }
                }
                .environment(store)
                .environment(presentation)
            }
            .ignoresSafeArea()
            .opacity(presentation.pagesShown ? 1 : 0)
        }
        .overlay(alignment: .top) {
            if let markup {
                markupTop(markup)
            } else {
                top(item)
            }
        }
        .overlay(alignment: .bottomTrailing) {
            if markup == nil { bottom(item) }
        }
        .overlay(alignment: .bottom) {
            if let markup {
                VStack(spacing: 10) {
                    if markupFailed {
                        Text("This image couldn't be marked up.")
                            .font(.ui(.sm))
                            .foregroundStyle(Color.themeForegroundOverPicture)
                    }
                    MarkupBar(session: markup)
                }
                .padding(.horizontal, 12)
                .padding(.bottom, Self.barGap)
                .appearing(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.snappy(duration: 0.25), value: markup == nil)
        .alert("Discard Your Marks?", isPresented: $discarding) {
            Button("Discard", role: .destructive) { endMarkup() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The image stays as it was.")
        }
        .onChange(of: page) {
            guard page != viewing.index else { return }
            if !store.viewNext(viewing.position(of: page) - viewing.position) { page = viewing.index }
        }
        .onChange(of: viewing.index) {
            page = viewing.index
            endMarkup()
        }
        .onChange(of: store.markupStep) { follow(store.markupStep) }
        .onChange(of: zoomed || markup != nil, initial: true) { presentation.holds = zoomed || markup != nil }
        .onChange(of: shared) { MarkupSession.read(viewing.item?.video == false ? shared : nil) }
        .onDisappear {
            markup?.close()
            MarkupSession.read(nil)
        }
        .preferredColorScheme(checker == .light ? .light : .dark)
        .statusBarHidden(!buttonsShown(item))
        .persistentSystemOverlays(.hidden)
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY + $0.safeAreaInsets.bottom } action: { screenBottom = $0 }
        .task(id: copied) {
            guard copied, (try? await Task.sleep(for: .seconds(1.2))) != nil else { return }
            copied = false
        }
    }

    /// What the buttons take inside the safe area, which a zoomed-in picture is brought clear of.
    private var room: CGFloat { GlassButtonStyle.side + Self.barGap }

    /// What a video keeps clear of above and below, inside the safe area: the buttons, and a gap.
    static let videoRoom: CGFloat = GlassButtonStyle.side + barGap + 8

    /// Where a video of `size` shows on a screen of `bounds`: fitted between the buttons.
    static func videoFrame(_ size: CGSize, in bounds: CGRect, safeArea: UIEdgeInsets) -> CGRect {
        let box = bounds.inset(by: UIEdgeInsets(
            top: safeArea.top + videoRoom, left: safeArea.left, bottom: safeArea.bottom + videoRoom, right: safeArea.right))
        return MediaSources.fitted(size, in: box)
    }

    /// The system's player draws its own controls, so a video keeps the buttons.
    private func buttonsShown(_ item: ViewedMedia?) -> Bool { chrome || item?.video == true }

    private func toggleChrome() {
        guard markup == nil else { return }
        withAnimation(.easeInOut(duration: 0.3)) { chrome.toggle() }
    }

    private func top(_ item: ViewedMedia?) -> some View {
        ZStack {
            title(item)
                .padding(.horizontal, GlassButtonStyle.side + 8)
            Button { store.closeViewer() } label: { Image(.x, size: .xl) }
                .buttonStyle(.glassSymbol)
                .glassButton(in: Circle())
                .accessibilityLabel("Close")
                .frame(maxWidth: .infinity, alignment: .leading)
            if let item, item.shownIn != nil {
                more(item)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, Self.barGap)
        .shown(buttonsShown(item), closing: presentation.closing, edge: .top, screenBottom: screenBottom)
        .inside(presentation.safeArea, alignment: .top)
    }

    /// What else can be done with an image or a video of the open thread.
    private func more(_ item: ViewedMedia) -> some View {
        Menu {
            MenuItem("Show in Chat", symbol: .messageSquareText) { store.showInChat(item) }
            if case .media(let id) = item.source {
                MenuItem("Add to Message", symbol: .paperclip) { store.addToMessage(id, name: item.name) }
            }
        } label: {
            Image(.ellipsis, size: .xl)
        }
        .buttonStyle(.glassSymbol)
        .glassButton(in: Circle())
        .accessibilityLabel("More")
    }

    @ViewBuilder private func bottom(_ item: ViewedMedia?) -> some View {
        if let shared, let item {
            HStack(spacing: 0) {
                if picture != nil, !item.video {
                    Button { startMarkup() } label: { Image(.pencilLine, size: .xl) }
                        .accessibilityLabel("Mark Up")
                }
                Button {
                    MediaFiles.copy(shared, video: item.video, named: item.name)
                    copied = true
                } label: {
                    Image(copied ? .check : .copy, size: .xl)
                }
                .accessibilityLabel(item.video ? "Copy Video" : "Copy Image")
                ShareLink(item: shared) { Image(.share, size: .xl) }
                    .accessibilityLabel("Share")
            }
            .buttonStyle(.glassSymbol)
            .padding(.horizontal, 4)
            .glassButton(in: Capsule())
            .padding(.trailing, 16)
            .padding(.bottom, Self.barGap)
            .shown(buttonsShown(item), closing: presentation.closing, edge: .bottom, screenBottom: screenBottom)
            .inside(presentation.safeArea, alignment: .bottomTrailing)
        }
    }

    private func markupTop(_ markup: MarkupSession) -> some View {
        HStack {
            Button { cancelMarkup() } label: { Image(.x, size: .xl) }
                .buttonStyle(.glassSymbol)
                .glassButton(in: Circle())
                .accessibilityLabel("Cancel")
            Spacer()
            ActionButton(
                markup.attachment == nil ? "Add to Message" : "Done", variant: .primary, size: .large, pending: markup.finishing,
                round: true, glass: true
            ) { finishMarkup() }
            .disabled(!markup.changed && markup.attachment != nil)
        }
        .padding(.horizontal, 16)
        .padding(.top, Self.barGap)
    }

    /// What the buttons at the top and the bar at the bottom take while an image is marked up, and
    /// a gap.
    private static let markupControls = EdgeInsets(
        top: barGap + GlassButtonStyle.side + 8, leading: 0, bottom: barGap + floatingHeight + 8, trailing: 0)

    private static var markupFolder: URL {
        FileManager.default.temporaryDirectory.appending(path: "motile-attachments/markup", directoryHint: .isDirectory)
    }

    /// Marks up the image shown, or goes on with the marks it was given in the composer, over the
    /// image before them.
    private func startMarkup() {
        guard let shared, let picture, let item = viewing.item else { return }
        markupFailed = false
        guard let saved = item.attachment.flatMap({ id in store.attachments.first { $0.id == id }?.markup }) else {
            markup = MarkupSession(source: shared, name: item.name, attachment: item.attachment, width: picture.width, height: picture.height, saved: nil)
            return
        }
        Pictures.decode(saved.original, id: "view:\(saved.original.path)", maxPixels: 6144) { original in
            guard viewing.item == item, let original else { return }
            markupPicture = original
            markup = MarkupSession(
                source: saved.original, name: saved.name, attachment: item.attachment, width: original.width, height: original.height, saved: saved)
        }
    }

    private func cancelMarkup() {
        guard let markup else { return }
        guard !markup.changed else { return discarding = true }
        endMarkup()
    }

    private func endMarkup() {
        markup?.close()
        (markup, markupPicture) = (nil, nil)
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

    /// What `do.sh` asks of the markup.
    private func follow(_ step: String?) {
        guard let step else { return }
        store.markupStep = nil
        let words = step.split(separator: " ").map(String.init)
        let rest = words.dropFirst().joined(separator: " ")
        switch words.first {
        case "start": startMarkup()
        case "tool": markup?.tool = MarkupTool(rawValue: rest) ?? .pen
        case "ink": markup?.ink = rest
        case "inks": markup?.inksOpen = true
        case "draw":
            guard let markup else { return }
            let values = words.dropFirst().compactMap(Double.init)
            let points = stride(from: 0, to: values.count - 1, by: 2).map {
                CGPoint(x: values[$0] * markup.width, y: values[$0 + 1] * markup.height)
            }
            guard let first = points.first, let last = points.last else { return }
            markup.down(at: first, slop: 8)
            points.dropFirst().forEach { markup.drag(to: $0) }
            markup.up(at: last)
        case "note": markup?.note = rest
        case "keep": markup?.deselect()
        case "done": finishMarkup()
        case "cancel": cancelMarkup()
        default: break
        }
    }

    private func title(_ item: ViewedMedia?) -> some View {
        VStack(spacing: 1) {
            if let item {
                Text(item.name)
                    .font(.ui(.sm, weight: .semibold))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            if viewing.count > 1 {
                Text("\(viewing.index + 1) of \(viewing.count)")
                    .font(.ui(.xxs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .foregroundStyle(Color.themeForeground)
        .padding(.horizontal, 16)
        .frame(height: GlassButtonStyle.side)
        .glassSurface(in: Capsule())
    }
}

private extension View {
    /// Laid out inside `safeArea` of the whole screen, wherever a pull has moved the viewer.
    func inside(_ safeArea: EdgeInsets, alignment: Alignment = .center) -> some View {
        frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
            .padding(safeArea)
            .ignoresSafeArea(.container)
    }

    /// Hidden with a tap, the buttons slide on Telegram's curve to just past their edge of the screen,
    /// and only show while they are clear of it: they are gone before they reach it, and fade in once
    /// they have left it. As the viewer is pulled or closes, they only fade.
    func shown(_ shown: Bool, closing: Bool, edge: VerticalEdge, screenBottom: CGFloat) -> some View {
        let visible = shown && !closing
        let slide = UnitCurve.bezier(startControlPoint: UnitPoint(x: 0.38, y: 0.7), endControlPoint: UnitPoint(x: 0.125, y: 1))
        let fade: Animation = visible ? .easeOut(duration: 0.2).delay(0.1) : .timingCurve(slide, duration: 0.15)
        return animation(fade) { $0.opacity(visible ? 1 : 0) }
            .animation(.timingCurve(slide, duration: 0.4)) {
                $0.visualEffect { content, proxy in
                    let frame = proxy.frame(in: .global)
                    let away = edge == .top ? -frame.maxY : screenBottom - frame.minY
                    return content.offset(y: shown ? 0 : away)
                }
            }
            .allowsHitTesting(visible)
    }
}

/// Swipes through the viewer's pages as Photos does: a page view controller, each page zooming in
/// a scroll view of its own. `index` follows a swipe once it has settled.
private struct MediaPager<Page: View>: UIViewControllerRepresentable {
    private static var gap: CGFloat { 24 }

    /// Those there are pages for, which go on at either end as more are loaded.
    let places: Range<Int>
    let newestFirst: Bool
    @Binding var index: Int
    let swipes: Bool
    let page: (Int) -> Page

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> UIPageViewController {
        let pager = UIPageViewController(transitionStyle: .scroll, navigationOrientation: .horizontal, options: [.interPageSpacing: Self.gap])
        pager.delegate = context.coordinator
        pager.view.backgroundColor = .clear
        pager.setViewControllers([context.coordinator.controller(at: index)], direction: .forward, animated: false)
        return pager
    }

    func updateUIViewController(_ pager: UIPageViewController, context: Context) {
        let coordinator = context.coordinator
        let changed = coordinator.pager.places != places
        coordinator.pager = self
        let shown = pager.viewControllers?.first as? PageController
        if changed, let shown, shown.index != index { coordinator.move(shown, to: index) }
        coordinator.refresh()
        pager.dataSource = swipes && places.count > 1 ? coordinator : nil
        // Set again when the places change, too, for the pages beside to be asked for again.
        guard let shown, shown.index != index || changed else { return }
        pager.setViewControllers([coordinator.controller(at: index)], direction: (index >= shown.index) != newestFirst ? .forward : .reverse, animated: false)
    }

    final class PageController: UIHostingController<Page> {
        var index: Int

        init(index: Int, page: Page) {
            self.index = index
            super.init(rootView: page)
            view.backgroundColor = .clear
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not used") }
    }

    final class Coordinator: NSObject, UIPageViewControllerDataSource, UIPageViewControllerDelegate {
        var pager: MediaPager
        /// The pages made and still held by the page view controller.
        private let pages = NSMapTable<NSNumber, PageController>.strongToWeakObjects()

        init(_ pager: MediaPager) {
            self.pager = pager
        }

        func controller(at index: Int) -> PageController {
            if let page = pages.object(forKey: index as NSNumber) { return page }
            let page = PageController(index: index, page: pager.page(index))
            pages.setObject(page, forKey: index as NSNumber)
            return page
        }

        /// Moves the shown page to its place in a list counted again, so that what it shows isn't
        /// made again when it is the same.
        func move(_ page: PageController, to index: Int) {
            pages.removeObject(forKey: page.index as NSNumber)
            page.index = index
            page.rootView = pager.page(index)
            pages.setObject(page, forKey: index as NSNumber)
        }

        func refresh() {
            for case let page as PageController in pages.objectEnumerator() ?? NSEnumerator() {
                page.rootView = pager.page(page.index)
            }
        }

        func pageViewController(_ pageViewController: UIPageViewController, viewControllerBefore viewController: UIViewController) -> UIViewController? {
            controller(-1, from: viewController)
        }

        func pageViewController(_ pageViewController: UIPageViewController, viewControllerAfter viewController: UIViewController) -> UIViewController? {
            controller(1, from: viewController)
        }

        private func controller(_ step: Int, from viewController: UIViewController) -> UIViewController? {
            guard let page = viewController as? PageController else { return nil }
            let place = page.index + (pager.newestFirst ? -step : step)
            return pager.places.contains(place) ? controller(at: place) : nil
        }

        func pageViewController(
            _ pageViewController: UIPageViewController, didFinishAnimating finished: Bool, previousViewControllers: [UIViewController],
            transitionCompleted completed: Bool
        ) {
            guard completed, let shown = pageViewController.viewControllers?.first as? PageController else { return }
            pager.index = shown.index
        }
    }
}

/// One image or video of the viewer, fetched as soon as its page is made, which is before it is
/// swiped to.
private struct MediaPage: View {
    private static let playedHere: Set<String> = ["mp4", "mov", "m4v"]
    /// The room between a zoomed-in picture's edge and the buttons it is brought clear of.
    private static let edgeGap: CGFloat = 16

    /// How much a picture is enlarged to fit at most: an SVG up to the size its row shows it at.
    private static func largestFit(_ svgSize: CGSize?, opening drawn: CGSize?) -> CGFloat {
        guard let svgSize, let drawn, svgSize.width > 0 else { return ZoomingScrollView.viewerLargestFit }
        return max(1, drawn.width / svgSize.width)
    }

    @Environment(AppStore.self) private var store
    @Environment(ViewerPresentation.self) private var presentation
    let item: ViewedMedia
    let shown: Bool
    @Binding var zoomed: Bool
    /// The file, once it is here, for the viewer to share.
    @Binding var file: URL?
    /// The image, once it is decoded, for the viewer to mark up.
    @Binding var picture: CGImage?
    /// Its checkerboard, for the viewer's chrome to stand out from.
    @Binding var shownChecker: Pictures.Checker?
    /// What the viewer's buttons take above and below, for a zoomed-in picture to be brought clear of.
    let room: CGFloat
    let markup: MarkupSession?
    /// Shown in place of the image while it is marked up again.
    let markupPicture: CGImage?
    /// The room the buttons over it take, which it keeps clear of.
    let controls: EdgeInsets
    let tapped: () -> Void
    @State private var loaded: Loaded?
    /// The sharp picture, held back while the viewer opens: putting so large a picture on screen
    /// would hold up the zoom.
    @State private var sharp: Loaded?
    @State private var fetched: URL?
    /// Why it can't be shown.
    @State private var failure: String?
    @State private var fraction: Double?
    /// The checkerboard behind a picture with see-through parts.
    @State private var checker: Pictures.Checker?
    /// An SVG's own size, which is its actual size: it is drawn far larger, to stay sharp zoomed.
    @State private var svgSize: CGSize?
    /// The picture's size in points, known before it is decoded.
    @State private var pictureSize: CGSize?

    private enum Loaded: Equatable {
        case image(CGImage, scale: CGFloat)
        case video(AVPlayer)
        /// A video the system's player can't play.
        case other(URL)

        static func == (one: Loaded, other: Loaded) -> Bool {
            switch (one, other) {
            case (.image(let a, _), .image(let b, _)): a === b
            case (.video(let a), .video(let b)): a === b
            case (.other(let a), .other(let b)): a == b
            default: false
            }
        }
    }

    var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .task {
                guard loaded == nil, fetched == nil else { return }
                load()
            }
            .task(id: shown) {
                guard shown else { return pause() }
                handOver()
            }
            .onChange(of: loaded) { handOver() }
            .onChange(of: presentation.closing) {
                guard !presentation.closing, let sharp else { return }
                (loaded, self.sharp) = (sharp, nil)
            }
            .onChange(of: fetched) { handOver() }
            .onChange(of: checker) { handOver() }
            .onReceive(NotificationCenter.default.publisher(for: .mediaProgress)) { note in
                guard case .media(let id) = item.source, note.userInfo?["id"] as? String == id else { return }
                fraction = note.userInfo?["fraction"] as? Double
            }
            .onReceive(NotificationCenter.default.publisher(for: .serverConnected)) { _ in
                guard failure != nil else { return }
                load()
            }
            .onDisappear(perform: pause)
    }

    @ViewBuilder private var content: some View {
        switch loaded {
        case .image(let image, let scale):
            let shown = markupPicture ?? image
            ZoomableImage(
                image: shown,
                size: svgSize ?? pictureSize ?? CGSize(width: CGFloat(shown.width) / scale, height: CGFloat(shown.height) / scale),
                margin: .zero,
                largestFit: Self.largestFit(svgSize, opening: item.drawnSize),
                onZoom: { zoomed = $0 },
                tapped: tapped,
                markup: markup,
                controls: controls,
                checker: checker,
                edgeRoom: room + Self.edgeGap
            )
            .ignoresSafeArea()
        case .video(let player):
            PlayerView(player: player)
                .padding(.vertical, MediaViewer.videoRoom)
                .inside(presentation.safeArea)
        case .other(let url):
            VStack(spacing: 14) {
                Text("This video can't be played here.")
                ShareLink(item: url) {
                    ControlLabel(title: "Open in Another App", icon: nil, size: .large)
                }
                .buttonStyle(.control(.primary, size: .large))
            }
            .font(.ui(.sm))
            .foregroundStyle(Color.themeForegroundOverPicture)
            .tappable(tapped)
        case nil:
            Group {
                if let failure {
                    Text(failure)
                } else if let fraction {
                    Text("Downloading \(item.name) · \(Int(fraction * 100))%").monospacedDigit()
                } else {
                    Spinner(size: ControlSize.large.symbol)
                }
            }
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForegroundOverPicture)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 48)
            .tappable(tapped)
        }
    }

    /// Gives the viewer what the page has, while it is the one shown, and plays its video.
    private func handOver() {
        guard shown else { return }
        (file, shownChecker) = (fetched, checker)
        picture = if case .image(let image, _) = loaded { image } else { nil }
        guard case .video(let player) = loaded else { return }
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        player.play()
    }

    private func pause() {
        guard case .video(let player) = loaded else { return }
        player.pause()
    }

    private func load() {
        (failure, fraction) = (nil, nil)
        showPreview()
        let sharpID: String? = if !item.video, case .media(let id) = item.source { Pictures.viewKey(id) } else { nil }
        let decoded = sharpID.flatMap(Pictures.cached)
        if let sharpID, let decoded { showSharp(decoded, id: sharpID) }
        let show = { (url: URL) in
            fetched = url
            guard item.video else {
                guard decoded == nil else { return }
                let id = sharpID ?? "view:\(url.path)"
                return Pictures.decode(url, id: id, maxPixels: 6144) { showSharp($0, id: id) }
            }
            guard Self.playedHere.contains(url.pathExtension.lowercased()) else { return loaded = .other(url) }
            loaded = .video(AVPlayer(url: url))
        }
        switch item.source {
        case .file(let url): show(url)
        case .media(let id):
            store.fetchMedia(id) { fetched in
                switch fetched {
                case .success(let url): show(url)
                case .failure(let error): failure = FileRowView.firstSentence(of: error.localizedDescription)
                }
            }
        }
    }

    /// Shows the sharp picture, held back while the viewer opens over a smaller one.
    private func showSharp(_ image: CGImage?, id: String) {
        let scale = Platform.pixelsPerPoint
        checker = Pictures.isSeenThrough(id) ? Pictures.checker(behind: id) : nil
        svgSize = Pictures.svgSize(id)
        guard let image else { return failure = loaded == nil ? "This image couldn't be shown." : nil }
        guard presentation.closing, loaded != nil else { return loaded = .image(image, scale: scale) }
        sharp = .image(image, scale: scale)
    }

    /// Shows at once a smaller picture its row or its Media square has decoded, at its size and on
    /// its checkerboard, while the sharp one is decoded to take its place.
    private func showPreview() {
        guard !item.video, case .media(let id) = item.source, let (key, preview) = Pictures.preview(id) else { return }
        let scale = Platform.pixelsPerPoint
        checker = Pictures.isSeenThrough(key) ? Pictures.checker(behind: key) : nil
        svgSize = Pictures.svgSize(key)
        pictureSize = item.knownPixels.map { CGSize(width: $0.width / scale, height: $0.height / scale) }
        loaded = .image(preview, scale: scale)
    }
}

/// A `CGImage` or a `UIImage`, at `size` in points when it isn't zoomed.
struct ZoomableImage: UIViewRepresentable {
    let image: AnyObject
    let size: CGSize
    let margin: CGSize
    var radius: CGFloat = 0
    /// The most it is enlarged to fit, as a multiple of `size`.
    var largestFit: CGFloat = 1
    /// The Mac's zoom keys. A screen is zoomed with fingers.
    var keys = true
    var onZoom: (Bool) -> Void = { _ in }
    var tapped: () -> Void = {}
    /// Takes one finger to draw marks while it is set.
    var markup: MarkupSession?
    /// The room the viewer's buttons take inside the safe area, and above the keyboard at the
    /// bottom, which the picture keeps clear of.
    var controls = EdgeInsets()
    /// The checkerboard all of the view shows behind it, with a frame at its edges.
    var checker: Pictures.Checker?
    /// How far past its top and bottom it scrolls once zoomed in, beyond the safe area.
    var edgeRoom: CGFloat = 0

    func makeUIView(context: Context) -> ZoomingScrollView {
        ZoomingScrollView(margin: margin, radius: radius, largestFit: largestFit)
    }

    func updateUIView(_ view: ZoomingScrollView, context: Context) {
        view.onZoom = onZoom
        view.tapped = tapped
        view.largestFit = largestFit
        view.show(image, size: size)
        view.markup = markup
        view.controls = UIEdgeInsets(top: controls.top, left: controls.leading, bottom: controls.bottom, right: controls.trailing)
        view.checker = checker
        view.edgeRoom = edgeRoom
    }
}

/// An image that fits the screen until it is zoomed: by pinching or a double tap. Zoomed, it is
/// moved by dragging, with two fingers while it is marked up, when one finger draws. It fits
/// between what covers its edges, and keeps the pin whose note is written in sight.
final class ZoomingScrollView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    /// A small image is enlarged to fit the viewer, up to twice its size.
    static let viewerLargestFit: CGFloat = 2
    var onZoom: (Bool) -> Void = { _ in }
    var tapped: () -> Void = {}
    private let margin: CGSize
    var largestFit: CGFloat
    private let picture = UIImageView()
    var pictureView: UIView { picture }
    var showsPicture: Bool { picture.image != nil && picture.bounds.width > 0 }
    var checkerView: UIView { grid }
    /// The checkerboard's pattern, which the viewer's black takes over while the picture flies.
    var checkerPattern: UIColor? { grid.backgroundColor }
    /// Whether it draws its checkerboard and frames the picture: not while the picture is pulled or
    /// flies back into the thread, when the checkerboard stays put on the black and fades with it.
    var showsChecker = true {
        didSet {
            guard showsChecker != oldValue else { return }
            grid.isHidden = !showsChecker
            paintChecker()
        }
    }
    /// The checkerboard behind the picture, kept over the visible bounds so that it stays put while
    /// the picture zooms and is dragged.
    private let grid = UIView()
    /// How far past its top and bottom a zoomed-in picture scrolls, beyond the safe area: clear of
    /// the viewer's buttons.
    var edgeRoom: CGFloat = 0 {
        didSet { if edgeRoom != oldValue { setNeedsLayout() } }
    }
    private var shown: AnyObject?
    private var laidOut = CGSize.zero
    /// The scale that fit the last layout.
    private var fitted: CGFloat = 1
    private var taps: [UIGestureRecognizer] = []
    private var canvas: MarkupCanvas?
    private lazy var drawing: OneFinger = {
        let drawing = OneFinger(target: self, action: #selector(drew(_:)))
        drawing.delegate = self
        return drawing
    }()

    var controls = UIEdgeInsets.zero {
        didSet { measureClear() }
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
        grid.backgroundColor = checker?.pattern()
        picture.layer.borderColor = checker?.frame.cgColor
        picture.layer.borderWidth = checker == nil || !showsChecker ? 0 : 1 / max(zoomScale, 0.01)
    }
    private var keyboard: CGFloat = 0

    /// What covers the edges: the controls, past the safe area or the keyboard.
    private var clear = UIEdgeInsets.zero {
        didSet {
            guard clear != oldValue else { return }
            let wasFitted = abs(zoomScale - fitted) < 0.001
            UIView.animate(withDuration: 0.3) {
                self.refit(reset: wasFitted)
                self.showSelectedPin()
            }
        }
    }

    var markup: MarkupSession? {
        get { canvas?.session }
        set {
            guard newValue !== canvas?.session else { return }
            canvas?.removeFromSuperview()
            canvas = newValue.map(MarkupCanvas.init)
            canvas?.changed = { [weak self] in self?.selectionChanged() }
            let marking = canvas != nil
            panGestureRecognizer.minimumNumberOfTouches = marking ? 2 : 1
            taps.forEach { $0.isEnabled = !marking }
            if let canvas {
                picture.addSubview(canvas)
                fitCanvas()
                addGestureRecognizer(drawing)
            } else {
                removeGestureRecognizer(drawing)
            }
        }
    }

    init(margin: CGSize, radius: CGFloat, largestFit: CGFloat) {
        self.margin = margin
        self.largestFit = largestFit
        super.init(frame: .zero)
        delegate = self
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        contentInsetAdjustmentBehavior = .never
        decelerationRate = .fast
        picture.layer.cornerRadius = radius
        picture.layer.cornerCurve = .continuous
        picture.layer.masksToBounds = radius > 0
        picture.layer.minificationFilter = .trilinear
        grid.isUserInteractionEnabled = false
        addSubview(grid)
        addSubview(picture)
        let double = UITapGestureRecognizer(target: self, action: #selector(doubleTapped(_:)))
        double.numberOfTapsRequired = 2
        addGestureRecognizer(double)
        let single = QuickTap { [weak self] in self?.tapped() }
        single.delegate = self
        addGestureRecognizer(single)
        taps = [double, single]
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(keyboardMoved(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        center.addObserver(self, selector: #selector(keyboardMoved(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        measureClear()
    }

    @objc private func keyboardMoved(_ note: Notification) {
        let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        let hides = note.name == UIResponder.keyboardWillHideNotification
        keyboard = hides ? 0 : frame.map { max(0, convert(bounds, to: nil).maxY - $0.minY) } ?? 0
        measureClear()
    }

    private func measureClear() {
        guard controls != .zero else { return clear = .zero }
        clear = UIEdgeInsets(
            top: safeAreaInsets.top + controls.top, left: safeAreaInsets.left + controls.left,
            bottom: max(safeAreaInsets.bottom, keyboard) + controls.bottom, right: safeAreaInsets.right + controls.right)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private var fit: CGFloat {
        let size = picture.bounds.size
        guard size.width > 0, size.height > 0, bounds.width > 0 else { return 1 }
        let width = (bounds.width - 2 * margin.width - clear.left - clear.right) / size.width
        let height = (bounds.height - 2 * margin.height - clear.top - clear.bottom) / size.height
        return max(0.01, min(largestFit, width, height))
    }

    /// Shows the picture, fitted, or in place of one of the same size without moving or zooming.
    func show(_ image: AnyObject, size: CGSize) {
        guard shown !== image else { return }
        let replacing = shown != nil && picture.bounds.size == size
        shown = image
        picture.image = (image as? UIImage) ?? UIImage(cgImage: image as! CGImage)
        guard !replacing else { return }
        zoomScale = 1
        picture.frame = CGRect(origin: .zero, size: size)
        contentSize = size
        refit(reset: true)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.size != laidOut {
            laidOut = bounds.size
            refit(reset: abs(zoomScale - fitted) < 0.001)
        }
        center()
        grid.frame = bounds
        fitCanvas()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        grid.frame = bounds
        fitCanvas()
    }

    /// Lays the canvas over the part of the picture on screen, drawn at the screen's sharpness
    /// however far the picture is zoomed. It moves with the picture while that is animated.
    private func fitCanvas() {
        guard let canvas else { return }
        let shown = picture.bounds.intersection(convert(bounds, to: picture))
        guard !shown.isNull, shown.width > 0, shown.height > 0 else { return canvas.isHidden = true }
        UIView.performWithoutAnimation {
            canvas.isHidden = false
            canvas.frame = shown
            canvas.contentScaleFactor = Platform.pixelsPerPoint * zoomScale
            canvas.image = picture.bounds.offsetBy(dx: -shown.minX, dy: -shown.minY)
            canvas.setNeedsDisplay()
        }
    }

    /// Moves the picture as far as it goes toward an edge, as a drag would.
    func pan(toward edge: String) {
        var offset = contentOffset
        switch edge {
        case "top": offset.y = -contentInset.top
        case "bottom": offset.y = contentSize.height - bounds.height + contentInset.bottom
        case "left": offset.x = -contentInset.left
        case "right": offset.x = contentSize.width - bounds.width + contentInset.right
        default: return
        }
        setContentOffset(offset, animated: true)
    }

    /// Zooms to `times` its fitted size, as a pinch would.
    func zoom(times: CGFloat) {
        setZoomScale(fitted * times, animated: true)
    }

    private func refit(reset: Bool) {
        guard bounds.width > 0 else { return }
        fitted = fit
        // An image enlarged to fit can still be shown at its real size.
        minimumZoomScale = min(fitted, 1)
        maximumZoomScale = max(4, fitted * 8)
        if reset || zoomScale < minimumZoomScale { zoomScale = fitted }
        center()
    }

    /// Centres a picture smaller than what is left clear in its middle. A zoomed-in one scrolls past
    /// its top and bottom, clear of the safe area and of `edgeRoom`.
    private func center() {
        let across = (bounds.width - clear.left - clear.right - contentSize.width) / 2
        let down = (bounds.height - clear.top - clear.bottom - contentSize.height) / 2
        let room = zoomScale > fitted + 0.001
            ? UIEdgeInsets(top: safeAreaInsets.top + edgeRoom, left: 0, bottom: safeAreaInsets.bottom + edgeRoom, right: 0)
            : .zero
        contentInset = UIEdgeInsets(
            top: clear.top + max(down, room.top), left: clear.left + max(across, room.left),
            bottom: clear.bottom + max(down, room.bottom), right: clear.right + max(across, room.right))
    }

    private var shownPin: Int?

    private func selectionChanged() {
        guard canvas?.session.selected != shownPin else { return }
        shownPin = canvas?.session.selected
        UIView.animate(withDuration: 0.3) { self.showSelectedPin() }
    }

    /// Moves the picture just enough for the selected pin to be clear of what covers the edges.
    private func showSelectedPin() {
        guard let canvas, let pin = canvas.session.selectedPin else { return }
        let center = canvas.convert(canvas.point(CGPoint(x: pin.x, y: pin.y)), to: self)
        let reach = canvas.points(pin.radius) * zoomScale + 16
        let top = contentOffset.y + clear.top
        let bottom = contentOffset.y + bounds.height - clear.bottom
        var offset = contentOffset
        if center.y + reach > bottom {
            offset.y += center.y + reach - bottom
        } else if center.y - reach < top {
            offset.y -= top - (center.y - reach)
        }
        let lowest = -contentInset.top
        let highest = max(lowest, contentSize.height + contentInset.bottom - bounds.height)
        offset.y = min(max(offset.y, lowest), highest)
        contentOffset = offset
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }

    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        center()
        paintChecker()
        fitCanvas()
        onZoom(zoomScale > fitted + 0.001)
    }

    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        (recognizer === drawing && other === pinchGestureRecognizer) || (recognizer is QuickTap && taps.contains(other))
    }

    /// Where the finger landed, until it moves far enough to draw: a second finger before then
    /// only zooms.
    private var landed: CGPoint?
    private static let drawingSlop: CGFloat = 8

    @objc private func drew(_ recognizer: OneFinger) {
        guard let canvas else { return }
        let at = recognizer.location(in: picture)
        let pixel = { (point: CGPoint) in canvas.pixel(canvas.convert(point, from: self.picture)) }
        let session = canvas.session
        switch recognizer.state {
        case .began:
            landed = at
        case .changed:
            if let start = landed {
                guard hypot(at.x - start.x, at.y - start.y) * zoomScale > Self.drawingSlop else { return }
                landed = nil
                session.down(at: pixel(start), slop: canvas.pixels(12, zoom: zoomScale))
            }
            session.drag(to: pixel(at))
        case .ended:
            if let start = landed { session.down(at: pixel(start), slop: canvas.pixels(12, zoom: zoomScale)) }
            landed = nil
            session.up(at: pixel(at))
        case .cancelled:
            if landed == nil { session.cancel() }
            landed = nil
        default: break
        }
    }

    @objc private func doubleTapped(_ recognizer: UITapGestureRecognizer) {
        guard abs(zoomScale - fitted) < 0.001 else { return setZoomScale(fitted, animated: true) }
        let point = recognizer.location(in: picture)
        let scale = min(maximumZoomScale, max(fitted * 2.5, 1))
        let size = CGSize(width: bounds.width / scale, height: bounds.height / scale)
        zoom(to: CGRect(x: point.x - size.width / 2, y: point.y - size.height / 2, width: size.width, height: size.height), animated: true)
    }

}

/// A tap, told 0.16 s after the finger lifts unless another lands to make it a double tap: as
/// Telegram's gallery does, rather than waiting out UIKit's double tap.
final class QuickTap: UITapGestureRecognizer {
    private static let wait = 0.16
    private let tapped: () -> Void
    private var pending: DispatchWorkItem?
    /// The finger landed while a tap waited: this is a double tap's second.
    private var second = false

    init(tapped: @escaping () -> Void) {
        self.tapped = tapped
        super.init(target: nil, action: nil)
        addTarget(self, action: #selector(lifted))
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if let pending {
            pending.cancel()
            self.pending = nil
            second = true
        }
        super.touchesBegan(touches, with: event)
    }

    override func reset() {
        super.reset()
        second = false
    }

    @objc private func lifted() {
        guard !second else { return }
        let tap = DispatchWorkItem { [weak self] in
            self?.pending = nil
            self?.tapped()
        }
        pending = tap
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.wait, execute: tap)
    }
}

/// One finger on the screen, from the moment it lands; a second one ends it, to pinch or pan.
final class OneFinger: UIGestureRecognizer {
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        guard state == .possible, touches.count == 1, event.allTouches?.count == 1 else {
            state = state == .possible ? .failed : .cancelled
            return
        }
        state = .began
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .changed
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .ended
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .cancelled
    }
}

private extension View {
    func tappable(_ tapped: @escaping () -> Void) -> some View {
        frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture(perform: tapped)
    }
}

/// The system's player with its controls and its full-screen button.
private struct PlayerView: UIViewControllerRepresentable {
    let player: AVPlayer

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let controller = AVPlayerViewController()
        controller.view.backgroundColor = .clear
        controller.player = player
        return controller
    }

    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) {
        guard controller.player !== player else { return }
        controller.player = player
    }
}
#endif
