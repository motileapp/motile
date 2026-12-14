import SwiftUI

/// A bot's memory as its files: `MEMORY.md`, its topics and its journal's months. A file opens as
/// it reads, and is edited in place; and the versions its server keeps can each be restored.
struct BotMemorySurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var files: Loaded<[MemoryFile]> = .loading
    @State private var asked = 0
    /// The file shown in place of the list, with its text once read.
    @State private var file: OpenedFile?
    @State private var draft: String?
    /// The text the draft was begun from, which a save is refused without.
    @State private var base: String?
    @State private var saving = false
    /// The versions, while they are shown: of the open file, or of every file.
    @State private var history: Loaded<[MemoryVersion]>?
    /// The version shown, with its text once read.
    @State private var opened: (version: MemoryVersion, text: Loaded<[PullRequestText]>)?
    @State private var restoring = false
    /// Each read, save and change of what is shown counts one, so that an answer to one before it is dropped.
    @State private var reads = 0
    @State private var listings = 0
    @State private var histories = 0
    @State private var edits = 0

    private struct OpenedFile {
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

    var body: some View {
        VStack(spacing: 0) {
            if let opened {
                PanelBar(leadsWithButton: true) { versionBar(opened.version) }
                versionContent(opened.text)
            } else if let history {
                PanelBar(leadsWithButton: true) { historyBar }
                historyContent(history)
            } else if let file {
                PanelBar(leadsWithButton: true) { fileBar(file.file) }
                if let draft {
                    TextArea(placeholder(file.file), text: Binding(get: { draft }, set: { self.draft = $0 }), fills: true)
                        .disabled(saving)
                        .padding(12)
                } else {
                    fileContent(file)
                }
            } else {
                PanelBar { listBar }
                listContent
            }
        }
        .task(id: asked) { loadFiles() }
        .onChange(of: bot.memoryChangedAt) { refresh() }
    }

    // The list

    @ViewBuilder private var listBar: some View {
        Text(filesCount)
            .font(.ui(.xs, weight: .medium))
            .foregroundStyle(Color.themeMutedForeground)
        Spacer(minLength: 4)
        HStack(spacing: 0) {
            ActionButton(icon: .rotateCcwClock, help: "The memory's history", margin: .beside(trailing: panelBarGap)) { openHistory() }
            ActionButton(icon: .rotateCw, help: "Read the memory again") { asked += 1 }
        }
    }

    private var filesCount: String {
        guard let count = files.value?.count else { return "Memory" }
        return count == 1 ? "1 file" : "\(count) files"
    }

    @ViewBuilder private var listContent: some View {
        switch files {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let files):
            let topics = files.filter { $0.kind == .topic }
            let months = files.filter { $0.kind == .journal }
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(files.filter { $0.kind == .index }) { file in
                        MemoryFileRow(file: file, empty: "\(bot.name) remembers nothing yet.") { open(file) }
                    }
                    if !topics.isEmpty {
                        MemorySectionHeader(title: "Topics", count: topics.count)
                        ForEach(topics) { file in
                            MemoryFileRow(file: file) { open(file) }
                        }
                    }
                    if !months.isEmpty {
                        MemorySectionHeader(title: "Journal", count: months.count)
                        ForEach(months) { file in
                            MemoryFileRow(file: file) { open(file) }
                        }
                    }
                }
                .padding(6)
                .padding(.bottom, panelEndRoom - 6)
            }
        }
    }

    // A file

    @ViewBuilder private func fileBar(_ file: MemoryFile) -> some View {
        ActionButton(icon: .arrowLeft, help: "Back to the memory") { close() }
            .disabled(draft != nil)
        Text(file.name)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            .truncationMode(.middle)
        Spacer(minLength: 4)
        if let draft {
            HStack(spacing: 0) {
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: panelBarGap)) { cancelEdit() }
                    .disabled(saving)
                ActionButton("Save", variant: .primary, pending: saving) { save(draft, to: file) }
                    .disabled(draft == self.file?.text.value)
            }
        } else {
            if file.kind != .journal {
                HStack(spacing: 0) {
                    ActionButton(icon: .rotateCcwClock, help: "This file's history", margin: .beside(trailing: panelBarGap)) { openHistory() }
                    ActionButton(icon: .pencil, help: "Edit it") { edit() }
                        .disabled(self.file?.text.value == nil)
                }
            }
        }
    }

    @ViewBuilder private func fileContent(_ file: OpenedFile) -> some View {
        switch file.text {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let text) where text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty:
            PanelMessage(text: file.file.kind == .index
                ? "\(bot.name) remembers nothing yet. Tell it to remember something, or edit its memory."
                : "This file is empty.")
        case .ready:
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    if file.earlier > 0 {
                        ActionButton(MemoryFile.showEarlier(file.earlier), size: .small, pending: file.readingEarlier, fills: true) {
                            read(file.file, entries: (file.entries ?? 0) + MemoryFile.journalPage)
                        }
                    }
                    PullRequestTextView(blocks: file.blocks)
                        .textSelection(.enabled)
                        .environment(\.opensLink) { url in
                            guard let path = MemoryFile.path(of: url) else { return false }
                            open(files.value?.first { $0.path == path } ?? MemoryFile(path: path))
                            return true
                        }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                .padding(.bottom, panelEndRoom - 14)
            }
        }
    }

    private func placeholder(_ file: MemoryFile) -> String {
        file.kind == .index ? "What \(bot.name) remembers" : "What \(bot.name) keeps in \(file.name)"
    }

    // The history

    @ViewBuilder private var historyBar: some View {
        ActionButton(icon: .arrowLeft, help: file == nil ? "Back to the memory" : "Back to the file") { history = nil; refresh() }
        HStack(spacing: 6) {
            Text("History")
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            if let file {
                Text(file.file.name)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        Spacer(minLength: 4)
    }

    @ViewBuilder private func historyContent(_ history: Loaded<[MemoryVersion]>) -> some View {
        switch history {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let all):
            let versions = file.map { file in all.filter { $0.path == file.file.path } } ?? all
            if versions.isEmpty {
                PanelMessage(text: file == nil
                    ? "No versions are kept yet. One is kept each time \(bot.name)'s memory changes."
                    : "No versions of this file are kept yet. One is kept each time it changes.")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(versions) { version in
                            MemoryVersionRow(version: version, showsPath: file == nil) { open(version) }
                        }
                    }
                    .padding(6)
                    .padding(.bottom, panelEndRoom - 6)
                }
            }
        }
    }

    @ViewBuilder private func versionBar(_ version: MemoryVersion) -> some View {
        ActionButton(icon: .arrowLeft, help: "Back to the history") { opened = nil; refresh() }
            .disabled(restoring)
        Text(version.path)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            .truncationMode(.middle)
        Spacer(minLength: 4)
        ActionButton("Restore", variant: .primary, pending: restoring) { restore(version) }
            .disabled(opened?.text.value == nil)
    }

    @ViewBuilder private func versionContent(_ text: Loaded<[PullRequestText]>) -> some View {
        switch text {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let blocks) where blocks.isEmpty: PanelMessage(text: "This version is empty.")
        case .ready(let blocks):
            ScrollView {
                PullRequestTextView(blocks: blocks)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(14)
                    .padding(.bottom, panelEndRoom - 14)
            }
        }
    }

    // Reading and writing

    private func loadFiles() {
        listings += 1
        let listing = listings
        store.memoryFiles(bot) { result in
            guard listing == listings else { return }
            switch result {
            case .success(let read): files = .ready(read)
            case .failure(let error) where files.value == nil: files = .failed(error.localizedDescription)
            case .failure: break
            }
        }
    }

    /// Reads again what is shown once the memory changed: never a draft, and nothing under a version.
    private func refresh() {
        guard opened == nil else { return }
        loadFiles()
        if history != nil { loadHistory() }
        if let file, draft == nil, history == nil { read(file.file, entries: file.asking ?? file.entries) }
    }

    private func open(_ file: MemoryFile) {
        reads += 1
        draft = nil
        self.file = OpenedFile(file: file)
        read(file, entries: self.file?.entries)
    }

    private func close() {
        reads += 1
        file = nil
        draft = nil
        asked += 1
    }

    private func edit() {
        guard let text = file?.text.value else { return }
        edits += 1
        base = text
        draft = text
    }

    private func cancelEdit() {
        edits += 1
        draft = nil
        base = nil
        refresh()
    }

    /// Reads the file, of a journal's month its latest `entries`, showing what it showed until it is read.
    private func read(_ file: MemoryFile, entries: Int?, done: @escaping () -> Void = {}) {
        reads += 1
        let reading = reads
        self.file?.asking = entries != self.file?.entries ? entries : nil
        store.readMemory(bot, file.path, entries: entries) { result in
            guard reading == reads else { return }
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
        store.core.send("markdown", ["text": text, "memory": true], read: { PullRequestText.blocks($0.objects("blocks")) }) { result in
            defer { done() }
            guard reading == reads else { return }
            if case .success(let read) = result { self.file?.blocks = read }
            self.file?.text = .ready(text)
            self.file?.entries = entries
            self.file?.earlier = earlier
            self.file?.asking = nil
        }
    }

    /// Saves the draft unless the file changed meanwhile; then what it has now is read, and saving again replaces it.
    private func save(_ text: String, to file: MemoryFile) {
        saving = true
        let editing = edits
        reads += 1
        let reading = reads
        store.writeMemory(bot, file.path, text: text, base: base) { saved in
            guard editing == edits else { return saving = false }
            guard saved else { return reread(file) }
            saving = false
            draft = nil
            base = nil
            show(text, of: file, entries: nil, earlier: 0, reading: reading)
        }
    }

    private func reread(_ file: MemoryFile) {
        let editing = edits
        store.readMemory(bot, file.path) { result in
            saving = false
            guard case .success(let read) = result, editing == edits, self.file?.file.path == file.path else { return }
            base = read.text
            reads += 1
            show(read.text, of: file, entries: nil, earlier: 0, reading: reads)
        }
    }

    private func openHistory() {
        history = .loading
        loadHistory()
    }

    private func loadHistory() {
        histories += 1
        let listing = histories
        store.memoryHistory(bot) { result in
            guard history != nil, listing == histories else { return }
            switch result {
            case .success(let versions): history = .ready(versions)
            case .failure(let error) where history?.value == nil: history = .failed(error.localizedDescription)
            case .failure: break
            }
        }
    }

    private func open(_ version: MemoryVersion) {
        guard !version.deleted else { return }
        opened = (version, .loading)
        store.readMemoryVersion(bot, version) { result in
            guard opened?.version == version else { return }
            switch result {
            case .success(let text):
                store.core.send("markdown", ["text": text], read: { PullRequestText.blocks($0.objects("blocks")) }) { read in
                    guard opened?.version == version else { return }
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

    private func restore(_ version: MemoryVersion) {
        restoring = true
        store.restoreMemoryVersion(bot, version) { restored in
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
            asked += 1
        }
    }
}

/// One of the memory's files: its name, its first lines, and how long it is and who changed it.
private struct MemoryFileRow: View {
    let file: MemoryFile
    var empty: String?
    let action: () -> Void

    private var icon: Symbol {
        switch file.kind {
        case .index: .brain
        case .topic: .fileText
        case .journal: .calendar
        }
    }

    /// `MEMORY.md`'s first entries, a line each, or a topic's or a month's first line.
    private var lines: [String] {
        let lines = file.preview.split(separator: "\n").map(String.init)
        return file.kind == .index ? lines : Array(lines.prefix(1))
    }

    private static var iconSide: CGFloat { scaled(IconSize.md.rawValue) }
    private static let iconGap: CGFloat = 10
    /// Between the lines of `MEMORY.md`'s row, which lists entries rather than describing a file.
    private static var entryGap: CGFloat { scaled(6) }

    var body: some View {
        let gap = file.kind == .index ? Self.entryGap : 2
        Button(action: action) {
            VStack(alignment: .leading, spacing: gap) {
                HStack(spacing: Self.iconGap) {
                    Image(icon, size: .md)
                        .foregroundStyle(Color.themeForeground)
                        .frame(width: Self.iconSide)
                    Text(file.name)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                        .lineLimit(1)
                }
                VStack(alignment: .leading, spacing: gap) {
                    if file.preview.isEmpty, let empty {
                        Text(empty)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        Text(line)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(1)
                    }
                    Text(file.detail)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .lineLimit(1)
                }
                .padding(.leading, Self.iconSide + Self.iconGap)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .accessibilityLabel("\(file.name), \(file.detail)")
    }
}

/// Over the topics or the journal: what they are, and how many.
private struct MemorySectionHeader: View {
    let title: String
    let count: Int

    var body: some View {
        HStack(spacing: 8) {
            Text(title)
                .font(.ui(.xs, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
            Text("\(count)")
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedStrongerForeground)
            Spacer(minLength: 6)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.top, 16)
        .padding(.bottom, 2)
    }
}

/// A version of the memory: who changed it, when, which file and how much. A deletion can't be
/// opened.
private struct MemoryVersionRow: View {
    let version: MemoryVersion
    /// Says which file it is of, in the whole memory's history.
    let showsPath: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(version.by)
                        .font(.ui(.sm, weight: .medium))
                        .foregroundStyle(Color.themeForeground)
                    Spacer(minLength: 0)
                    if version.added > 0 || version.removed > 0 {
                        LineCounts(added: version.added, removed: version.removed)
                    }
                }
                Text(version.detail(showsPath: showsPath))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .disabled(version.deleted)
        .accessibilityLabel("\(version.by), \(version.detail(showsPath: showsPath)), +\(version.added) −\(version.removed)")
    }
}
