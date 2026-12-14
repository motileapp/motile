import SwiftUI

/// A bot's memory as its files: `MEMORY.md`, its topics and its journal's months. A file opens as
/// it reads, and is edited in place; and the versions its server keeps can each be restored.
struct BotMemorySurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo

    var body: some View {
        let memory = store.memory(of: bot)
        VStack(spacing: 0) {
            if let opened = memory.opened {
                PanelBar(leadsWithButton: true) { versionBar(opened.version, memory) }
                versionContent(opened.text)
            } else if let history = memory.history {
                PanelBar(leadsWithButton: true) { historyBar(memory) }
                historyContent(history, memory)
            } else if let file = memory.file {
                PanelBar(leadsWithButton: true) { fileBar(file.file, memory) }
                if let draft = memory.draft {
                    TextArea(placeholder(file.file), text: Binding(get: { draft }, set: { memory.draft = $0 }), fills: true)
                        .disabled(memory.saving)
                        .padding(12)
                } else {
                    fileContent(file, memory)
                }
            } else {
                PanelBar { listBar(memory) }
                listContent(memory)
            }
        }
        .task { memory.refresh() }
        .onChange(of: bot.memoryChangedAt) { memory.refresh() }
    }

    // The list

    @ViewBuilder private func listBar(_ memory: BotMemory) -> some View {
        Text(filesCount(memory.files))
            .font(.ui(.xs, weight: .medium))
            .foregroundStyle(Color.themeMutedForeground)
        Spacer(minLength: 4)
        HStack(spacing: 0) {
            ActionButton(icon: .rotateCcwClock, help: "The memory's history", margin: .beside(trailing: panelBarGap)) { memory.openHistory() }
            ActionButton(icon: .rotateCw, help: "Read the memory again") { memory.loadFiles() }
        }
    }

    private func filesCount(_ files: Loaded<[MemoryFile]>) -> String {
        guard let count = files.value?.count else { return "Memory" }
        return count == 1 ? "1 file" : "\(count) files"
    }

    @ViewBuilder private func listContent(_ memory: BotMemory) -> some View {
        switch memory.files {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let files):
            let topics = files.filter { $0.kind == .topic }
            let months = files.filter { $0.kind == .journal }
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(files.filter { $0.kind == .index }) { file in
                        MemoryFileRow(file: file, empty: "\(bot.name) remembers nothing yet.") { memory.open(file) }
                    }
                    if !topics.isEmpty {
                        MemorySectionHeader(title: "Topics", count: topics.count)
                        ForEach(topics) { file in
                            MemoryFileRow(file: file) { memory.open(file) }
                        }
                    }
                    if !months.isEmpty {
                        MemorySectionHeader(title: "Journal", count: months.count)
                        ForEach(months) { file in
                            MemoryFileRow(file: file) { memory.open(file) }
                        }
                    }
                }
                .padding(6)
                .padding(.bottom, panelEndRoom - 6)
            }
        }
    }

    // A file

    @ViewBuilder private func fileBar(_ file: MemoryFile, _ memory: BotMemory) -> some View {
        ActionButton(icon: .arrowLeft, help: "Back to the memory") { memory.close() }
            .disabled(memory.draft != nil)
        Text(file.name)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            .truncationMode(.middle)
        Spacer(minLength: 4)
        if let draft = memory.draft {
            HStack(spacing: 0) {
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: panelBarGap)) { memory.cancelEdit() }
                    .disabled(memory.saving)
                ActionButton("Save", variant: .primary, pending: memory.saving) { memory.save(draft, to: file) }
                    .disabled(draft == memory.file?.text.value)
            }
        } else {
            if file.kind != .journal {
                HStack(spacing: 0) {
                    ActionButton(icon: .rotateCcwClock, help: "This file's history", margin: .beside(trailing: panelBarGap)) { memory.openHistory() }
                    ActionButton(icon: .pencil, help: "Edit it") { memory.edit() }
                        .disabled(memory.file?.text.value == nil)
                }
            }
        }
    }

    @ViewBuilder private func fileContent(_ file: BotMemory.OpenedFile, _ memory: BotMemory) -> some View {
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
                            memory.readEarlier()
                        }
                    }
                    PullRequestTextView(blocks: file.blocks)
                        .textSelection(.enabled)
                        .environment(\.opensLink) { url in
                            guard let path = MemoryFile.path(of: url) else { return false }
                            memory.open(path: path)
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

    @ViewBuilder private func historyBar(_ memory: BotMemory) -> some View {
        ActionButton(icon: .arrowLeft, help: memory.file == nil ? "Back to the memory" : "Back to the file") { memory.closeHistory() }
        HStack(spacing: 6) {
            Text("History")
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            if let file = memory.file {
                Text(file.file.name)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        Spacer(minLength: 4)
    }

    @ViewBuilder private func historyContent(_ history: Loaded<[MemoryVersion]>, _ memory: BotMemory) -> some View {
        switch history {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let all):
            let versions = memory.file.map { file in all.filter { $0.path == file.file.path } } ?? all
            if versions.isEmpty {
                PanelMessage(text: memory.file == nil
                    ? "No versions are kept yet. One is kept each time \(bot.name)'s memory changes."
                    : "No versions of this file are kept yet. One is kept each time it changes.")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(versions) { version in
                            MemoryVersionRow(version: version, showsPath: memory.file == nil) { memory.open(version) }
                        }
                    }
                    .padding(6)
                    .padding(.bottom, panelEndRoom - 6)
                }
            }
        }
    }

    @ViewBuilder private func versionBar(_ version: MemoryVersion, _ memory: BotMemory) -> some View {
        ActionButton(icon: .arrowLeft, help: "Back to the history") { memory.closeVersion() }
            .disabled(memory.restoring)
        Text(version.path)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            .truncationMode(.middle)
        Spacer(minLength: 4)
        ActionButton("Restore", variant: .primary, pending: memory.restoring) { memory.restore(version) }
            .disabled(memory.opened?.text.value == nil)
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
        .padding(.bottom, 4)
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
