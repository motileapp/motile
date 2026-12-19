import Foundation

/// An image or a video of the open thread, as its Media tab shows it.
struct GalleryMedia: Equatable, Identifiable {
    /// Its place as well: a message can show the same file twice.
    let id: String
    /// Its place among the thread's images and videos, the oldest first.
    let place: Int
    let media: String
    let shownIn: ShownIn
    let name: String
    let video: Bool
    /// The image that stands for a video until it plays.
    let poster: String?
    let pixels: CGSize?
    let at: Date

    init(json: JSON, place: Int) {
        self.place = place
        media = json.string("media")
        shownIn = ShownIn(item: json.string("item"), row: json.string("row"))
        id = "\(shownIn.row)/\(media)/\(place)"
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

/// A thread's images and videos as the core counts them: how many there are and how many of them
/// are videos, and those it has sent so far, by their place, the oldest first.
struct ThreadMedia: Equatable {
    /// The place the core is asked for to count them: past the last, so the newest.
    static let newest = Int(UInt32.max)

    var total = 0
    var videos = 0
    var known: [Int: GalleryMedia] = [:]

    mutating func take(total: Int, videos: Int, reset: Bool, media: [GalleryMedia]) {
        if reset { known = [:] }
        (self.total, self.videos) = (total, videos)
        for one in media where one.place < total {
            known[one.place] = one
        }
    }

    /// The place a cell of the Media tab shows: the newest in the first.
    func place(ofCell cell: Int) -> Int { total - 1 - cell }
}

extension AppStore {
    func takeThreadMedia(_ event: JSON) -> (() -> Void)? {
        let threadID = event.string("thread_id")
        guard ShownThreads.contains(threadID) else { return nil }
        let (total, videos, reset, start) = (event.int("total"), event.int("videos"), event.bool("reset"), event.int("start"))
        let media = event.objects("media").enumerated().map { GalleryMedia(json: $1, place: start + $0) }
        let viewed = Dictionary(media.map { ($0.place, $0.viewed) }, uniquingKeysWith: { one, _ in one })
        return { [weak self] in
            guard let self, ShownThreads.contains(threadID) else { return }
            self.threadMedia[threadID, default: ThreadMedia()].take(total: total, videos: videos, reset: reset, media: media)
            self.viewerTake(viewed, count: total, reset: reset, of: threadID)
        }
    }

    /// Has the core count the thread's images and videos and send the newest, for its Media tab.
    func countMedia(_ threadID: String) {
        core.send("media_around", ["thread_id": threadID, "at": ["at": "index", "index": ThreadMedia.newest]]) { [weak self] result in
            guard let self, ShownThreads.contains(threadID) else { return }
            var media = self.threadMedia[threadID] ?? ThreadMedia()
            if case .success(let reply) = result { (media.total, media.videos) = (reply.int("total"), reply.int("videos")) }
            guard media != self.threadMedia[threadID] else { return }
            self.threadMedia[threadID] = media
        }
    }

    /// Has the core fetch the thread's images and videos around the place shown, unless it has them.
    func wantMedia(_ threadID: String, at place: Int) {
        core.send("want_media", ["thread_id": threadID, "index": place])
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
