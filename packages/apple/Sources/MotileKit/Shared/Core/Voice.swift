import Foundation

/// Where what is said is written out: on this device, by a server's own model, or by a cloud
/// provider with the key a server keeps.
enum VoiceTarget: Hashable {
    case device
    case server(String)
    case cloud(server: String, provider: String)

    init?(json: JSON?) {
        guard let json else { return nil }
        switch json.string("kind") {
        case "device": self = .device
        case "server": self = .server(json.string("server"))
        case "cloud": self = .cloud(server: json.string("server"), provider: json.string("provider"))
        default: return nil
        }
    }

    var json: JSON {
        switch self {
        case .device: ["kind": "device"]
        case .server(let server): ["kind": "server", "server": server]
        case .cloud(let server, let provider): ["kind": "cloud", "server": server, "provider": provider]
        }
    }

    /// The server the audio goes to, if it leaves this device.
    var server: String? {
        switch self {
        case .device: nil
        case .server(let server), .cloud(let server, _): server
        }
    }
}

/// A word the recognizers get wrong: the term, and what they write for it instead.
struct VoiceWord: Hashable {
    var term: String
    var aliases: [String]

    init(term: String, aliases: [String] = []) {
        self.term = term
        self.aliases = aliases
    }

    init(json: JSON) {
        term = json.string("term")
        aliases = json.strings("aliases")
    }

    var json: JSON { ["term": term, "aliases": aliases] }

    static func list(_ json: [JSON]) -> [VoiceWord] { json.map(VoiceWord.init) }
}

/// How a held dictation shortcut behaves.
enum VoiceShortcutMode: String, CaseIterable, Identifiable {
    case auto, hold, toggle

    var id: String { rawValue }

    var label: String {
        switch self {
        case .auto: "Auto"
        case .hold: "Hold"
        case .toggle: "Toggle"
        }
    }

    var description: String {
        switch self {
        case .auto: "A tap starts and stops dictation; holding the keys dictates until you let go."
        case .hold: "Dictates while the keys are held."
        case .toggle: "A press starts dictation and the next stops it."
        }
    }
}

/// The kinds of microphone, in the order the user would rather have them.
enum VoiceMicrophone: String, CaseIterable, Identifiable {
    case builtIn = "built_in"
    case wired
    case bluetooth
    case carPlay = "car_play"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .builtIn: "Built-in"
        case .wired: "Wired"
        case .bluetooth: "Bluetooth"
        case .carPlay: "CarPlay"
        }
    }

    static var shown: [VoiceMicrophone] {
        Platform.name == "macos" ? [.builtIn, .wired, .bluetooth] : allCases
    }

    /// Every kind this device has, in the order of `ranked`, then the rest.
    static func ordered(_ ranked: [String]) -> [VoiceMicrophone] {
        let first = ranked.compactMap(VoiceMicrophone.init).filter(shown.contains)
        return first + shown.filter { !first.contains($0) }
    }
}

/// The device-level voice settings the core keeps.
struct VoiceSettings: Equatable {
    /// Nil until the user picks where audio goes.
    var target: VoiceTarget?
    /// `auto` or a BCP 47 language.
    var language = "auto"
    var translate = false
    var skipSilence = true
    var removeFillers = false
    var cleanup = false
    var correctionCue = ""
    var shortcutMode = VoiceShortcutMode.auto
    var microphones: [String] = []
    var words: [VoiceWord] = []

    init() {}

    init(json: JSON) {
        target = VoiceTarget(json: json.object("target"))
        language = json.optionalString("language") ?? "auto"
        translate = json.bool("translate")
        skipSilence = json["skip_silence"] as? Bool ?? true
        removeFillers = json.bool("remove_fillers")
        cleanup = json.bool("cleanup")
        correctionCue = json.string("correction_cue")
        shortcutMode = VoiceShortcutMode(rawValue: json.string("shortcut_mode")) ?? .auto
        microphones = json.strings("microphones")
        words = VoiceWord.list(json.objects("words"))
    }
}

/// A Whisper model on one machine, from its catalog.
struct VoiceLocalModel: Identifiable, Equatable {
    enum Status: String {
        case missing, downloading, ready, failed
    }

    let id: String
    let name: String
    let languages: [String]
    let size: Double
    let status: Status
    let received: Double
    let error: String?
    let selected: Bool
    /// Its file or folder on this device, once it is ready.
    let path: String?

    init(json: JSON) {
        id = json.string("id")
        name = json.string("name")
        languages = json.strings("languages")
        size = json.double("size")
        status = Status(rawValue: json.string("status")) ?? .missing
        received = json.double("received")
        error = json.optionalString("error")
        selected = json.bool("selected")
        path = json.optionalString("path")
    }

    var fraction: Double { size > 0 ? min(received / size, 1) : 0 }

    var sizeText: String { Self.sizeText(size) }

    static func sizeText(_ bytes: Double) -> String {
        let megabytes = bytes / 1_000_000
        guard megabytes >= 1000 else { return "\(Int(megabytes.rounded())) MB" }
        return String(format: "%.1f GB", megabytes / 1000)
    }

    /// Whether it writes out `language`, a BCP 47 language or `auto`.
    func speaks(_ language: String) -> Bool {
        guard language != "auto", !languages.isEmpty else { return true }
        let code = VoiceLanguage.code(language)
        return languages.contains { $0 == "multilingual" || $0 == "*" || VoiceLanguage.code($0) == code }
    }
}

/// The local models of one machine, as the core says: this device's, or a server's.
struct VoiceModels: Equatable {
    enum Device: String, CaseIterable, Identifiable {
        case auto, gpu, cpu

        var id: String { rawValue }

        var label: String {
            switch self {
            case .auto: "Auto"
            case .gpu: "GPU"
            case .cpu: "CPU"
            }
        }
    }

    var supported = false
    var models: [VoiceLocalModel] = []
    var device = Device.auto
    var idleUnloadSecs = 180
    var streaming = true
    var loaded = false

    init() {}

    init(json: JSON) {
        supported = json.bool("supported")
        models = json.objects("models").map(VoiceLocalModel.init)
        device = Device(rawValue: json.string("device")) ?? .auto
        idleUnloadSecs = json["idle_unload_secs"] == nil ? 180 : json.int("idle_unload_secs")
        streaming = json["streaming"] as? Bool ?? true
        loaded = json.bool("loaded")
    }

    var selected: VoiceLocalModel? { models.first(where: \.selected) }

    /// The one a download is for when none is picked: large-v3-turbo, or the first.
    var preferred: VoiceLocalModel? {
        selected ?? models.first { $0.id.contains("large-v3-turbo") } ?? models.first
    }

    var downloading: VoiceLocalModel? { models.first { $0.status == .downloading } }
}

/// A cloud provider a server forwards recordings to with its key.
struct VoiceProvider: Identifiable, Equatable {
    let id: String
    let configured: Bool
    let model: String?
    let models: [String]

    init(json: JSON) {
        id = json.string("id")
        configured = json.bool("configured")
        model = json.optionalString("model").flatMap { $0.isEmpty ? nil : $0 }
        models = json.strings("models")
    }

    var name: String { Self.name(id) }

    static func symbol(_ id: String) -> Symbol {
        switch id {
        case "openai": .openAI
        case "grok": .grok
        case "openrouter": .openRouter
        case "elevenlabs": .elevenLabs
        default: .cloud
        }
    }

    static func name(_ id: String) -> String {
        switch id {
        case "openai": "OpenAI"
        case "grok": "Grok"
        case "openrouter": "OpenRouter"
        case "elevenlabs": "ElevenLabs"
        default: id
        }
    }
}

/// The languages dictation offers, by their BCP 47 tags.
enum VoiceLanguage {
    static let all = [
        "en-US", "en-GB", "tr-TR", "de-DE", "fr-FR", "es-ES", "es-MX", "it-IT", "pt-BR", "pt-PT", "nl-NL", "sv-SE", "da-DK", "nb-NO",
        "fi-FI", "pl-PL", "uk-UA", "ru-RU", "cs-CZ", "el-GR", "he-IL", "ar-SA", "hi-IN", "ja-JP", "ko-KR", "zh-CN", "zh-TW", "id-ID", "vi-VN", "th-TH",
    ]

    static func name(_ language: String) -> String {
        guard language != "auto" else { return "Auto" }
        return Locale.current.localizedString(forIdentifier: language) ?? language
    }

    /// The language without its region, as Whisper names it.
    static func code(_ language: String) -> String {
        String(language.prefix { $0 != "-" && $0 != "_" }).lowercased()
    }
}

/// What the settings send the core.
extension AppStore {
    func setVoice(_ fields: JSON) {
        voiceCommand("voice_set", fields)
    }

    func setVoiceTarget(_ target: VoiceTarget) {
        setVoice(["target": target.json])
    }

    func setVoiceWords(_ words: [VoiceWord]) {
        setVoice(["words": words.map(\.json)])
    }

    func setProjectVoiceWords(_ words: [VoiceWord], of project: Project) {
        dictation.projectWords[DictationModel.wordsKey(server: project.serverID, project: project.id)] = words
        voiceCommand("voice_project_words", ["server": project.serverID, "project": project.id, "words": words.map(\.json)])
    }

    /// Asks for the project's dictionary, which a `voice_project_words` event brings.
    func loadProjectVoiceWords(of project: Project) {
        voiceCommand("voice_project_words_get", ["server": project.serverID, "project": project.id])
    }

    /// A command about the local models of `machine`: nil for this device, else a server.
    func voiceModelCommand(_ type: String, machine: String?, _ fields: JSON = [:]) {
        var fields = fields
        fields["machine"] = machine ?? NSNull()
        voiceCommand(type, fields)
    }

    func setVoiceProvider(_ provider: String, on server: String, key: String? = nil, model: String? = nil) {
        var fields: JSON = ["server": server, "provider": provider]
        if let key { fields["key"] = key }
        if let model { fields["model"] = model }
        voiceCommand("voice_provider_set", fields)
    }

    func voiceCommand(_ type: String, _ fields: JSON) {
        core.send(type, fields) { [weak self] result in
            guard case .failure(let error) = result else { return }
            self?.errorMessage = error.message
        }
    }
}
