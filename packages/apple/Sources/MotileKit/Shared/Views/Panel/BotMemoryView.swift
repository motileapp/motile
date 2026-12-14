import SwiftUI

/// A bot's `MEMORY.md`, shown as it reads, and edited in place; and the versions of its memory its
/// server keeps, each of which it can restore.
struct BotMemorySurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var memory: Loaded<String> = .loading
    @State private var blocks: [PullRequestText] = []
    @State private var draft: String?
    @State private var saving = false
    @State private var asked = 0
    /// The versions, while they are shown in place of the memory.
    @State private var history: Loaded<[MemoryVersion]>?
    /// The version shown, with its text once read.
    @State private var opened: (version: MemoryVersion, text: Loaded<[PullRequestText]>)?
    @State private var restoring = false

    var body: some View {
        VStack(spacing: 0) {
            if let opened {
                PanelBar(leadsWithButton: true) { versionBar(opened.version) }
                versionContent(opened.text)
            } else if let history {
                PanelBar(leadsWithButton: true) { historyBar }
                historyContent(history)
            } else {
                PanelBar { bar }
                if let draft {
                    TextArea("What \(bot.name) remembers", text: Binding(get: { draft }, set: { self.draft = $0 }), fills: true)
                        .padding(12)
                } else {
                    content
                }
            }
        }
        .task(id: asked) { load() }
    }

    @ViewBuilder private var bar: some View {
        Text("MEMORY.md")
            .font(.ui(.xs, weight: .medium))
            .foregroundStyle(Color.themeMutedForeground)
        Spacer(minLength: 4)
        if let draft {
            HStack(spacing: 0) {
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: panelBarGap)) { self.draft = nil }
                ActionButton("Save", variant: .primary, pending: saving) { save(draft) }
                    .disabled(draft == memory.value)
            }
        } else {
            HStack(spacing: 0) {
                ActionButton(icon: .rotateCcwClock, help: "The memory's history", margin: .beside(trailing: panelBarGap)) { openHistory() }
                ActionButton(icon: .rotateCw, help: "Read the memory again", margin: .beside(trailing: panelBarGap)) { asked += 1 }
                ActionButton(icon: .pencil, help: "Edit the memory") { draft = memory.value ?? "" }
                    .disabled(memory.value == nil)
            }
        }
    }

    @ViewBuilder private var content: some View {
        switch memory {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let text) where text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty:
            PanelMessage(text: "\(bot.name) remembers nothing yet. Tell it to remember something, or edit its memory.")
        case .ready:
            ScrollView {
                PullRequestTextView(blocks: blocks)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(14)
            }
        }
    }

    @ViewBuilder private var historyBar: some View {
        ActionButton(icon: .arrowLeft, help: "Back to the memory") { history = nil }
        Text("History")
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
        Spacer(minLength: 4)
    }

    @ViewBuilder private func historyContent(_ history: Loaded<[MemoryVersion]>) -> some View {
        switch history {
        case .loading: PanelLoading()
        case .failed(let message): PanelMessage(text: message, failed: true)
        case .ready(let versions) where versions.isEmpty:
            PanelMessage(text: "No versions are kept yet. One is kept each time \(bot.name)'s memory changes.")
        case .ready(let versions):
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(versions) { version in
                        MemoryVersionRow(version: version) { open(version) }
                    }
                }
                .padding(6)
            }
        }
    }

    @ViewBuilder private func versionBar(_ version: MemoryVersion) -> some View {
        ActionButton(icon: .arrowLeft, help: "Back to the history") { opened = nil }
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
            }
        }
    }

    private func load() {
        store.readBotFile(bot, "memory") { result in
            switch result {
            case .success(let text):
                show(text)
            case .failure(let error):
                memory = .failed(error.localizedDescription)
            }
        }
    }

    private func show(_ text: String) {
        store.core.send("markdown", ["text": text], read: { PullRequestText.blocks($0.objects("blocks")) }) { result in
            if case .success(let read) = result { blocks = read }
            memory = .ready(text)
        }
    }

    private func save(_ text: String) {
        saving = true
        store.writeBotFile(bot, "memory", text: text) { saved in
            saving = false
            guard saved else { return }
            draft = nil
            show(text)
        }
    }

    private func openHistory() {
        history = .loading
        store.memoryHistory(bot) { result in
            guard history != nil else { return }
            switch result {
            case .success(let versions): history = .ready(versions)
            case .failure(let error): history = .failed(error.localizedDescription)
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
            // What was shown is no longer the memory: it is read again before it can be edited.
            memory = .loading
            opened = nil
            history = nil
            asked += 1
        }
    }
}

/// A version of the memory: who changed it, when, which file and how much. A deletion can't be
/// opened.
private struct MemoryVersionRow: View {
    let version: MemoryVersion
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 2) {
                Text(version.by)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                Text(version.detail)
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
        .accessibilityLabel("\(version.by), \(version.detail)")
    }
}
