import Foundation

/// What Settings → Voice says, alike on the Mac and iOS.
enum VoiceText {
    static let targetCaption = "Where what you dictate is written out. Your audio goes there and nowhere else."
    static let modelsCaption = "The Whisper models that write out what you say on your servers."
    static let providersCaption = "Your servers send recordings to these with their own keys, and ask them not to keep the audio where they allow it."
    static let noCleanupServer = "No connected server can clean up right now."
    static let cleanupCaption = "Your server’s text model fixes punctuation, numbers and corrections you speak. It gets the text and your draft, never the audio."
    static let dictionaryCaption = "Words dictation gets wrong, spelled the way you want them. Each project has its own in Settings → Projects."
    static let projectDictionaryCaption = "Used in this project’s threads, with yours. Where both have a word, this one wins."
    static let termTitle = "Correct spelling"
    static let termPrompt = "Motile"
    static let aliasesTitle = "Heard as"
    static let aliasesPrompt = "motel, mo tile"
    static let wordExample = "Dictation writes Motile wherever it hears motel or mo tile."
    static let translate = "Writes what you say in English. Whisper and some cloud providers do."
    static let skipSilence = "A recording without speech inserts nothing."
    static let removeFillers = "Leaves out um, uh, hmm and the like."
    static let correctionCue = "Say it to take back what you just said, as in “scratch that”."
    static let microphones = "The first connected one is used; the system’s choice when none is."
    static let testMicrophone = "Records ten seconds and plays them back, without writing anything out."
    static let testModel = "Shows what is written out, without the dictionary or the cleanup."
    static let streaming = "Shows what you say as you say it. Off, it is written out once you stop."
    static let useExisting = "A ggml or gguf model already on that machine."
    static let idleUnloads: [(seconds: Int, label: String)] = [(60, "1 minute"), (180, "3 minutes"), (600, "10 minutes"), (1800, "30 minutes"), (0, "Never")]

    static func idleUnload(_ seconds: Int) -> String {
        idleUnloads.first { $0.seconds == seconds }?.label ?? "\(seconds / 60) minutes"
    }

    static func languageDescription(_ dictation: DictationModel) -> String {
        guard dictation.target == .device, DictationModel.systemRecognizer else { return "Auto finds the language as you speak." }
        return "Auto is this \(Platform.device)’s language."
    }

    /// How the model of a machine stands, under its name.
    static func modelsLine(_ models: VoiceModels?) -> String {
        guard let models, models.supported else { return "Doesn’t write out speech" }
        guard let model = models.selected else { return "No model chosen" }
        switch model.status {
        case .ready: return model.name + (models.loaded ? " · Loaded" : "")
        case .downloading: return "\(model.name) · Downloading \(Int(model.fraction * 100))%"
        case .failed: return "\(model.name) · Didn’t download"
        case .missing: return "\(model.name) · Not downloaded"
        }
    }

    static func modelDetail(_ model: VoiceLocalModel) -> String {
        let languages = model.languages.count == 1 ? VoiceLanguage.name(model.languages[0]) : "\(model.languages.count) languages"
        return [model.sizeText, model.languages.isEmpty ? nil : languages].compactMap { $0 }.joined(separator: " · ")
    }

    static func provider(_ provider: VoiceProvider) -> String {
        guard provider.configured else { return "No key" }
        return ["Key set", provider.model].compactMap { $0 }.joined(separator: " · ")
    }

    /// Which of a provider's servers have its key.
    static func keyed(_ cloud: VoiceCloud) -> String {
        let keyed = cloud.keyed
        guard !keyed.isEmpty else { return "No key" }
        guard keyed.count < cloud.servers.count else { return "Key on every server" }
        return "Key on " + keyed.map(\.name).joined(separator: ", ")
    }

    static func keptOn(_ servers: Int) -> String {
        servers == 1 ? "Kept on this server, which sends your recordings with it." : "Kept on these servers, which send your recordings with it."
    }

    static func word(_ word: VoiceWord) -> String? {
        word.aliases.isEmpty ? nil : "Heard as " + word.aliases.joined(separator: ", ")
    }

    static func aliases(_ text: String) -> [String] {
        text.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }

    static func modelTest(_ dictation: DictationModel) -> String {
        switch dictation.modelTest {
        case .recording: "Listening. Say something, then stop."
        case .transcribing: "Writing it out"
        case .heard(let text): text.isEmpty ? "Nothing was heard." : "“\(text)”"
        case .failed(let error): error
        case nil: testModel
        }
    }

    static func microphoneTest(_ test: MicrophoneTest, now: Date) -> String {
        switch test.phase {
        case .recording: "Recording, \(max(0, Int(MicrophoneTest.length - now.timeIntervalSince(test.startedAt)) )) seconds left"
        case .playing: "Playing it back"
        case nil: testMicrophone
        }
    }
}

/// A machine whose models a sheet shows: nil for this device.
struct VoiceMachine: Identifiable {
    let id: String?
    let name: String
}

/// The servers a key is for: one, or every server of its provider.
struct VoiceKeyTarget: Identifiable, Hashable {
    let servers: [String]
    let provider: String
    let configured: Bool
    var id: String { "\(servers.joined(separator: ","))/\(provider)" }

    /// A key only one server holds can be removed.
    var removable: Bool { configured && servers.count == 1 }

    init(server: String, provider: VoiceProvider) {
        servers = [server]
        self.provider = provider.id
        configured = provider.configured
    }

    init(every cloud: VoiceCloud) {
        servers = cloud.servers.map(\.server.id)
        provider = cloud.id
        configured = cloud.keyed.count == cloud.servers.count
    }
}

/// A cloud provider and the servers that forward to it, each with its key and model.
struct VoiceCloud: Identifiable {
    let id: String
    let servers: [(server: Server, provider: VoiceProvider)]

    var name: String { VoiceProvider.name(id) }
    var symbol: Symbol { VoiceProvider.symbol(id) }
    var keyed: [Server] { servers.filter(\.provider.configured).map(\.server) }
}

/// A word being added, or the one at `index`, in the user's dictionary or a project's.
struct EditedVoiceWord: Identifiable {
    let project: Project?
    let index: Int?
    var id: String { "\(project?.id ?? "")/\(index ?? -1)" }
}

extension DictationModel {
    /// Every place the user can pick: this device, each server with a model of its own, and each
    /// provider a server has a key for.
    var targets: [VoiceTarget] {
        let servers = voiceServers.map { VoiceTarget.server($0.id) }
        let clouds = (store?.servers ?? []).flatMap { server in
            providers(of: server.id).filter(\.configured).map { VoiceTarget.cloud(server: server.id, provider: $0.id) }
        }
        return (deviceAvailable ? [.device] : []) + servers + clouds
    }

    /// The machines whose Whisper models the settings show: this device when it runs its own, then
    /// the servers.
    var modelMachines: [(machine: String?, name: String)] {
        let device: [(String?, String)] = !Self.systemRecognizer && deviceModels?.supported == true ? [(nil, "This \(Platform.device)")] : []
        return device + voiceServers.map { ($0.id, $0.name) }
    }

    /// This device's icon, as its row and the targets show it.
    static var deviceSymbol: Symbol {
        #if os(macOS)
        .monitor
        #else
        Platform.device == "iPad" ? .tablet : .smartphone
        #endif
    }

    /// A machine's icon: this device's for nil, or the server's own.
    func symbol(ofMachine machine: String?) -> Symbol {
        guard let machine else { return Self.deviceSymbol }
        return store?.servers.first { $0.id == machine }?.icon.symbol ?? .server
    }

    /// What a place dictation goes to is shown with: the machine's icon, or the provider's logo.
    func symbol(of target: VoiceTarget) -> Symbol {
        switch target {
        case .device: Self.deviceSymbol
        case .server(let server): symbol(ofMachine: server)
        case .cloud(_, let provider): VoiceProvider.symbol(provider)
        }
    }

    /// Each cloud provider once, with the servers that forward to it.
    var clouds: [VoiceCloud] {
        let offered = (store?.servers ?? []).flatMap { server in providers(of: server.id).map { (server: server, provider: $0) } }
        var order: [String] = []
        for entry in offered where !order.contains(entry.provider.id) { order.append(entry.provider.id) }
        return order.map { id in VoiceCloud(id: id, servers: offered.filter { $0.provider.id == id }) }
    }

    func words(of project: Project) -> [VoiceWord] {
        projectWords[Self.wordsKey(server: project.serverID, project: project.id)] ?? []
    }

    /// Whether the chosen place translates to English.
    var translates: Bool {
        target != .device || !Self.systemRecognizer
    }

    /// The microphone kinds in the user's order, with whether each is connected.
    var microphoneOrder: [VoiceMicrophone] { VoiceMicrophone.ordered(settings.microphones) }

    /// Moves the microphone kind one place up or down the list.
    func move(_ microphone: VoiceMicrophone, by offset: Int) {
        var order = microphoneOrder
        guard let index = order.firstIndex(of: microphone), order.indices.contains(index + offset) else { return }
        order.swapAt(index, index + offset)
        store?.setVoice(["microphones": order.map(\.rawValue)])
    }

    /// Puts `word` in place of the one at `index`, or adds it, or removes the one at `index` when nil.
    func change(_ words: [VoiceWord], at index: Int?, to word: VoiceWord?, in project: Project?) {
        var words = words
        if let index, words.indices.contains(index) {
            if let word { words[index] = word } else { words.remove(at: index) }
        } else if let word {
            words.append(word)
        }
        guard let project else { return store?.setVoiceWords(words) ?? () }
        store?.setProjectVoiceWords(words, of: project)
    }
}
