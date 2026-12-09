#if os(macOS)
import SwiftUI

/// Settings → Voice: where dictation goes, the local models and the cloud providers it can use,
/// how it writes out and cleans up, the words it gets wrong, and the shortcut and microphones.
struct VoiceSettingsPage: View {
    @Environment(AppStore.self) private var store
    @State private var machine: VoiceMachine?
    @State private var keyFor: VoiceKeyTarget?
    /// The providers the user opened or closed. The others are open when one of their servers has a key.
    @State private var foldedClouds: [String: Bool] = [:]
    @State private var editedWord: EditedVoiceWord?
    @State private var cue = ""

    var body: some View {
        let dictation = store.dictation
        let settings = dictation.settings
        VStack(alignment: .leading, spacing: SettingsGroupTitle.groupGap) {
            SettingsGroup("voice-target", "Transcribe with", caption: VoiceText.targetCaption) {
                SettingsRow {
                    SettingsLabel(
                        dictation.target.map(dictation.name) ?? "Not chosen", description: dictation.target.map { DictationOfferContent.place($0, dictation) },
                        icon: dictation.target.map(dictation.symbol(of:)) ?? .mic)
                } trailing: {
                    if case .download = dictation.need() {
                        ActionButton("Download", variant: .outline, size: .large) { dictation.download() }
                    }
                    ActionMenu(dictation.target.map(dictation.name) ?? "Choose", variant: .outline, size: .large) {
                        ForEach(dictation.targets, id: \.self) { target in
                            MenuItem(dictation.name(of: target), symbol: dictation.symbol(of: target)) { store.setVoiceTarget(target) }
                        }
                    }
                }
            }

            if !dictation.modelMachines.isEmpty {
                SettingsGroup("voice-models", "Local models", caption: VoiceText.modelsCaption) {
                    ForEach(Array(dictation.modelMachines.enumerated()), id: \.offset) { index, entry in
                        if index > 0 { ThemeDivider() }
                        SettingsRow {
                            SettingsLabel(entry.name, description: VoiceText.modelsLine(dictation.models(of: entry.machine)), icon: dictation.symbol(ofMachine: entry.machine))
                        } trailing: {
                            ActionButton("Models", variant: .outline, size: .large) { machine = VoiceMachine(id: entry.machine, name: entry.name) }
                        }
                    }
                }
            }

            let clouds = dictation.clouds
            if !clouds.isEmpty {
                SettingsGroup("voice-providers", "Cloud providers", caption: VoiceText.providersCaption) {
                    VStack(spacing: 0) {
                        ForEach(clouds) { cloud in
                            if cloud.id != clouds.first?.id { ThemeDivider() }
                            cloudRows(cloud)
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
                }
            }

            SettingsGroup("voice-recognition", "Recognition") {
                SettingsRow {
                    SettingsLabel("Language", description: VoiceText.languageDescription(dictation))
                } trailing: {
                    ActionMenu(VoiceLanguage.name(settings.language), variant: .outline, size: .large) {
                        Button("Auto") { store.setVoice(["language": "auto"]) }
                        Divider()
                        ForEach(VoiceLanguage.all, id: \.self) { language in
                            Button(VoiceLanguage.name(language)) { store.setVoice(["language": language]) }
                        }
                    }
                }
                if dictation.translates {
                    ThemeDivider()
                    switchRow("Translate to English", VoiceText.translate, "translate", settings.translate)
                }
                ThemeDivider()
                switchRow("Skip silence", VoiceText.skipSilence, "skip_silence", settings.skipSilence)
                ThemeDivider()
                switchRow("Remove fillers", VoiceText.removeFillers, "remove_fillers", settings.removeFillers)
            }

            SettingsGroup("voice-cleanup", "Transcript cleanup", caption: VoiceText.cleanupCaption) {
                switchRow("Clean up transcripts", dictation.cleanupServer(in: nil) ? nil : VoiceText.noCleanupServer, "cleanup", settings.cleanup)
                if settings.cleanup {
                    ThemeDivider()
                    SettingsRow {
                        SettingsLabel("Correction cue", description: VoiceText.correctionCue)
                    } trailing: {
                        InputField("scratch that", text: $cue, size: .large)
                            .frame(width: 180)
                            .onReturn { store.setVoice(["correction_cue": cue]) }
                    }
                }
            }
            .onAppear { cue = settings.correctionCue }
            .onChange(of: settings.correctionCue) { cue = settings.correctionCue }
            .onDisappear { if cue != settings.correctionCue { store.setVoice(["correction_cue": cue]) } }

            SettingsGroup("voice-dictionary", "Dictionary", caption: VoiceText.dictionaryCaption) {
                VoiceWordRows(words: settings.words) { editedWord = EditedVoiceWord(project: nil, index: $0) }
            }

            dictationGroup(dictation)
        }
        .onAppear { dictation.readSystemStatus() }
        .onDisappear {
            dictation.microphoneTest.stop()
            dictation.endModelTest()
        }
        .modal(item: $machine) { VoiceModelsSheet(machine: $0) }
        .modal(item: $keyFor) { VoiceKeySheet(target: $0) }
        .modal(item: $editedWord) { VoiceWordSheet(edited: $0) }
    }

    private func switchRow(_ title: String, _ description: String?, _ key: String, _ on: Bool) -> some View {
        SettingsRow(control: Switch.height) {
            SettingsLabel(title, description: description)
        } trailing: {
            Switch(isOn: Binding { on } set: { store.setVoice([key: $0]) })
        }
    }

    @ViewBuilder private func cloudRows(_ cloud: VoiceCloud) -> some View {
        if cloud.servers.count == 1, let only = cloud.servers.first {
            providerRow(cloud.name, cloud.symbol, only.provider, on: only.server)
        } else {
            let open = foldedClouds[cloud.id] ?? !cloud.keyed.isEmpty
            VoiceCloudRow(cloud: cloud, open: open) {
                foldedClouds[cloud.id] = !open
            } setKey: {
                keyFor = VoiceKeyTarget(every: cloud)
            }
            if open {
                ForEach(cloud.servers, id: \.server.id) { entry in
                    ThemeDivider()
                    providerRow(entry.server.name, entry.server.icon.symbol, entry.provider, on: entry.server)
                        .padding(.leading, VoiceCloudRow.indent)
                }
            }
        }
    }

    private func providerRow(_ title: String, _ icon: Symbol, _ provider: VoiceProvider, on server: Server) -> some View {
        SettingsRow {
            SettingsLabel(title, description: VoiceText.provider(provider), icon: icon)
        } trailing: {
            if provider.configured, !provider.models.isEmpty {
                ActionMenu(provider.model ?? "Model", variant: .outline, size: .large) {
                    ForEach(provider.models, id: \.self) { model in
                        Button(model) { store.setVoiceProvider(provider.id, on: server.id, model: model) }
                    }
                }
            }
            ActionButton(provider.configured ? "Change Key" : "Add Key", variant: .outline, size: .large) {
                keyFor = VoiceKeyTarget(server: server.id, provider: provider)
            }
        }
    }

    @ViewBuilder private func dictationGroup(_ dictation: DictationModel) -> some View {
        let settings = dictation.settings
        SettingsGroup("voice-dictation", "Dictation") {
            SettingsRow {
                SettingsLabel("Shortcut", description: settings.shortcutMode.description) {
                    if let keys = store.shortcuts.effective("dictation.toggle").first?.caps {
                        KeyCaps(keys)
                            .padding(.top, 4)
                    }
                }
            } trailing: {
                ActionMenu(settings.shortcutMode.label, variant: .outline, size: .large) {
                    ForEach(VoiceShortcutMode.allCases) { mode in
                        Button(mode.label) { store.setVoice(["shortcut_mode": mode.rawValue]) }
                    }
                }
            }
            ThemeDivider()
            SettingsRow {
                SettingsLabel("Microphones", description: VoiceText.microphones)
            } trailing: {
                if !settings.microphones.isEmpty {
                    ActionButton("Use the System’s", variant: .outline, size: .large) { store.setVoice(["microphones": [String]()]) }
                }
            }
            let order = dictation.microphoneOrder
            let connected = VoiceMicrophones.connected
            ForEach(Array(order.enumerated()), id: \.element) { index, microphone in
                ThemeDivider()
                SettingsRow {
                    SettingsLabel("\(index + 1). \(microphone.label)", description: connected.contains(microphone) ? "Connected" : nil)
                        .padding(.leading, settingsInset)
                } trailing: {
                    HStack(spacing: 0) {
                        ActionButton(icon: .arrowUp, help: "Up", size: .large) { dictation.move(microphone, by: -1) }
                            .disabled(index == 0)
                        ActionButton(icon: .arrowDown, help: "Down", size: .large) { dictation.move(microphone, by: 1) }
                            .disabled(index == order.count - 1)
                    }
                }
            }
            ThemeDivider()
            microphoneTestRow(dictation)
            ThemeDivider()
            modelTestRow(dictation)
        }
    }

    private func microphoneTestRow(_ dictation: DictationModel) -> some View {
        let test = dictation.microphoneTest
        return SettingsRow {
            TimelineView(.periodic(from: test.startedAt, by: 1)) { context in
                SettingsLabel("Test microphone", description: VoiceText.microphoneTest(test, now: context.date)) {
                    if test.phase == .recording {
                        DictationWave(levels: test.levels, lastAt: Date(), stoppedAt: nil)
                            .frame(height: ControlSize.regular.height)
                            .padding(.top, 4)
                    }
                }
            }
        } trailing: {
            switch test.phase {
            case .recording: ActionButton("Play Back", variant: .outline, size: .large) { test.play() }
            case .playing: ActionButton("Stop", variant: .outline, size: .large) { test.stop() }
            case nil:
                ActionButton("Test", variant: .outline, size: .large) {
                    Task { @MainActor in
                        do {
                            try await test.start(microphones: dictation.settings.microphones)
                        } catch {
                            store.errorMessage = error.localizedDescription
                        }
                    }
                }
            }
        }
    }

    private func modelTestRow(_ dictation: DictationModel) -> some View {
        SettingsRow {
            SettingsLabel("Test transcription", description: VoiceText.modelTest(dictation))
        } trailing: {
            switch dictation.modelTest {
            case .recording: ActionButton("Stop", variant: .outline, size: .large) { Task { await dictation.stopModelTest() } }
            case .transcribing: ActionButton("Stop", variant: .outline, size: .large, pending: true) {}
            default:
                ActionButton("Test", variant: .outline, size: .large) { Task { await dictation.startModelTest() } }
                    .disabled(dictation.need() != .ready)
            }
        }
    }
}

/// The Whisper models of one machine: its catalog by language, each model's download and the way
/// to use or remove it, a model file already there, and how the machine runs them.
private struct VoiceModelsSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let machine: VoiceMachine
    @State private var language = "auto"
    @State private var path = ""

    var body: some View {
        let models = store.dictation.models(of: machine.id) ?? VoiceModels()
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Models on \(machine.name)")
                    .font(.ui(.lg, weight: .semibold))
                Spacer()
                ActionMenu(language == "auto" ? "All Languages" : VoiceLanguage.name(language), variant: .outline) {
                    Button("All Languages") { language = "auto" }
                    Divider()
                    ForEach(VoiceLanguage.all, id: \.self) { code in
                        Button(VoiceLanguage.name(code)) { language = code }
                    }
                }
            }
            FadingScroll(maxHeight: 320) {
                VStack(spacing: 0) {
                    ForEach(models.models.filter { $0.speaks(language) }) { model in
                        if model.id != models.models.first(where: { $0.speaks(language) })?.id { ThemeDivider() }
                        row(model)
                    }
                }
            }
            .card()
            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Use existing", caption: VoiceText.useExisting)
                HStack(spacing: settingsButtonGap) {
                    InputField("/path/to/model.bin", text: $path, monospaced: true)
                        .onReturn(useExisting)
                    ActionButton("Use", variant: .outline, action: useExisting)
                        .disabled(path.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Advanced")
                VStack(spacing: 0) {
                    SettingsRow {
                        SettingsLabel("Device")
                    } trailing: {
                        ActionMenu(models.device.label, variant: .outline, size: .large) {
                            ForEach(VoiceModels.Device.allCases) { device in
                                Button(device.label) { set(["device": device.rawValue]) }
                            }
                        }
                    }
                    ThemeDivider()
                    SettingsRow {
                        SettingsLabel("Unload when idle for")
                    } trailing: {
                        ActionMenu(VoiceText.idleUnload(models.idleUnloadSecs), variant: .outline, size: .large) {
                            ForEach(VoiceText.idleUnloads, id: \.seconds) { option in
                                Button(option.label) { set(["idle_unload_secs": option.seconds]) }
                            }
                        }
                    }
                    ThemeDivider()
                    SettingsRow(control: Switch.height) {
                        SettingsLabel("Streaming transcription", description: VoiceText.streaming)
                    } trailing: {
                        Switch(isOn: Binding { models.streaming } set: { set(["streaming": $0]) })
                    }
                    ThemeDivider()
                    SettingsRow {
                        SettingsLabel("Loaded", description: models.loaded ? "The model is in memory." : "The model isn’t in memory.")
                    } trailing: {
                        ActionButton("Unload Now", variant: .outline, size: .large) { unload() }
                            .disabled(!models.loaded)
                    }
                }
                .card()
            }
            HStack {
                Spacer()
                ActionButton("Done", variant: .primary) { close() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 520)
    }

    private func row(_ model: VoiceLocalModel) -> some View {
        SettingsRow {
            SettingsLabel(model.name, description: model.status == .failed ? model.error ?? "Didn’t download" : VoiceText.modelDetail(model))
        } controls: { half in
            switch model.status {
            case .missing:
                ActionButton("Download", variant: .outline, size: .large) { command("voice_model_download", model) }
            case .failed:
                ActionButton("Try Again", variant: .outline, size: .large) { command("voice_model_download", model) }
            case .downloading:
                Text("\(Int(model.fraction * 100))%")
                    .font(.ui(.xs))
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                ActionButton(icon: .x, help: "Cancel the download", size: .large) { command("voice_model_cancel", model) }
            case .ready:
                if model.selected {
                    Chip("In Use", icon: .check, muted: true)
                } else {
                    ActionButton("Use Model", variant: .outline, size: .large, margin: .beside(trailing: half)) { command("voice_model_use", model) }
                }
                ActionMenu(icon: .ellipsis, help: "What to do with \(model.name)", size: .large, margin: .beside(leading: half)) {
                    MenuItem("Remove", symbol: .trash2, role: .destructive) { command("voice_model_remove", model) }
                }
            }
        }
    }

    private func command(_ type: String, _ model: VoiceLocalModel) {
        store.voiceModelCommand(type, machine: machine.id, ["model": model.id])
    }

    private func set(_ fields: JSON) {
        store.voiceModelCommand("voice_model_settings", machine: machine.id, fields)
    }

    private func unload() {
        if machine.id == nil { store.dictation.unloadWhisper() }
        store.voiceModelCommand("voice_model_unload", machine: machine.id)
    }

    private func useExisting() {
        let trimmed = path.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        store.voiceModelCommand("voice_model_use_existing", machine: machine.id, ["path": trimmed])
        path = ""
    }
}

/// A cloud provider's key on a server, which the server keeps and never sends back.
private struct VoiceKeySheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let target: VoiceKeyTarget
    @State private var key = ""
    @FocusState private var focused: Bool

    private var trimmed: String { key.trimmingCharacters(in: .whitespaces) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Image(VoiceProvider.symbol(target.provider), size: .lg)
                    Text("\(VoiceProvider.name(target.provider)) Key")
                        .font(.ui(.lg, weight: .semibold))
                }
                Text(VoiceText.keptOn(target.servers.count))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
            FlowRow {
                ForEach(target.servers, id: \.self) { server in
                    Chip(store.dictation.serverName(server), icon: store.dictation.symbol(ofMachine: server))
                }
            }
            InputField("API key", text: $key, secure: true, focus: $focused)
                .onReturn(save)
            HStack(spacing: 0) {
                if target.removable, let server = target.servers.first {
                    ActionButton("Remove Key", variant: .danger) {
                        store.setVoiceProvider(target.provider, on: server, key: "")
                        close()
                    }
                }
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4), action: save)
                    .keyboardShortcut(.defaultAction)
                    .disabled(trimmed.isEmpty)
            }
        }
        .padding(20)
        .frame(width: 380)
        .onAppear { focused = true }
    }

    private func save() {
        guard !trimmed.isEmpty else { return }
        for server in target.servers { store.setVoiceProvider(target.provider, on: server, key: trimmed) }
        close()
    }
}

/// A cloud provider that folds its servers away: which of them have its key, and setting it on all.
private struct VoiceCloudRow: View {
    let cloud: VoiceCloud
    let open: Bool
    let toggle: () -> Void
    let setKey: () -> Void
    @State private var hovered = false
    /// The pointer is on its button, which the row's light would hide, so the row stays unlit.
    @State private var onButton = false

    /// How far its servers stand in, so their names line up with its own past the chevron.
    static let indent = IconSize.sm.rawValue + gap
    private static let gap: CGFloat = 8

    var body: some View {
        let everyKeyed = cloud.keyed.count == cloud.servers.count
        SettingsRow {
            HStack(alignment: .top, spacing: Self.gap) {
                Chevron(open: open)
                    .foregroundStyle(Color.themeMutedForeground)
                    .frame(height: settingsTitleLine)
                    .offset(y: settingsMarkDrop)
                SettingsLabel(cloud.name, description: VoiceText.keyed(cloud), icon: cloud.symbol)
            }
            .allowsHitTesting(false)
        } trailing: {
            ActionButton(everyKeyed ? "Change All Keys" : "Add Key to All", help: "On every server", variant: .outline, size: .large, action: setKey)
                .onHover { onButton = $0 }
        }
        .background {
            Button(action: toggle) { Color.clear }
                .buttonStyle(.highlight(radius: 0, hovered: hovered && !onButton))
                .accessibilityLabel(cloud.name)
        }
        .onHover { hovered = $0 }
    }
}

/// The words of one dictionary, each to edit, and the way to add one.
struct VoiceWordRows: View {
    let words: [VoiceWord]
    let edit: (Int?) -> Void

    var body: some View {
        SettingsRow {
            SettingsLabel("Words", description: words.isEmpty ? "No words yet" : "\(words.count) \(words.count == 1 ? "word" : "words")")
        } trailing: {
            ActionButton("Add a Word", icon: .plus, variant: .outline, size: .large) { edit(nil) }
        }
        ForEach(Array(words.enumerated()), id: \.offset) { index, word in
            ThemeDivider()
            SettingsRow {
                SettingsLabel(word.term, description: VoiceText.word(word))
                    .padding(.leading, settingsInset)
            } trailing: {
                ActionButton("Edit", variant: .ghost, size: .large) { edit(index) }
            }
        }
    }
}

/// A project's dictionary, from its menu in Settings → Projects.
struct ProjectWordsSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let project: Project
    @State private var editedWord: EditedVoiceWord?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Dictation Dictionary for \(project.name)")
                .font(.ui(.lg, weight: .semibold))
            Text(VoiceText.projectDictionaryCaption)
                .font(.ui(.xxs))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
            FadingScroll(maxHeight: settingsListHeight) {
                VStack(spacing: 0) {
                    VoiceWordRows(words: store.dictation.words(of: project)) { editedWord = EditedVoiceWord(project: project, index: $0) }
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
            .card()
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Done", variant: .primary) { close() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 440)
        .task { store.loadProjectVoiceWords(of: project) }
        .modal(item: $editedWord) { VoiceWordSheet(edited: $0) }
    }
}

/// A word and what dictation hears it as, added or changed in its dictionary.
private struct VoiceWordSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let edited: EditedVoiceWord
    @State private var term = ""
    @State private var aliases = ""
    @FocusState private var focused: Bool

    private var words: [VoiceWord] {
        edited.project.map(store.dictation.words(of:)) ?? store.dictation.settings.words
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(edited.index == nil ? "Add a Word" : "Edit Word")
                .font(.ui(.lg, weight: .semibold))
            VStack(alignment: .leading, spacing: 14) {
                FormField(VoiceText.termTitle) {
                    InputField(VoiceText.termPrompt, text: $term, focus: $focused)
                }
                FormField(VoiceText.aliasesTitle, caption: VoiceText.wordExample) {
                    InputField(VoiceText.aliasesPrompt, text: $aliases)
                }
            }
            .onReturn(save)
            HStack(spacing: 0) {
                if edited.index != nil {
                    ActionButton("Remove", variant: .ghost) { change(nil) }
                }
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4), action: save)
                    .keyboardShortcut(.defaultAction)
                    .disabled(term.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 380)
        .onAppear {
            focused = true
            guard let index = edited.index, words.indices.contains(index) else { return }
            term = words[index].term
            aliases = words[index].aliases.joined(separator: ", ")
        }
    }

    private func save() {
        let trimmed = term.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        change(VoiceWord(term: trimmed, aliases: VoiceText.aliases(aliases)))
    }

    private func change(_ word: VoiceWord?) {
        store.dictation.change(words, at: edited.index, to: word, in: edited.project)
        close()
    }
}
#endif
