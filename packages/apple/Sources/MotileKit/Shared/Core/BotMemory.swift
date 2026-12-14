import Foundation

/// A bot's Memory tab as it was left: its files, the file open with its draft, the history and the
/// version open. The store keeps one per bot, so the tab shows it at once when it comes back while
/// it is read again.
@Observable
final class BotMemory {
    struct OpenedFile {
        let file: MemoryFile
        var text: Loaded<String> = .loading
        var blocks: [PullRequestText] = []
        /// Of a journal's month, how many of its latest entries were read, and how many earlier ones weren't.
        var entries: Int?
        var earlier = 0
        /// The entries asked for since, while they are read.
        var asking: Int?
        var readingEarlier: Bool { asking != nil }

        init(file: MemoryFile) {
            self.file = file
            entries = file.kind == .journal ? MemoryFile.journalPage : nil
        }
    }

    @ObservationIgnored private weak var store: AppStore?
    @ObservationIgnored var bot: BotInfo
    var files: Loaded<[MemoryFile]> = .loading
    /// The file shown in place of the list, with its text once read.
    var file: OpenedFile?
    var draft: String?
    /// The text the draft was begun from, which a save is refused without.
    @ObservationIgnored private var base: String?
    var saving = false
    /// The versions, while they are shown: of the open file, or of every file.
    var history: Loaded<[MemoryVersion]>?
    /// The version shown, with its text once read.
    var opened: (version: MemoryVersion, text: Loaded<[PullRequestText]>)?
    var restoring = false
    /// Each read, save and change of what is shown counts one, so that an answer to one before it is dropped.
    @ObservationIgnored private var reads = 0
    @ObservationIgnored private var listings = 0
    @ObservationIgnored private var histories = 0
    @ObservationIgnored private var edits = 0

    init(bot: BotInfo, store: AppStore) {
        self.bot = bot
        self.store = store
    }

    func loadFiles() {
        guard let store else { return }
        listings += 1
        let listing = listings
        store.memoryFiles(bot) { [weak self] result in
            guard let self, listing == listings else { return }
            switch result {
            case .success(let read): files = .ready(read)
            case .failure(let error) where files.value == nil: files = .failed(error.localizedDescription)
            case .failure: break
            }
        }
    }

    /// Reads again what is shown, keeping it until the new comes: never a draft, and nothing under a version.
    func refresh() {
        guard opened == nil else { return }
        loadFiles()
        if history != nil { loadHistory() }
        if let file, draft == nil, history == nil { read(file.file, entries: file.asking ?? file.entries) }
    }

    func open(_ file: MemoryFile) {
        reads += 1
        draft = nil
        self.file = OpenedFile(file: file)
        read(file, entries: self.file?.entries)
    }

    /// Opens the file a memory link names, in place of the open one.
    func open(path: String) {
        open(files.value?.first { $0.path == path } ?? MemoryFile(path: path))
    }

    func close() {
        reads += 1
        file = nil
        draft = nil
        loadFiles()
    }

    func edit() {
        guard let text = file?.text.value else { return }
        edits += 1
        base = text
        draft = text
    }

    func cancelEdit() {
        edits += 1
        draft = nil
        base = nil
        refresh()
    }

    func readEarlier() {
        guard let file else { return }
        read(file.file, entries: (file.entries ?? 0) + MemoryFile.journalPage)
    }

    /// Reads the file, of a journal's month its latest `entries`, showing what it showed until it is read.
    private func read(_ file: MemoryFile, entries: Int?, done: @escaping () -> Void = {}) {
        guard let store else { return }
        reads += 1
        let reading = reads
        let asking = entries != self.file?.entries ? entries : nil
        self.file?.asking = asking
        store.readMemory(bot, file.path, entries: entries) { [weak self] result in
            guard let self, reading == reads else { return }
            switch result {
            case .success(let read): show(read.text, of: file, entries: entries, earlier: read.earlier, reading: reading, done: done)
            case .failure(let error):
                self.file?.asking = nil
                if self.file?.text.value == nil { self.file?.text = .failed(error.localizedDescription) }
                done()
            }
        }
    }

    private func show(_ text: String, of file: MemoryFile, entries: Int?, earlier: Int, reading: Int, done: @escaping () -> Void = {}) {
        guard let store else { return }
        store.core.send("markdown", ["text": text, "memory": true], read: { PullRequestText.blocks($0.objects("blocks")) }) { [weak self] result in
            defer { done() }
            guard let self, reading == reads else { return }
            if case .success(let read) = result { self.file?.blocks = read }
            self.file?.text = .ready(text)
            self.file?.entries = entries
            self.file?.earlier = earlier
            self.file?.asking = nil
        }
    }

    /// Saves the draft unless the file changed meanwhile; then what it has now is read, and saving again replaces it.
    func save(_ text: String, to file: MemoryFile) {
        guard let store else { return }
        saving = true
        let editing = edits
        reads += 1
        let reading = reads
        store.writeMemory(bot, file.path, text: text, base: base) { [weak self] saved in
            guard let self else { return }
            guard editing == edits else { return saving = false }
            guard saved else { return reread(file) }
            saving = false
            draft = nil
            base = nil
            show(text, of: file, entries: nil, earlier: 0, reading: reading)
        }
    }

    private func reread(_ file: MemoryFile) {
        guard let store else { return }
        let editing = edits
        store.readMemory(bot, file.path) { [weak self] result in
            guard let self else { return }
            saving = false
            guard case .success(let read) = result, editing == edits, self.file?.file.path == file.path else { return }
            base = read.text
            reads += 1
            show(read.text, of: file, entries: nil, earlier: 0, reading: reads)
        }
    }

    func openHistory() {
        history = .loading
        loadHistory()
    }

    func closeHistory() {
        history = nil
        refresh()
    }

    private func loadHistory() {
        guard let store else { return }
        histories += 1
        let listing = histories
        store.memoryHistory(bot) { [weak self] result in
            guard let self, history != nil, listing == histories else { return }
            switch result {
            case .success(let versions): history = .ready(versions)
            case .failure(let error) where history?.value == nil: history = .failed(error.localizedDescription)
            case .failure: break
            }
        }
    }

    func open(_ version: MemoryVersion) {
        guard !version.deleted, let store else { return }
        opened = (version, .loading)
        store.readMemoryVersion(bot, version) { [weak self] result in
            guard let self, opened?.version == version else { return }
            switch result {
            case .success(let text):
                store.core.send("markdown", ["text": text], read: { PullRequestText.blocks($0.objects("blocks")) }) { [weak self] read in
                    guard let self, opened?.version == version else { return }
                    switch read {
                    case .success(let blocks): opened = (version, .ready(blocks))
                    case .failure(let error): opened = (version, .failed(error.localizedDescription))
                    }
                }
            case .failure(let error):
                opened = (version, .failed(error.localizedDescription))
            }
        }
    }

    func closeVersion() {
        opened = nil
        refresh()
    }

    func restore(_ version: MemoryVersion) {
        guard let store else { return }
        restoring = true
        store.restoreMemoryVersion(bot, version) { [weak self] restored in
            guard let self else { return }
            restoring = false
            guard restored else { return }
            // What was shown is no longer there: it is read again before it can be edited.
            opened = nil
            history = nil
            if let file, file.file.path == version.path {
                self.file?.text = .loading
                read(file.file, entries: file.entries)
            } else {
                file = nil
            }
            loadFiles()
        }
    }
}

extension AppStore {
    /// The bot's Memory tab as it was left, made the first time it shows.
    func memory(of bot: BotInfo) -> BotMemory {
        if let memory = memories[bot.id] {
            memory.bot = bot
            return memory
        }
        let memory = BotMemory(bot: bot, store: self)
        memories[bot.id] = memory
        return memory
    }
}
