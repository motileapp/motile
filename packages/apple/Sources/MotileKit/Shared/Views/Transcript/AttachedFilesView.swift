import Foundation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The files attached to a message, in its bubble: the images and videos as tiles that open in
/// the viewer, and the others under them as the cards an agent's files are, side by side where
/// they fit. The tiles and the cards are all one size, so the row knows its height before any
/// picture is on this device.
final class AttachedFilesView: FlippedView {
    private static let tile = CGSize(width: 96, height: 96)
    private static let gap: CGFloat = 6

    private weak var owner: RowOwner?
    private var files: [AttachedFile] = []
    /// The row they are in, by which the viewer finds them among the thread's images and videos.
    private var shownIn: ShownIn?
    private var tiles: [TileView] = []
    private var cards: [FileCard] = []
    /// What each is: a box in a sent message's bubble, or one on the page under a queued one's outline.
    private let surface: Surface
    private var connectionWatch: NSObjectProtocol?

    init(surface: Surface) {
        self.surface = surface
        super.init(frame: .zero)
        connectionWatch = NotificationCenter.default.addObserver(forName: .serverConnected, object: nil, queue: .main) { [weak self] _ in
            self?.tiles.forEach { $0.retryFailed() }
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        if let connectionWatch { NotificationCenter.default.removeObserver(connectionWatch) }
    }

    /// What the files add to the height of a row that is `width` wide, to place rows nobody has
    /// scrolled to yet.
    static func height(_ files: [AttachedFile], width: CGFloat) -> CGFloat {
        let height = size(files, width: BubbleFit.widest(width) - BubbleFit.padding * 2).height
        return height > 0 ? height + 8 : 0
    }

    static func size(_ files: [AttachedFile], width: CGFloat) -> CGSize {
        let pictured = files.filter(\.pictured).count
        let named = files.filter { !$0.pictured }
        let perRow = max(1, Int((width + gap) / (tile.width + gap)))
        let rows = (pictured + perRow - 1) / perRow
        let columns = min(pictured, perRow)
        let tilesWidth = CGFloat(columns) * (tile.width + gap) - (columns > 0 ? gap : 0)
        let tilesHeight = CGFloat(rows) * (tile.height + gap) - (rows > 0 ? gap : 0)
        let grid = cardGrid(named.count, width: width)
        let cardRows = (named.count + grid.columns - 1) / grid.columns
        let namesWidth = named.isEmpty ? 0 : CGFloat(grid.columns) * (grid.width + gap) - gap
        let namesHeight = named.isEmpty ? 0 : CGFloat(cardRows) * (FileCard.height + gap) - gap
        let between: CGFloat = rows > 0 && !named.isEmpty ? gap : 0
        return CGSize(width: max(tilesWidth, namesWidth), height: tilesHeight + between + namesHeight)
    }

    /// As many cards to a line as fit at their narrowest, each as wide as its share up to the widest.
    private static func cardGrid(_ count: Int, width: CGFloat) -> (columns: Int, width: CGFloat) {
        let fit = Int((width + gap) / (FileCard.narrowest + gap))
        let columns = max(1, min(count, fit))
        let share = ((width - gap * CGFloat(columns - 1)) / CGFloat(columns)).rounded(.down)
        return (columns, min(share, FileCard.widest))
    }

    func show(_ files: [AttachedFile], owner: RowOwner?, shownIn: ShownIn? = nil) {
        self.owner = owner
        guard files != self.files || shownIn != self.shownIn else { return }
        self.files = files
        self.shownIn = shownIn
        let pictured = files.filter(\.pictured)
        while tiles.count > pictured.count { tiles.removeLast().removeFromSuperview() }
        while tiles.count < pictured.count {
            let tile = TileView(surface: surface)
            tiles.append(tile)
            addSubview(tile)
        }
        for (index, file) in pictured.enumerated() {
            tiles[index].show(file, owner: owner, shownIn: shownIn) { [weak self] in self?.open(index) }
        }
        let named = files.filter { !$0.pictured }
        while cards.count > named.count { cards.removeLast().removeFromSuperview() }
        while cards.count < named.count {
            let card = FileCard(surface: surface)
            cards.append(card)
            addSubview(card)
        }
        for (card, file) in zip(cards, named) {
            let download = file.download
            card.show(download ?? SentFile(id: "", bytes: file.size, alt: "", name: file.name), owner: owner, kept: download != nil)
        }
    }

    /// Rings the tiles of the image or the video once their pictures are there, and then says it lit.
    func light(media id: String, then lit: @escaping () -> Void) {
        let pictured = zip(tiles, files.filter(\.pictured))
        for (tile, file) in pictured where file.media != id { tile.forgetLighting() }
        let lighting = pictured.filter { $0.1.media == id }.map(\.0)
        guard !lighting.isEmpty else { return lit() }
        for (index, tile) in lighting.enumerated() {
            tile.lightEdge(then: index == 0 ? lit : {})
        }
    }

    /// Another image or video is lit instead: none of the tiles rings for this one anymore.
    func forgetLighting() { tiles.forEach { $0.forgetLighting() } }

    /// Opens the file a mark of the message points at, as a press on its tile or its card does.
    func open(_ link: AttachmentLink) {
        guard files.indices.contains(link.index) else { return }
        let before = files[..<link.index].filter(\.pictured).count
        guard !files[link.index].pictured else { return open(before) }
        cards[link.index - before].open()
    }

    private func open(_ index: Int) {
        let viewed = files.filter(\.pictured).compactMap { $0.viewed(shownIn: shownIn) }
        owner?.view(viewed, at: index)
    }

    func layout(width: CGFloat) {
        let perRow = max(1, Int((width + Self.gap) / (Self.tile.width + Self.gap)))
        for (index, tile) in tiles.enumerated() {
            let origin = CGPoint(
                x: CGFloat(index % perRow) * (Self.tile.width + Self.gap),
                y: CGFloat(index / perRow) * (Self.tile.height + Self.gap)
            )
            tile.frame = CGRect(origin: origin, size: Self.tile)
        }
        let top = tiles.last.map { $0.frame.maxY + Self.gap } ?? 0
        let grid = Self.cardGrid(cards.count, width: width)
        for (index, card) in cards.enumerated() {
            let origin = CGPoint(
                x: CGFloat(index % grid.columns) * (grid.width + Self.gap),
                y: top + CGFloat(index / grid.columns) * (FileCard.height + Self.gap)
            )
            card.frame = CGRect(origin: origin, size: CGSize(width: grid.width, height: FileCard.height))
        }
    }

    /// One image or video: all of its picture, fitted in the tile, with a play sign on a video.
    private final class TileView: FlippedView {
        private let picture = PictureView()
        private let spinner = SpinnerView(size: ControlSize.large.symbol)
        private var playButton: OverlayButton!
        private var retryButton: OverlayButton!
        private weak var owner: RowOwner?
        private var shown: AttachedFile?
        private let surface: Surface

        private enum State: Equatable {
            /// Its picture is on its way, which a ring waits for.
            case loading
            case shown
            case failed(String)
        }

        private var state = State.shown { didSet { showState() } }

        init(surface: Surface) {
            self.surface = surface
            super.init(frame: .zero)
            picture.backdrop = surface.platform
            picture.edge = surface.platformBorder
            addSubview(picture)
            playButton = OverlayButton(.play, size: .regular, tooltip: "Play") { [weak self] in self?.onPress?(.zero) }
            addSubview(playButton)
            addSubview(spinner)
            retryButton = OverlayButton(.rotateCw, size: .regular, tooltip: "Try Again") { [weak self] in self?.load() }
            addSubview(retryButton)
            showState()
            onHover = { [weak self] point in self?.picture.lit = point != nil }
        }

        required init?(coder: NSCoder) { fatalError("not used") }

        func show(_ file: AttachedFile, owner: RowOwner?, shownIn: ShownIn?, onClick: @escaping () -> Void) {
            onPress = { [weak self] _ in
                guard let self else { return }
                MediaSources.press(self.picture)
                onClick()
            }
            menuActions = { [weak self, weak owner] in
                guard let self, let id = file.media else { return [] }
                return MediaFiles.actions(video: file.video, name: file.name, from: self) { done in
                    owner?.media(id: id) { url in
                        guard let url else { return }
                        done(url)
                    }
                }
            }
            self.owner = owner
            describe(file.name)
            MediaSources.mark(picture, as: file.viewed(shownIn: shownIn))
            playButton.isHidden = !file.video
            guard file != shown || picture.picture == nil else { return }
            if file != shown { picture.unlightEdge() }
            shown = file
            load()
        }

        func retryFailed() {
            guard case .failed = state else { return }
            load()
        }

        private func load() {
            guard let file = shown, let id = file.picture else {
                picture.picture = nil
                state = .shown
                return
            }
            let key = "tile:\(id)"
            show(Pictures.cached(key), key: key)
            guard picture.picture == nil, let owner else {
                state = .shown
                return
            }
            let maxPixels = AttachedFilesView.tile.width * 2 * Platform.pixelsPerPoint
            state = .loading
            owner.fetchFile(id: id) { [weak self] fetched in
                switch fetched {
                case .success(let url):
                    Pictures.decode(url, id: key, of: id, maxPixels: maxPixels) { image in
                        guard let self, self.shown == file else { return }
                        self.show(image, key: key)
                        self.state = image == nil ? .failed("This image couldn't be shown.") : .shown
                    }
                case .failure(let error):
                    guard let self, self.shown == file else { return }
                    self.state = .failed(FileRowView.firstSentence(of: error.localizedDescription))
                }
            }
        }

        /// A video has its play button in place of the spinner and the one to try again.
        private func showState() {
            let video = !playButton.isHidden
            var failure: String?
            if case .failed(let why) = state { failure = why }
            spinner.isHidden = state != .loading || video
            retryButton.isHidden = failure == nil || video || owner?.fetchesAgain == false
            tip = video ? shown?.name : failure ?? shown?.name
            if state != .loading { picture.pictureWontCome() }
        }

        func lightEdge(then lit: @escaping () -> Void) {
            picture.lightEdge(coming: state == .loading, then: lit)
        }

        func forgetLighting() { picture.forgetLighting() }

        /// Shows the picture, on the checkerboard when it has parts that are seen through.
        private func show(_ image: CGImage?, key: String) {
            picture.picture = image
            picture.tile = Pictures.isSeenThrough(key) ? Pictures.checker(behind: key).pattern() : surface.platform
        }

        override func layoutNow() {
            picture.frame = bounds
            let centred = { [bounds] (side: CGFloat) in
                CGRect(x: (bounds.midX - side / 2).rounded(), y: (bounds.midY - side / 2).rounded(), width: side, height: side)
            }
            playButton.frame = centred(playButton.size.height)
            retryButton.frame = centred(retryButton.size.height)
            spinner.frame = centred(ControlSize.large.symbolSide)
        }

        override func takesPress(at point: CGPoint) -> Bool {
            let buttons = [playButton!, retryButton!].filter { !$0.isHidden }
            return bounds.contains(point) && !buttons.contains { $0.frame.contains(point) }
        }
    }
}

extension AttachedFile {
    func viewed(shownIn: ShownIn?) -> ViewedMedia? {
        media.map { ViewedMedia(name: name, video: video, source: .media($0), shownIn: shownIn) }
    }
}
