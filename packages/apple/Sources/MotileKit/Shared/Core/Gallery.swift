import Foundation

/// An image or a video of the open thread, as its Media tab shows it.
struct GalleryMedia: Equatable, Identifiable {
    let id: String
    let media: String
    let shownIn: ShownIn
    let name: String
    let video: Bool
    /// The image that stands for a video until it plays.
    let poster: String?
    let pixels: CGSize?
    let at: Date

    init(json: JSON) {
        id = json.string("id")
        media = json.string("media")
        shownIn = ShownIn(item: json.string("item"), row: json.string("row"))
        name = json.string("name")
        video = json.bool("video")
        poster = json.optionalString("poster")
        let (width, height) = (json.double("width"), json.double("height"))
        pixels = width > 0 && height > 0 ? CGSize(width: width, height: height) : nil
        at = Date(timeIntervalSince1970: json.double("at"))
    }

    /// The image its square shows: the image itself, or a video's poster.
    var picture: String? { video ? poster : media }

    var viewed: ViewedMedia {
        ViewedMedia(name: name, video: video, source: .media(media), pixels: pixels, shownIn: shownIn)
    }
}

/// A thread's images and videos as far as the core has loaded them, the oldest first, and how many
/// the thread has on either side of those.
struct ThreadMedia: Equatable {
    /// The core's lists: the Media tab's, from the newest back, and the viewer's, around the one it shows.
    enum List: String { case tab, viewer }

    private(set) var items: [GalleryMedia] = []
    private(set) var older = 0
    private(set) var newer = 0
    /// How many of all of them are videos.
    private(set) var videos = 0

    var count: Int { older + items.count + newer }

    /// What the core sent of a list: all of it, or what goes on it at one side.
    struct Change {
        enum Placed: String { case all, older, newer }

        let placed: Placed
        let media: [GalleryMedia]
        let older: Int
        let newer: Int
        let videos: Int
    }

    mutating func take(_ change: Change) {
        switch change.placed {
        case .all: items = change.media
        case .older: items.insert(contentsOf: change.media, at: 0)
        case .newer: items += change.media
        }
        (older, newer, videos) = (change.older, change.newer, change.videos)
    }

    /// The list with the change made to it. One that only goes on a list that isn't here is dropped.
    static func taking(_ change: Change, to media: ThreadMedia?) -> ThreadMedia? {
        guard media != nil || change.placed == .all else { return nil }
        var media = media ?? ThreadMedia()
        media.take(change)
        return media
    }
}

extension ThreadMedia.Change {
    init(json: JSON) {
        placed = Placed(rawValue: json.string("placed")) ?? .all
        media = json.objects("media").map(GalleryMedia.init(json:))
        (older, newer, videos) = (json.int("older"), json.int("newer"), json.int("videos"))
    }
}

/// Where the squares of the Media tab are, the newest first, and which of them there are to draw
/// and to load for the place it is scrolled to.
struct MediaGridLayout: Equatable {
    /// How narrow a square gets before a column goes.
    private static let smallestSide: CGFloat = 128
    private static let fewestColumns = 3

    let columns: Int
    let side: CGFloat
    /// How many rows are in sight at once.
    let screen: Int

    init(size: CGSize) {
        columns = max(Self.fewestColumns, Int(size.width / Self.smallestSide))
        side = max(size.width / CGFloat(columns), 1)
        screen = max(Int((size.height / side).rounded(.up)), 1)
    }

    func rows(_ count: Int) -> Int { (count + columns - 1) / columns }

    /// The squares drawn: those in sight, a screen before them and two after, so that they are ready.
    func drawn(from row: Int, of count: Int) -> Range<Int> {
        let first = min(max(row - screen, 0) * columns, count)
        return first..<max(first, min((row + 3 * screen + 1) * columns, count))
    }

    /// How many to have loaded: at first three screens, then two more whenever fewer than two are left.
    func wanted(from row: Int) -> Int {
        let page = 2 * screen
        let pages = (max(row, 0) + page - 1) / page
        return (3 * screen + pages * page) * columns
    }

    func place(of index: Int) -> CGPoint {
        CGPoint(x: CGFloat(index % columns) * side, y: CGFloat(index / columns) * side)
    }
}

/// The row Show in Chat is looking for.
struct Finding: Equatable {
    static let showAfter: TimeInterval = 0.15
    /// So that it doesn't flash when the row comes just after it shows.
    static let shownAtLeast: TimeInterval = 0.15
    static let giveUpAfter: TimeInterval = 15
    let threadID: String
    let rowID: String
    var shownAt: Date?
    var shown: Bool { shownAt != nil }
}

extension AppStore {
    /// What changed of a thread's images and videos, for the Media tab or the viewer.
    func takeThreadMedia(_ event: JSON) -> (() -> Void)? {
        let threadID = event.string("thread_id")
        guard ShownThreads.contains(threadID), let list = ThreadMedia.List(rawValue: event.string("list")) else { return nil }
        let change = ThreadMedia.Change(json: event)
        return { [weak self] in
            guard let self, ShownThreads.contains(threadID) else { return }
            switch list {
            case .tab: self.threadMedia[threadID] = ThreadMedia.taking(change, to: self.threadMedia[threadID])
            case .viewer: self.viewerMedia = ThreadMedia.taking(change, to: self.viewerMedia)
            }
            self.viewerTake(list == .tab ? self.threadMedia[threadID] : self.viewerMedia, from: list, of: threadID)
        }
    }

    /// Has the core load at least the newest `count` of the thread's images and videos.
    func listMedia(_ threadID: String, count: Int) {
        core.send("list_media", ["thread_id": threadID, "count": count, "again": threadMedia[threadID] == nil])
    }

    /// Scrolls the open thread to where it shows the image or the video, and lights its edge.
    func showInChat(_ media: ViewedMedia) {
        guard let threadID = transcript.threadID, let shownIn = media.shownIn else { return }
        uncoverThread()
        let looking = Finding(threadID: threadID, rowID: shownIn.row)
        finding = looking
        DispatchQueue.main.asyncAfter(deadline: .now() + Finding.showAfter) { [weak self] in
            guard let self, self.finding == looking else { return }
            self.finding?.shownAt = Date()
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Finding.giveUpAfter) { [weak self] in
            guard let self, self.finding?.rowID == looking.rowID else { return }
            self.finding = nil
        }
        var fields = ["thread_id": threadID, "item_id": shownIn.item, "row_id": shownIn.row]
        if case .media(let id) = media.source { fields["media"] = id }
        core.send("reveal_row", fields)
    }

    /// The transcript brought the row into sight.
    func revealed(rowID: String) {
        guard let looking = finding, looking.rowID == rowID else { return }
        let left = looking.shownAt.map { Finding.shownAtLeast + $0.timeIntervalSinceNow } ?? 0
        guard left > 0 else {
            finding = nil
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + left) { [weak self] in
            guard let self, self.finding == looking else { return }
            self.finding = nil
        }
    }

    /// Whether the open thread shows that Show in Chat is still looking.
    var showsFinding: Bool {
        guard let finding, finding.shown else { return false }
        return finding.threadID == transcript.threadID
    }

    /// Takes the viewer and the panel away from over the thread.
    func uncoverThread() {
        if viewing != nil { closeViewer() }
        if rightPanel.isMaximized { rightPanel.toggleMaximized() }
        if rightPanel.coversThread, rightPanel.isOpen { rightPanel.isOpen = false }
    }

    /// Puts the image or the video in the composer, under its name.
    func addToMessage(_ media: String, name: String) {
        fetchMedia(media) { [weak self] fetched in
            guard let self, case .success(let file) = fetched else { return }
            DispatchQueue.global(qos: .userInitiated).async {
                let copy = Self.attachableCopy(of: file, name: name)
                DispatchQueue.main.async {
                    self.uncoverThread()
                    self.attach([copy])
                }
            }
        }
    }

    /// A copy of the file under its name, in a folder of its own, so that two of the same name
    /// are both attached.
    private static func attachableCopy(of file: URL, name: String) -> URL {
        let folder = FileManager.default.temporaryDirectory
            .appending(path: "motile-attachments/gallery/\(UUID().uuidString)", directoryHint: .isDirectory)
        let copy = folder.appending(path: name.isEmpty ? file.lastPathComponent : name)
        guard (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil,
            (try? FileManager.default.copyItem(at: file, to: copy)) != nil
        else { return file }
        return copy
    }
}
