import AVFoundation
import Foundation
import Speech
import WhisperKit

/// What writes out a recording as it comes: the system's recognizer, Whisper on this device, or a
/// session of the core with a server or a cloud provider.
protocol VoiceEngine: AnyObject {
    /// Whether the text it finishes with is already polished: the dictionary, the fillers and the
    /// cleanup applied. The core's sessions are; what this device writes out goes to `voice_polish`.
    var polishes: Bool { get }
    /// All the text so far, on the main thread, as it is heard.
    var onText: ((String) -> Void)? { get set }
    @MainActor func start() async throws
    /// Takes the recording's next stretch: 16 kHz floats, on the audio's thread.
    func take(_ samples: [Float])
    @MainActor func finish(_ recording: [Float], draft: String) async throws -> String
    func cancel()
    func skipCleanup()
}

extension VoiceEngine {
    func skipCleanup() {}
}

/// The system's recognizer, `SpeechAnalyzer` with `DictationTranscriber`, which shows what it
/// hears at once and settles it as it goes.
@available(macOS 26, iOS 26, *)
final class SpeechEngine: VoiceEngine {
    let polishes = false
    var onText: ((String) -> Void)?
    private let language: String
    private let hints: () async -> [String]
    private var analyzer: SpeechAnalyzer?
    private var input: AsyncStream<AnalyzerInput>.Continuation?
    private var results: Task<Void, Error>?
    private var converter: AVAudioConverter?
    private var format: AVAudioFormat?
    private let lock = NSLock()
    private var settled = ""
    private var volatile = ""
    /// How many of the recording's samples it has taken.
    private var taken = 0
    private var gaveUp = false
    /// Cancelled while it started, which lets the analyzer go once it has one.
    private var cancelled = false
    /// Past this, a finish that hasn't come is given up, with what was heard by then.
    private static let longestFinish: Duration = .seconds(10)

    /// `language` is a BCP 47 language or `auto`.
    init(language: String, hints: @escaping () async -> [String]) {
        self.language = language
        self.hints = hints
    }

    static func transcriber(_ locale: Locale) -> DictationTranscriber {
        DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
    }

    /// The recognizer's locale for `language`, a BCP 47 language or `auto`: the system's language.
    static func locale(for language: String) async -> Locale? {
        await DictationTranscriber.supportedLocale(equivalentTo: language == "auto" ? Locale.current : Locale(identifier: language))
    }

    /// How the model for `language` stands. The system counts a model it already has as installed
    /// only for an app that reserved its locale, so this reserves it first.
    static func status(for language: String) async -> AssetInventory.Status {
        guard let locale = await locale(for: language) else { return .unsupported }
        await reserve(locale)
        let status = await AssetInventory.status(forModules: [transcriber(locale)])
        guard status == .supported, await DictationTranscriber.installedLocales.contains(locale) else { return status }
        return .installed
    }

    /// Reserves `locale` for this app, letting go of the oldest one when it holds as many as it may.
    private static func reserve(_ locale: Locale) async {
        let reserved = await AssetInventory.reservedLocales
        if !reserved.contains(locale), reserved.count >= AssetInventory.maximumReservedLocales, let oldest = reserved.first {
            await AssetInventory.release(reservedLocale: oldest)
        }
        _ = try? await AssetInventory.reserve(locale: locale)
    }

    /// Downloads what the recognizer needs for `language`, telling how far it is.
    static func install(_ language: String, progress: @escaping (Double) -> Void) async throws {
        guard let locale = await locale(for: language) else { return }
        await reserve(locale)
        guard let request = try await AssetInventory.assetInstallationRequest(supporting: [transcriber(locale)]) else { return }
        let watching = request.progress.observe(\.fractionCompleted, options: [.initial, .new]) { observed, _ in
            let fraction = observed.fractionCompleted
            DispatchQueue.main.async { progress(fraction) }
        }
        defer { watching.invalidate() }
        try await withTaskCancellationHandler {
            try await request.downloadAndInstall()
        } onCancel: {
            request.progress.cancel()
        }
    }

    @MainActor func start() async throws {
        guard let locale = await Self.locale(for: language) else {
            throw NSError(domain: "Dictation", code: 4, userInfo: [NSLocalizedDescriptionKey: "Dictation doesn’t write out \(VoiceLanguage.name(language)) on this \(Platform.device)."])
        }
        let transcriber = Self.transcriber(locale)
        let modules: [any SpeechModule] = [transcriber]
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: modules, considering: DictationRecorder.format) else {
            throw NSError(domain: "Dictation", code: 3, userInfo: [NSLocalizedDescriptionKey: "Dictation doesn’t take this audio."])
        }
        let (stream, input) = AsyncStream<AnalyzerInput>.makeStream()
        lock.withLock {
            self.format = format
            converter = format == DictationRecorder.format ? nil : AVAudioConverter(from: DictationRecorder.format, to: format)
            self.input = input
        }
        let analyzer = SpeechAnalyzer(modules: modules, options: SpeechAnalyzer.Options(priority: .userInitiated, modelRetention: .lingering))
        self.analyzer = analyzer
        results = Task { @MainActor [weak self] in
            for try await result in transcriber.results {
                guard let self else { return }
                let text = String(result.text.characters)
                if result.isFinal {
                    self.settled = Self.joined(self.settled, text)
                    self.volatile = ""
                } else {
                    self.volatile = text
                }
                self.onText?(Self.joined(self.settled, self.volatile))
            }
        }
        let terms = await hints()
        if !terms.isEmpty {
            let context = AnalysisContext()
            context.contextualStrings[.general] = terms
            try? await analyzer.setContext(context)
        }
        try await analyzer.start(inputSequence: stream)
        guard !cancelled else {
            cancel()
            throw CancellationError()
        }
    }

    func take(_ samples: [Float]) {
        guard let buffer = DictationRecorder.buffer(samples) else { return }
        lock.withLock {
            guard let input, let format else { return }
            taken += samples.count
            guard let converter else {
                input.yield(AnalyzerInput(buffer: buffer))
                return
            }
            let frames = AVAudioFrameCount(Double(buffer.frameLength) * format.sampleRate / DictationRecorder.sampleRate) + 1
            guard let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return }
            var given = false
            converter.convert(to: out, error: nil) { _, status in
                guard !given else {
                    status.pointee = .noDataNow
                    return nil
                }
                given = true
                status.pointee = .haveData
                return buffer
            }
            input.yield(AnalyzerInput(buffer: out))
        }
    }

    /// Hands over what of `recording` it hasn't taken, as when it was stopped before it started. With
    /// no audio at all the analyzer's results never end, so they are let go.
    @MainActor func finish(_ recording: [Float], draft: String) async throws -> String {
        let rest = lock.withLock { taken < recording.count ? Array(recording[taken...]) : [] }
        if !rest.isEmpty { take(rest) }
        lock.withLock { input?.finish() }
        let analyzer = analyzer
        let results = results
        let givingUp = Task { [weak self] in
            try await Task.sleep(for: Self.longestFinish)
            self?.lock.withLock { self?.gaveUp = true }
            await analyzer?.cancelAndFinishNow()
            results?.cancel()
        }
        defer { givingUp.cancel() }
        do {
            try await analyzer?.finalizeAndFinishThroughEndOfInput()
            guard lock.withLock({ taken > 0 }) else {
                results?.cancel()
                return ""
            }
            try await results?.value
        } catch {
            guard lock.withLock({ gaveUp }) else { throw error }
        }
        return Self.joined(settled, volatile)
    }

    func cancel() {
        cancelled = true
        lock.withLock { input?.finish() }
        results?.cancel()
        let analyzer = analyzer
        Task { await analyzer?.cancelAndFinishNow() }
    }

    private static func joined(_ first: String, _ second: String) -> String {
        let first = first.trimmingCharacters(in: .whitespaces)
        let second = second.trimmingCharacters(in: .whitespaces)
        guard !first.isEmpty, !second.isEmpty else { return first + second }
        return first + " " + second
    }
}

/// Whisper with WhisperKit, on this device, before the system had a recognizer: it writes out the
/// whole recording again at each pause in the speech, for the composer to show what was said as
/// it is said, and once more at the end.
final class WhisperVoiceEngine: VoiceEngine {
    let polishes = false
    var onText: ((String) -> Void)?
    private let whisper: WhisperEngine
    private let folder: String
    private var options: WhisperEngine.Options
    private let live: Bool
    private let hints: () async -> [String]
    private let progress: () -> (samples: [Float], spoken: Int)
    private var listening: Task<Void, Never>?

    init(
        whisper: WhisperEngine, folder: String, options: WhisperEngine.Options, live: Bool, hints: @escaping () async -> [String],
        progress: @escaping () -> (samples: [Float], spoken: Int)
    ) {
        self.whisper = whisper
        self.folder = folder
        self.options = options
        self.live = live
        self.hints = hints
        self.progress = progress
    }

    @MainActor func start() async throws {
        options.hints = await hints()
        guard live else { return }
        listening = Task { @MainActor [weak self] in await self?.listen() }
    }

    func take(_ samples: [Float]) {}

    @MainActor private func listen() async {
        try? await whisper.load(folder)
        var written = 0
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(150))
            let (samples, spoken) = progress()
            guard !Task.isCancelled, DictationModel.writesAgain(recorded: samples.count, spoken: spoken, written: written) else { continue }
            written = samples.count
            let text = (try? await whisper.transcribe(samples, folder: folder, options: options)) ?? ""
            guard !Task.isCancelled, !text.isEmpty else { continue }
            onText?(text)
        }
    }

    @MainActor func finish(_ recording: [Float], draft: String) async throws -> String {
        listening?.cancel()
        return try await whisper.transcribe(recording, folder: folder, options: options)
    }

    func cancel() {
        listening?.cancel()
    }
}

/// A session of the core, which sends the recording to a server's model or to a cloud provider
/// a tenth of a second at a time and answers with the text, polished.
final class CoreVoiceEngine: VoiceEngine {
    let polishes = true
    var onText: ((String) -> Void)?
    private weak var store: AppStore?
    private let fields: JSON
    private(set) var session: String?
    private let lock = NSLock()
    private var waiting: [Float] = []
    private var sending: Timer?
    /// Cancelled before the server started the session, which is let go once it does.
    private var cancelled = false

    /// `fields` are `voice_start`'s beyond the sample rate: the target and the project.
    init(store: AppStore, fields: JSON) {
        self.store = store
        self.fields = fields
    }

    @MainActor func start() async throws {
        var fields = fields
        fields["sample_rate"] = Int(DictationRecorder.sampleRate)
        let value = try await store?.ask("voice_start", fields) ?? [:]
        guard !cancelled else {
            store?.core.send("voice_cancel", ["session": value.string("session")])
            throw CancellationError()
        }
        session = value.string("session")
        store?.dictation.sessions[value.string("session")] = self
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in self?.send() }
        RunLoop.main.add(timer, forMode: .common)
        sending = timer
    }

    func take(_ samples: [Float]) {
        lock.withLock { waiting.append(contentsOf: samples) }
    }

    private func send() {
        let samples = lock.withLock {
            defer { waiting = [] }
            return waiting
        }
        guard let session, !samples.isEmpty else { return }
        store?.core.send("voice_audio", ["session": session, "pcm": DictationRecorder.pcm16(samples).base64EncodedString()])
    }

    @MainActor func finish(_ recording: [Float], draft: String) async throws -> String {
        sending?.invalidate()
        send()
        guard let session else { return "" }
        defer { store?.dictation.sessions[session] = nil }
        let value = try await store?.ask("voice_finish", ["session": session, "draft": draft]) ?? [:]
        if let notice = value.optionalString("notice") { store?.showNotice(notice) }
        return value.string("text")
    }

    func cancel() {
        cancelled = true
        sending?.invalidate()
        guard let session else { return }
        store?.dictation.sessions[session] = nil
        store?.core.send("voice_cancel", ["session": session])
    }

    func skipCleanup() {
        guard let session else { return }
        store?.core.send("voice_skip_cleanup", ["session": session])
    }
}

/// Whisper, with WhisperKit on the Neural Engine, loaded while it is used.
actor WhisperEngine {
    struct Options {
        /// Nil detects the language.
        var language: String?
        var translate = false
        var hints: [String] = []
        /// Writes nothing for a recording without speech, which Whisper would fill with words it imagines.
        var skipSilence = true
    }

    private var loading: (folder: String, task: Task<WhisperKit, Error>)?
    /// The transcription that runs, which the next waits for: WhisperKit takes one at a time.
    private var running: Task<String, Error>?

    /// The model, loaded once however many ask for it meanwhile.
    @discardableResult
    func load(_ folder: String) async throws -> WhisperKit {
        if let loading, loading.folder == folder { return try await loading.task.value }
        let task = Task {
            let config = WhisperKitConfig(modelFolder: folder, verbose: false, logLevel: .error, prewarm: true, load: true, download: false)
            return try await WhisperKit(config)
        }
        loading = (folder, task)
        do {
            return try await task.value
        } catch {
            loading = nil
            throw error
        }
    }

    func transcribe(_ samples: [Float], folder: String, options: Options) async throws -> String {
        guard !options.skipSilence || !Self.silent(samples) else { return "" }
        let before = running
        let task = Task {
            _ = try? await before?.value
            let kit = try await self.load(folder)
            var decoding = DecodingOptions(
                task: options.translate ? .translate : .transcribe, language: options.language, temperatureFallbackCount: 3, usePrefillPrompt: true,
                detectLanguage: options.language == nil, skipSpecialTokens: true, withoutTimestamps: true, chunkingStrategy: .vad
            )
            if let tokenizer = kit.tokenizer, !options.hints.isEmpty {
                decoding.promptTokens = tokenizer.encode(text: " " + options.hints.joined(separator: ", ")).filter { $0 < tokenizer.specialTokens.specialTokenBegin }
            }
            let results = try await kit.transcribe(audioArray: samples, decodeOptions: decoding)
            return Self.clean(results.map(\.text).joined(separator: " "))
        }
        running = task
        return try await task.value
    }

    func unload() async {
        guard let loading else { return }
        self.loading = nil
        await (try? loading.task.value)?.unloadModels()
    }

    /// Nothing above a whisper.
    static func silent(_ samples: [Float]) -> Bool {
        let window = 320
        return !stride(from: 0, to: samples.count, by: window).contains { start in
            let chunk = samples[start..<min(start + window, samples.count)]
            let power = chunk.reduce(0) { $0 + $1 * $1 } / Float(chunk.count)
            return power.squareRoot() > 0.01
        }
    }

    /// Whisper's text without what it writes for sounds that aren't words, like `[BLANK_AUDIO]`.
    static func clean(_ text: String) -> String {
        var out = ""
        var depth = 0
        for character in text {
            switch character {
            case "[": depth += 1
            case "]" where depth > 0: depth -= 1
            default: if depth == 0 { out.append(character) }
            }
        }
        return out.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}

extension AppStore {
    /// Sends a command and waits for its answer.
    @MainActor func ask(_ type: String, _ fields: JSON) async throws -> JSON {
        try await withCheckedThrowingContinuation { continuation in
            core.send(type, fields) { result in continuation.resume(with: result.mapError { $0 as Error }) }
        }
    }
}
