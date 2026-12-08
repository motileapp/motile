#if os(iOS)
import SwiftUI

/// Settings → Voice: where dictation goes, the local models and the cloud providers it can use,
/// how it writes out and cleans up, the words it gets wrong, and the shortcut and microphones.
struct VoiceSettingsPage: View {
    @Environment(AppStore.self) private var store
    @State private var keyFor: VoiceKeyTarget?
    @State private var key = ""
    @State private var cue = ""

    var body: some View {
        let dictation = store.dictation
        let settings = dictation.settings
        ScrollViewReader { scroll in
            SettingsList {
                Section {
                    Picker("Transcribe with", selection: Binding { dictation.target } set: { $0.map(store.setVoiceTarget) }) {
                        if dictation.target == nil { Text("Choose").tag(VoiceTarget?.none) }
                        ForEach(dictation.targets, id: \.self) { target in
                            Text(dictation.name(of: target)).tag(VoiceTarget?.some(target))
                        }
                    }
                    if case .download = dictation.need() {
                        Button { dictation.download() } label: { SettingsActionLabel("Download", symbol: .download) }
                    }
                } footer: {
                    Text([dictation.target.map { DictationOfferContent.place($0, dictation) }, VoiceText.targetCaption].compactMap { $0 }.joined(separator: ". "))
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .id("voice-target")

                if !dictation.modelMachines.isEmpty {
                    Section {
                        ForEach(Array(dictation.modelMachines.enumerated()), id: \.offset) { _, entry in
                            NavigationLink {
                                VoiceModelsPage(machine: VoiceMachine(id: entry.machine, name: entry.name)).glassBackButton()
                            } label: {
                                LabeledContent(entry.name, value: VoiceText.modelsLine(dictation.models(of: entry.machine)))
                            }
                        }
                    } header: {
                        Text("Local Models")
                    } footer: {
                        Text(VoiceText.modelsCaption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    .id("voice-models")
                }

                if !dictation.providerServers.isEmpty {
                    Section {
                        ForEach(dictation.providerServers) { server in
                            ForEach(dictation.providers(of: server.id)) { provider in
                                providerRows(provider, on: server)
                            }
                        }
                    } header: {
                        Text("Cloud Providers")
                    } footer: {
                        Text(VoiceText.providersCaption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                    .id("voice-providers")
                }

                Section {
                    Picker("Language", selection: Binding { settings.language } set: { store.setVoice(["language": $0]) }) {
                        Text("Auto").tag("auto")
                        ForEach(VoiceLanguage.all, id: \.self) { Text(VoiceLanguage.name($0)).tag($0) }
                    }
                    if dictation.translates {
                        toggle("Translate to English", "translate", settings.translate)
                    }
                    toggle("Skip Silence", "skip_silence", settings.skipSilence)
                    toggle("Remove Fillers", "remove_fillers", settings.removeFillers)
                } header: {
                    Text("Recognition")
                } footer: {
                    Text("\(VoiceText.languageDescription(dictation)) \(VoiceText.skipSilence) \(VoiceText.removeFillers)")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .id("voice-recognition")

                Section {
                    toggle("Clean Up Transcripts", "cleanup", settings.cleanup)
                    if settings.cleanup {
                        TextField("Correction cue, as in “scratch that”", text: $cue)
                            .onSubmit { store.setVoice(["correction_cue": cue]) }
                    }
                } header: {
                    Text("Transcript Cleanup")
                } footer: {
                    Text(dictation.cleanupServer(in: nil) ? VoiceText.cleanupCaption : "\(VoiceText.noCleanupServer) \(VoiceText.cleanupCaption)")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .id("voice-cleanup")
                .onAppear { cue = settings.correctionCue }
                .onDisappear { if cue != settings.correctionCue { store.setVoice(["correction_cue": cue]) } }

                Section {
                    NavigationLink {
                        VoiceWordsPage(project: nil).glassBackButton()
                    } label: {
                        LabeledContent("Yours", value: "\(settings.words.count)")
                    }
                    if let project = dictation.openProject {
                        NavigationLink {
                            VoiceWordsPage(project: project).glassBackButton()
                        } label: {
                            LabeledContent(project.name, value: "\(dictation.words(of: project).count)")
                        }
                    }
                } header: {
                    Text("Dictionary")
                } footer: {
                    Text(VoiceText.dictionaryCaption)
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .id("voice-dictionary")

                dictationSection(dictation)
            }
            .onChange(of: store.settingsTarget, initial: true) {
                guard let target = store.settingsTarget else { return }
                withAnimation { scroll.scrollTo(target, anchor: .center) }
                store.settingsTarget = nil
            }
        }
        .onAppear { dictation.readSystemStatus() }
        .task(id: dictation.openProject?.id) {
            guard let project = dictation.openProject else { return }
            store.loadProjectVoiceWords(of: project)
        }
        .onDisappear {
            dictation.microphoneTest.stop()
            dictation.endModelTest()
        }
        .alert("\(VoiceProvider.name(keyFor?.provider ?? "")) Key", isPresented: Binding { keyFor != nil } set: { if !$0 { keyFor = nil } }, presenting: keyFor) { target in
            SecureField("API key", text: $key)
            Button("Cancel", role: .cancel) { key = "" }
            Button("Save") {
                let trimmed = key.trimmingCharacters(in: .whitespaces)
                key = ""
                guard !trimmed.isEmpty else { return }
                store.setVoiceProvider(target.provider, on: target.server, key: trimmed)
            }
            if target.configured {
                Button("Remove Key", role: .destructive) {
                    key = ""
                    store.setVoiceProvider(target.provider, on: target.server, key: "")
                }
            }
        } message: { target in
            Text("Kept on \(dictation.serverName(target.server)), which sends your recordings with it.")
        }
    }

    private func toggle(_ title: String, _ key: String, _ on: Bool) -> some View {
        Toggle(title, isOn: Binding { on } set: { store.setVoice([key: $0]) })
    }

    @ViewBuilder private func providerRows(_ provider: VoiceProvider, on server: Server) -> some View {
        Button { keyFor = VoiceKeyTarget(server: server.id, provider: provider.id, configured: provider.configured) } label: {
            LabeledContent {
                Text(provider.configured ? "Change Key" : "Add Key")
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    Text(provider.name)
                        .foregroundStyle(Color.themeForeground)
                    Text("\(server.name) · \(VoiceText.provider(provider))")
                        .font(.footnote)
                        .foregroundStyle(Color.themeMutedForeground)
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

    @ViewBuilder private func dictationSection(_ dictation: DictationModel) -> some View {
        let settings = dictation.settings
        let connected = VoiceMicrophones.connected
        let order = dictation.microphoneOrder
        Section {
            Picker("Shortcut", selection: Binding { settings.shortcutMode } set: { store.setVoice(["shortcut_mode": $0.rawValue]) }) {
                ForEach(VoiceShortcutMode.allCases) { Text($0.label).tag($0) }
            }
        } header: {
            Text("Dictation")
        } footer: {
            Text(settings.shortcutMode.description)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .id("voice-dictation")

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
            Text("Microphones")
        } footer: {
            Text(VoiceText.microphones)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            microphoneTest(dictation)
            modelTest(dictation)
        } header: {
            Text("Test")
        }
    }

    @ViewBuilder private func microphoneTest(_ dictation: DictationModel) -> some View {
        let test = dictation.microphoneTest
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Test Microphone")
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
                DictationWave(levels: test.levels, lastAt: Date(), stoppedAt: nil)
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
                Text("Test Transcription")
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
        SettingsList {
            Section {
                Picker("Language", selection: $language) {
                    Text("All Languages").tag("auto")
                    ForEach(VoiceLanguage.all, id: \.self) { Text(VoiceLanguage.name($0)).tag($0) }
                }
                ForEach(models.models.filter { $0.speaks(language) }) { model in
                    row(model)
                }
            } header: {
                Text("Models")
            }
            Section {
                TextField("/path/to/model.bin", text: $path)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(useExisting)
                Button("Use This File", action: useExisting)
                    .disabled(path.trimmingCharacters(in: .whitespaces).isEmpty)
            } header: {
                Text("Use Existing")
            } footer: {
                Text(VoiceText.useExisting)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Section {
                Picker("Device", selection: Binding { models.device } set: { set(["device": $0.rawValue]) }) {
                    ForEach(VoiceModels.Device.allCases) { Text($0.label).tag($0) }
                }
                Picker("Unload When Idle For", selection: Binding { models.idleUnloadSecs } set: { set(["idle_unload_secs": $0]) }) {
                    ForEach(VoiceText.idleUnloads, id: \.seconds) { Text($0.label).tag($0.seconds) }
                }
                Toggle("Streaming Transcription", isOn: Binding { models.streaming } set: { set(["streaming": $0]) })
                Button("Unload Now") {
                    if machine.id == nil { store.dictation.unloadWhisper() }
                    store.voiceModelCommand("voice_model_unload", machine: machine.id)
                }
                .disabled(!models.loaded)
            } header: {
                Text("Advanced")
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
                    Chip("In Use", icon: .check, muted: true)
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

/// The words of the user's dictionary or a project's, each with what dictation writes for it
/// instead, and the way to add one.
private struct VoiceWordsPage: View {
    @Environment(AppStore.self) private var store
    let project: Project?
    @State private var term = ""
    @State private var aliases = ""

    private var words: [VoiceWord] {
        project.map(store.dictation.words(of:)) ?? store.dictation.settings.words
    }

    var body: some View {
        SettingsList {
            Section {
                TextField("Term, as in Motile", text: $term)
                    .autocorrectionDisabled()
                TextField("What it writes instead, separated by commas", text: $aliases)
                    .autocorrectionDisabled()
                    .onSubmit(add)
                Button { add() } label: { SettingsActionLabel("Add a Word", symbol: .plus) }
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
        .navigationTitle(project?.name ?? "Your Words")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func add() {
        let trimmed = term.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        store.dictation.change(words, at: nil, to: VoiceWord(term: trimmed, aliases: VoiceText.aliases(aliases)), in: project)
        term = ""
        aliases = ""
    }
}
#endif
