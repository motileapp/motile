import SwiftUI

/// A bot's `MEMORY.md`, shown as it reads, and edited in place.
struct BotMemorySurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var memory: Loaded<String> = .loading
    @State private var blocks: [PullRequestText] = []
    @State private var draft: String?
    @State private var saving = false
    @State private var asked = 0

    var body: some View {
        VStack(spacing: 0) {
            PanelBar { bar }
            if let draft {
                TextArea("What \(bot.name) remembers", text: Binding(get: { draft }, set: { self.draft = $0 }), fills: true)
                    .padding(12)
            } else {
                content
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
}
