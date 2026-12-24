#if os(iOS)
import SwiftUI

/// Settings → Voice: where dictation goes, the local models and the cloud providers it can use,
/// how it writes out and cleans up, the words it gets wrong, and the shortcut and microphones.
struct VoiceSettingsPage: View {
    @Environment(AppStore.self) private var store
    @State private var keyFor: VoiceKeyTarget?
    @State private var cue = ""

    var body: some View {
        let dictation = store.dictation
        let settings = dictation.settings
        ScrollViewReader { scroll in
            SettingsList {
                Section {
                    LabeledContent {
                        Menu {
                            Picker("Transcribe with", selection: Binding { dictation.target } set: { $0.map(store.setVoiceTarget) }) {
                                ForEach(dictation.targets, id: \.self) { target in
                                    Label(dictation.name(of: target), symbol: dictation.symbol(of: target)).tag(VoiceTarget?.some(target))
                                }
                            }
                        } label: {
                            HStack(spacing: 4) {
                                if let target = dictation.target {
                                    SymbolValue(dictation.name(of: target), symbol: dictation.symbol(of: target))
                                } else {
                                    Text("Choose")
                                }
                                Image(.chevronsUpDown, size: .sm)
                            }
                            .foregroundStyle(Color.themePrimary)
                        }
                        .tint(Color.themeForeground)
                    } label: {
                        SettingsItemTitle("Transcribe with")
                    }
                    .settingsItem("voice-target")
                    if case .download = dictation.need() {
                        Button { dictation.download() } label: { SettingsActionLabel("Download", symbol: .download) }
                    }
                } footer: {
                    Text([dictation.target.map { DictationOfferContent.place($0, dictation) }, VoiceText.targetCaption].compactMap { $0 }.joined(separator: ". "))
                        .foregroundStyle(Color.themeMutedForeground)
                }

                if !dictation.modelMachines.isEmpty {
                    Section {
                        ForEach(Array(dictation.modelMachines.enumerated()), id: \.offset) { _, entry in
                            NavigationLink {
                                VoiceModelsPage(machine: VoiceMachine(id: entry.machine, name: entry.name)).glassBackButton()
                            } label: {
                                SettingsItem(entry.name, description: VoiceText.modelsLine(dictation.models(of: entry.machine))) {
                                    SettingsTile(symbol: dictation.symbol(ofMachine: entry.machine))
                                }
                            }
                        }
                    } header: {
                        SettingsHeader("Local Models")
                    } footer: {
                        Text(VoiceText.modelsCaption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    .settingsTarget("voice-models")
                }

                let clouds = dictation.clouds
                if !clouds.isEmpty {
                    Section {
                        ForEach(clouds) { cloud in
                            if cloud.servers.count == 1, let only = cloud.servers.first {
                                VoiceProviderRows(title: cloud.name, symbol: cloud.symbol, provider: only.provider, server: only.server, keyFor: $keyFor)
                            } else {
                                NavigationLink {
                                    VoiceCloudPage(id: cloud.id).glassBackButton()
                                } label: {
                                    SettingsItem(cloud.name, description: VoiceText.keyed(cloud)) {
                                        SettingsTile(symbol: cloud.symbol)
                                    }
                                }
                            }
                        }
                    } header: {
                        SettingsHeader("Cloud Providers")
                    } footer: {
                        Text(VoiceText.providersCaption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    .settingsTarget("voice-providers")
                }

                Section {
                    Picker("Language", selection: Binding { settings.language } set: { store.setVoice(["language": $0]) }) {
                        Text("Auto").tag("auto")
                        ForEach(VoiceLanguage.all, id: \.self) { Text(VoiceLanguage.name($0)).tag($0) }
                    }
                    if dictation.translates {
                        toggle("Translate to English", "translate", settings.translate)
                    }
                    toggle("Skip silence", "skip_silence", settings.skipSilence)
                    toggle("Remove fillers", "remove_fillers", settings.removeFillers)
                } header: {
                    SettingsHeader("Recognition")
                } footer: {
                    Text("\(VoiceText.languageDescription(dictation)) \(VoiceText.skipSilence) \(VoiceText.removeFillers)")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .settingsTarget("voice-recognition")

                Section {
                    toggle("Clean up transcripts", "cleanup", settings.cleanup)
                    if settings.cleanup {
                        TextField("Correction cue, as in “scratch that”", text: $cue)
                            .onSubmit { store.setVoice(["correction_cue": cue]) }
                    }
                } header: {
                    SettingsHeader("Transcript Cleanup")
                } footer: {
                    Text(dictation.cleanupServer(in: nil) ? VoiceText.cleanupCaption : "\(VoiceText.noCleanupServer) \(VoiceText.cleanupCaption)")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .settingsTarget("voice-cleanup")
                .onAppear { cue = settings.correctionCue }
                .onDisappear { if cue != settings.correctionCue { store.setVoice(["correction_cue": cue]) } }

                Section {
                    NavigationLink {
                        VoiceWordsPage(project: nil).glassBackButton()
                    } label: {
                        LabeledContent("Words", value: "\(settings.words.count)")
                    }
                } header: {
                    SettingsHeader("Dictionary")
                } footer: {
                    Text(VoiceText.dictionaryCaption)
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .settingsTarget("voice-dictionary")

                dictationSection(dictation)
            }
            .onChange(of: store.settingsTarget, initial: true) {
                guard let target = store.settingsTarget, store.settings == .voice else { return }
                // A lazy list guesses the rows it hasn't built yet, so the scroll is set right once they are.
                withAnimation {
                    scroll.scrollTo(target, anchor: .center)
                } completion: {
                    withAnimation { scroll.scrollTo(target, anchor: .center) }
                }
                store.settingsTarget = nil
            }
        }
        .onAppear { dictation.readSystemStatus() }
        .onDisappear {
            dictation.microphoneTest.stop()
            dictation.endModelTest()
        }
        .voiceKeyPage($keyFor)
    }

    private func toggle(_ title: String, _ key: String, _ on: Bool) -> some View {
        Toggle(title, isOn: Binding { on } set: { store.setVoice([key: $0]) })
    }

    @ViewBuilder private func dictationSection(_ dictation: DictationModel) -> some View {
        let settings = dictation.settings
        let connected = VoiceMicrophones.connected
        let order = dictation.microphoneOrder
        Section {
            Picker("Shortcut", selection: Binding { settings.shortcutMode } set: { store.setVoice(["shortcut_mode": $0.rawValue]) }) {
                ForEach(VoiceShortcutMode.allCases) { Text($0.label).tag($0) }
            }
        } header: {
            SettingsHeader("Dictation")
        } footer: {
            Text(settings.shortcutMode.description)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .settingsTarget("voice-dictation")

        Section {
            ForEach(Array(order.enumerated()), id: \.element) { index, microphone in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(index + 1). \(microphone.label)")
                            .foregroundStyle(Color.themeForeground)
                        if connected.contains(microphone) {
                            Text("Connected")
                                .font(.footnote)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                    }
                    Spacer()
                    HStack(spacing: 0) {
                        ActionButton(icon: .arrowUp, help: "Up") { dictation.move(microphone, by: -1) }
                            .disabled(index == 0)
                        ActionButton(icon: .arrowDown, help: "Down") { dictation.move(microphone, by: 1) }
                            .disabled(index == order.count - 1)
                    }
                }
            }
            if !settings.microphones.isEmpty {
                Button("Use the System’s Choice") { store.setVoice(["microphones": [String]()]) }
            }
        } header: {
            SettingsHeader("Microphones")
        } footer: {
            Text(VoiceText.microphones)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            microphoneTest(dictation)
            modelTest(dictation)
        } header: {
            SettingsHeader("Test")
        }
    }

    @ViewBuilder private func microphoneTest(_ dictation: DictationModel) -> some View {
        let test = dictation.microphoneTest
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Test microphone")
                    .foregroundStyle(Color.themeForeground)
                Spacer()
                switch test.phase {
                case .recording: ActionButton("Play Back", variant: .outline) { test.play() }
                case .playing: ActionButton("Stop", variant: .outline) { test.stop() }
                case nil:
                    ActionButton("Test", variant: .outline) {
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
            if test.phase == .recording {
                DictationWave(levels: test.levels)
                    .frame(height: ControlSize.regular.height)
            }
            TimelineView(.periodic(from: test.startedAt, by: 1)) { context in
                Text(VoiceText.microphoneTest(test, now: context.date))
                    .font(.footnote)
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
    }

    private func modelTest(_ dictation: DictationModel) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Test transcription")
                    .foregroundStyle(Color.themeForeground)
                Spacer()
                switch dictation.modelTest {
                case .recording: ActionButton("Stop", variant: .outline) { Task { await dictation.stopModelTest() } }
                case .transcribing: ActionButton("Stop", variant: .outline, pending: true) {}
                default:
                    ActionButton("Test", variant: .outline) { Task { await dictation.startModelTest() } }
                        .disabled(dictation.need() != .ready)
                }
            }
            Text(VoiceText.modelTest(dictation))
                .font(.footnote)
                .foregroundStyle(Color.themeMutedForeground)
        }
    }
}

/// The Whisper models of one machine: its catalog by language, each model's download and the way
/// to use or remove it, a model file already there, and how the machine runs them.
private struct VoiceModelsPage: View {
    @Environment(AppStore.self) private var store
    let machine: VoiceMachine
    @State private var language = "auto"
    @State private var path = ""

    var body: some View {
        let models = store.dictation.models(of: machine.id) ?? VoiceModels()
        SettingsList(endsOnFooter: true) {
            Section {
                Picker("Language", selection: $language) {
                    Text("All Languages").tag("auto")
                    ForEach(VoiceLanguage.all, id: \.self) { Text(VoiceLanguage.name($0)).tag($0) }
                }
                ForEach(models.models.filter { $0.speaks(language) }) { model in
                    row(model)
                }
            } header: {
                SettingsHeader("Models")
            }
            Section {
                TextField("/path/to/model.bin", text: $path)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(useExisting)
                Button("Use This File", action: useExisting)
                    .disabled(path.trimmingCharacters(in: .whitespaces).isEmpty)
            } header: {
                SettingsHeader("Use Existing")
            } footer: {
                Text(VoiceText.useExisting)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Section {
                Picker("Device", selection: Binding { models.device } set: { set(["device": $0.rawValue]) }) {
                    ForEach(VoiceModels.Device.allCases) { Text($0.label).tag($0) }
                }
                Picker("Unload when idle for", selection: Binding { models.idleUnloadSecs } set: { set(["idle_unload_secs": $0]) }) {
                    ForEach(VoiceText.idleUnloads, id: \.seconds) { Text($0.label).tag($0.seconds) }
                }
                Toggle("Streaming transcription", isOn: Binding { models.streaming } set: { set(["streaming": $0]) })
                Button("Unload Now") {
                    if machine.id == nil { store.dictation.unloadWhisper() }
                    store.voiceModelCommand("voice_model_unload", machine: machine.id)
                }
                .disabled(!models.loaded)
            } header: {
                SettingsHeader("Advanced")
            } footer: {
                Text(VoiceText.streaming)
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .navigationTitle(machine.name)
        .navigationBarTitleDisplayMode(.inline)
    }

    private func row(_ model: VoiceLocalModel) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(model.name)
                    .foregroundStyle(Color.themeForeground)
                Text(model.status == .failed ? model.error ?? "Didn’t download" : VoiceText.modelDetail(model))
                    .font(.footnote)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Spacer()
            switch model.status {
            case .missing: ActionButton("Download", variant: .outline) { command("voice_model_download", model) }
            case .failed: ActionButton("Try Again", variant: .outline) { command("voice_model_download", model) }
            case .downloading:
                Text("\(Int(model.fraction * 100))%")
                    .font(.footnote)
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedForeground)
                ActionButton(icon: .x, help: "Cancel the download") { command("voice_model_cancel", model) }
            case .ready:
                if model.selected {
                    Chip("In use", icon: .check, muted: true)
                } else {
                    ActionButton("Use", variant: .outline) { command("voice_model_use", model) }
                }
                ActionMenu(icon: .ellipsis, help: "What to do with \(model.name)") {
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

    private func useExisting() {
        let trimmed = path.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        store.voiceModelCommand("voice_model_use_existing", machine: machine.id, ["path": trimmed])
        path = ""
    }
}

/// The words of the user's dictionary or a project's, each with what dictation hears it as, and
/// the way to add one.
struct VoiceWordsPage: View {
    @Environment(AppStore.self) private var store
    let project: Project?
    @State private var term = ""
    @State private var aliases = ""

    private var words: [VoiceWord] {
        project.map(store.dictation.words(of:)) ?? store.dictation.settings.words
    }

    var body: some View {
        SettingsList {
            Section(titled: "Correct Spelling") {
                TextField(VoiceText.termPrompt, text: $term)
                    .autocorrectionDisabled()
            }
            Section {
                TextField(VoiceText.aliasesPrompt, text: $aliases)
                    .autocorrectionDisabled()
                    .onSubmit(add)
            } header: {
                SettingsHeader("Heard As")
            } footer: {
                Text(project == nil ? VoiceText.wordExample : "\(VoiceText.wordExample) \(VoiceText.projectDictionaryCaption)")
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Section {
                Button { add() } label: { SettingsActionLabel("Add Word", symbol: .plus) }
                    .disabled(term.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            if !words.isEmpty {
                Section {
                    ForEach(Array(words.enumerated()), id: \.offset) { _, word in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(word.term)
                                .foregroundStyle(Color.themeForeground)
                            if let aliases = VoiceText.word(word) {
                                Text(aliases)
                                    .font(.footnote)
                                    .foregroundStyle(Color.themeMutedForeground)
                            }
                        }
                    }
                    .onDelete { offsets in
                        guard let index = offsets.first else { return }
                        store.dictation.change(words, at: index, to: nil, in: project)
                    }
                }
            }
        }
        .navigationTitle(project == nil ? "Dictionary" : "Dictation Dictionary")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: project?.id) {
            guard let project else { return }
            store.loadProjectVoiceWords(of: project)
        }
    }

    private func add() {
        let trimmed = term.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        store.dictation.change(words, at: nil, to: VoiceWord(term: trimmed, aliases: VoiceText.aliases(aliases)), in: project)
        term = ""
        aliases = ""
    }
}
/// A cloud provider several servers forward to: its key on all of them, and each one's key and model.
private struct VoiceCloudPage: View {
    @Environment(AppStore.self) private var store
    let id: String
    @State private var keyFor: VoiceKeyTarget?

    var body: some View {
        let cloud = store.dictation.clouds.first { $0.id == id }
        SettingsList {
            if let cloud {
                Section {
                    Button { keyFor = VoiceKeyTarget(every: cloud) } label: {
                        SettingsActionLabel(cloud.keyed.count == cloud.servers.count ? "Change Key on Every Server" : "Add Key to Every Server", symbol: .keyRound)
                    }
                } footer: {
                    Text(VoiceText.keyed(cloud))
                        .foregroundStyle(Color.themeMutedForeground)
                }
                ForEach(cloud.servers, id: \.server.id) { entry in
                    Section {
                        VoiceProviderRows(title: entry.server.name, symbol: entry.server.icon.symbol, provider: entry.provider, server: entry.server, keyFor: $keyFor)
                    }
                }
            }
        }
        .navigationTitle(VoiceProvider.name(id))
        .voiceKeyPage($keyFor)
    }
}

/// A server's key for a provider, and its model once it has one.
private struct VoiceProviderRows: View {
    @Environment(AppStore.self) private var store
    let title: String
    let symbol: Symbol
    let provider: VoiceProvider
    let server: Server
    @Binding var keyFor: VoiceKeyTarget?

    var body: some View {
        Button { keyFor = VoiceKeyTarget(server: server.id, provider: provider) } label: {
            LabeledContent {
                Text(provider.configured ? "Change Key" : "Add Key")
            } label: {
                SettingsItem(title, description: VoiceText.provider(provider)) {
                    SettingsTile(symbol: symbol)
                }
            }
        }
        if provider.configured, !provider.models.isEmpty {
            Picker("Model", selection: Binding { provider.model ?? "" } set: { store.setVoiceProvider(provider.id, on: server.id, model: $0) }) {
                if provider.model == nil { Text("Choose").tag("") }
                ForEach(provider.models, id: \.self) { Text($0).tag($0) }
            }
        }
    }
}

/// A provider's key to keep on the servers it is for: which provider and servers, the key, and
/// removing it from a server that has one.
private struct VoiceKeyPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let target: VoiceKeyTarget
    @State private var key = ""

    private var trimmed: String { key.trimmingCharacters(in: .whitespaces) }

    var body: some View {
        let dictation = store.dictation
        SettingsList {
            Section {
                SettingsItem(VoiceProvider.name(target.provider), description: VoiceText.keptOn(target.servers.count), truncates: nil) {
                    SettingsTile(symbol: VoiceProvider.symbol(target.provider))
                }
                ForEach(target.servers, id: \.self) { server in
                    SettingsItem(dictation.serverName(server), description: nil) {
                        SettingsTile(symbol: dictation.symbol(ofMachine: server))
                    }
                }
            }
            Section {
                SecureField("API key", text: $key)
                    .onSubmit(save)
            }
            if target.removable, let server = target.servers.first {
                Section {
                    Button("Remove Key", role: .destructive) {
                        store.setVoiceProvider(target.provider, on: server, key: "")
                        dismiss()
                    }
                }
            }
        }
        .navigationTitle("\(VoiceProvider.name(target.provider)) Key")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                SheetConfirmButton("Save", action: save)
                    .disabled(trimmed.isEmpty)
            }
        }
    }

    private func save() {
        guard !trimmed.isEmpty else { return }
        for server in target.servers { store.setVoiceProvider(target.provider, on: server, key: trimmed) }
        dismiss()
    }
}

private extension View {
    func voiceKeyPage(_ target: Binding<VoiceKeyTarget?>) -> some View {
        navigationDestination(item: target) { VoiceKeyPage(target: $0).glassBackButton() }
    }
}
#endif
