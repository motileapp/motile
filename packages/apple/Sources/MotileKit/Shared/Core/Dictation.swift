import AVFoundation
import Foundation
import Observation
import WhisperKit

/// What dictation needs before it records where its audio goes.
enum DictationNeed: Equatable {
    case ready
    /// Its model or the system's speech model has to be downloaded, of this size when known.
    case download(String?)
    case downloading(Double)
    /// Core ML is making the downloaded model ready for this device, which it does once.
    case preparing
    case failed(String?)
    /// The server isn't connected.
    case offline
    /// The server has no voice, or the provider no key.
    case unavailable
    /// The voice language isn't one this device writes out.
    case unsupported
}

/// Dictation in the composer: where its audio goes, what that needs first, then recording what is
/// said and writing it into the draft it was started from.
@Observable
final class DictationModel {
    enum Phase: Equatable {
        case recording, transcribing
        /// The finished text is being cleaned up, which Skip leaves out.
        case cleaning
    }

    /// What letting go of the held microphone does, by where the finger is.
    enum Hold: Equatable {
        case send, stop, cancel
    }

    /// The levels the wave keeps, newest last.
    static let levelCount = 240
    /// A recording stops by itself after this long, as Stop does.
    static let longest: Duration = .seconds(300)
    /// A shortcut or the microphone held this long dictates until it is let go.
    static let hold: TimeInterval = 0.3
    /// Cancelling starts at least this far above where stopping does, so a short composer still has room to stop.
    static let fingerHeight: CGFloat = 44
    /// A pause this long after new speech writes out the whole recording again, for the composer
    /// to show what was said as it is said.
    private static let pause = 11_200
    /// Speech that goes on this long without a pause is written out anyway.
    private static let unbroken = 64_000
    /// Less new speech than this waits for more.
    private static let least = 12_800
    /// How long Whisper stays in memory after it was last used.
    private static let idle: Duration = .seconds(180)

    /// The system writes out what is said on this device.
    static var systemRecognizer: Bool {
        if #available(macOS 26, iOS 26, *) { return true }
        return false
    }

    /// Without the system's recognizer, this device runs Whisper itself: an A15 or an M2, or later.
    static let runsWhisper = WhisperKit.recommendedModels().supported.contains("openai_whisper-large-v3-v20240930_turbo_632MB")

    @ObservationIgnored weak var store: AppStore?
    private(set) var settings = VoiceSettings()
    /// This device's Whisper models, from the core.
    private(set) var deviceModels: VoiceModels?
    private(set) var serverModels: [String: VoiceModels] = [:]
    private(set) var providers: [String: [VoiceProvider]] = [:]
    var projectWords: [String: [VoiceWord]] = [:]
    /// The system's speech model for the voice language, and its download.
    private(set) var systemStatus: SystemStatus = .unknown
    private(set) var systemDownload: Double?
    private(set) var systemError: String?
    /// Core ML is making the downloaded model ready for this device, which it does once.
    private(set) var preparing = false
    /// What dictation needed just became ready, which the sidebar says for a moment.
    private(set) var justReady = false
    /// The composer whose microphone shows what dictation needs first.
    var offered: ComposerScope?
    private(set) var scope: ComposerScope?
    /// The draft it writes into: the thread's or side chat's it started in, wherever the composer goes since.
    private(set) var key: String?
    /// The project whose dictionary it uses, and whose server cleans it up.
    @ObservationIgnored private var project: JSON?
    private(set) var phase: Phase?
    private(set) var levels: [Float] = []
    private(set) var startedAt = Date()
    /// When the newest level came, which the wave scrolls by, and when the recording stopped.
    private(set) var lastLevelAt = Date()
    private(set) var stoppedAt: Date?
    /// What it heard so far, before it is written into the draft.
    private(set) var heard = ""
    /// The microphone is held past a tap, and what letting it go does.
    private(set) var hold: Hold?
    let microphoneTest = MicrophoneTest()
    private(set) var modelTest: ModelTest?

    enum SystemStatus: Equatable {
        case unknown, unsupported, missing, downloading, installed
    }

    enum ModelTest: Equatable {
        case recording(Date), transcribing, heard(String), failed(String)
    }

    @ObservationIgnored var sessions: [String: CoreVoiceEngine] = [:]
    @ObservationIgnored private let recorder = DictationRecorder()
    @ObservationIgnored private let whisper = WhisperEngine()
    @ObservationIgnored private var engine: VoiceEngine?
    @ObservationIgnored private var starting: Task<Void, Error>?
    @ObservationIgnored private var unloading: Task<Void, Never>?
    @ObservationIgnored private var installing: Task<Void, Never>?
    @ObservationIgnored private var capping: Task<Void, Never>?
    /// Which recording the work under way belongs to; a later one drops what an earlier one finishes.
    @ObservationIgnored private var run = 0
    /// What was written out, waiting for its cleanup, which Skip inserts as it is.
    @ObservationIgnored private var raw: (text: String, send: Bool)?
    /// When the shortcut that started it went down, while it is held.
    private var shortcutDown: Date?
    /// The held shortcut sends what it wrote out once it is let go.
    @ObservationIgnored private var shortcutSends = false
    /// When the microphone went down, and whether letting it go stops what was recording before.
    private var micDown: (at: Date, stops: Bool)?
    /// When the press the view last drew held went down.
    @ObservationIgnored private var micSeen: Date?
    /// A start waits for the microphone to be allowed.
    @ObservationIgnored private var startPending = false
    /// The held shortcut was let go while the start waited, which drops it.
    @ObservationIgnored private var letGoEarly = false
    @ObservationIgnored private var testRecorder = DictationRecorder()
    @ObservationIgnored private var testEngine: VoiceEngine?

    // MARK: Where the audio goes

    /// This device writes out what is said, by the system or with Whisper.
    var deviceAvailable: Bool {
        Self.systemRecognizer || (Self.runsWhisper && deviceModels?.supported == true)
    }

    /// Where the audio goes: the user's choice, else this device where it can.
    var target: VoiceTarget? {
        settings.target ?? (deviceAvailable ? .device : nil)
    }

    /// The microphone shows wherever dictation could go.
    var available: Bool {
        deviceAvailable || serverModels.values.contains(where: \.supported) || providers.values.contains { $0.contains(where: \.configured) }
    }

    /// The servers whose own models write out what is said.
    var voiceServers: [Server] {
        store?.servers.filter { serverModels[$0.id]?.supported == true } ?? []
    }

    func models(of machine: String?) -> VoiceModels? {
        machine.map { serverModels[$0] } ?? deviceModels
    }

    func providers(of server: String) -> [VoiceProvider] { providers[server] ?? [] }

    func name(of target: VoiceTarget) -> String {
        switch target {
        case .device: "This \(Platform.device)"
        case .server(let server): serverName(server)
        case .cloud(let server, let provider): "\(VoiceProvider.name(provider)) on \(serverName(server))"
        }
    }

    func serverName(_ id: String) -> String {
        store?.servers.first { $0.id == id }?.name ?? "the server"
    }

    /// The local model `target` runs: this device's Whisper or a server's.
    private func localModels(_ target: VoiceTarget) -> (machine: String?, models: VoiceModels?)? {
        switch target {
        case .device: Self.systemRecognizer ? nil : (nil, deviceModels)
        case .server(let server): (server, serverModels[server])
        case .cloud: nil
        }
    }

    /// What dictation needs before it records to `target`.
    func need(_ target: VoiceTarget? = nil) -> DictationNeed {
        guard let target = target ?? self.target else { return .unavailable }
        if let server = target.server, store?.servers.first(where: { $0.id == server })?.state != .connected { return .offline }
        if case .cloud(let server, let provider) = target {
            return providers(of: server).first { $0.id == provider }?.configured == true ? .ready : .unavailable
        }
        guard let local = localModels(target) else { return systemNeed }
        let models = local.models
        guard let models, models.supported, let model = models.preferred else { return .unavailable }
        switch model.status {
        case .ready: return preparing && target == .device ? .preparing : .ready
        case .downloading: return .downloading(model.fraction)
        case .failed: return .failed(model.error)
        case .missing: return .download(model.size > 0 ? model.sizeText : nil)
        }
    }

    private var systemNeed: DictationNeed {
        if let systemDownload { return .downloading(systemDownload) }
        if let systemError { return .failed(systemError) }
        switch systemStatus {
        case .installed: return .ready
        case .unsupported: return .unsupported
        case .downloading: return .downloading(0)
        case .unknown, .missing: return .download(nil)
        }
    }

    /// Downloads what `target` needs: the system's speech model or the Whisper model.
    func download(_ target: VoiceTarget? = nil) {
        guard let target = target ?? self.target else { return }
        offered = nil
        if settings.target == nil { store?.setVoiceTarget(target) }
        guard let local = localModels(target) else { return installSystemModel() }
        guard let model = local.models?.preferred else { return }
        store?.voiceModelCommand("voice_model_download", machine: local.machine, ["model": model.id])
    }

    func cancelDownload(_ target: VoiceTarget? = nil) {
        guard let target = target ?? self.target else { return }
        guard let local = localModels(target) else {
            installing?.cancel()
            return
        }
        guard let model = local.models?.downloading ?? local.models?.preferred else { return }
        store?.voiceModelCommand("voice_model_cancel", machine: local.machine, ["model": model.id])
    }

    /// Removes the Whisper model where the audio goes.
    func removeModel() {
        cancel()
        guard let target, let local = localModels(target), let model = local.models?.preferred else { return }
        store?.voiceModelCommand("voice_model_remove", machine: local.machine, ["model": model.id])
    }

    /// Asks the system how its speech model for the voice language stands, then does `then`.
    func readSystemStatus(then: (() -> Void)? = nil) {
        guard #available(macOS 26, iOS 26, *), systemDownload == nil else { return }
        let language = settings.language
        Task { @MainActor in
            let status = await SpeechEngine.status(for: language)
            guard language == settings.language, systemDownload == nil else { return }
            systemStatus = switch status {
            case .installed: .installed
            case .downloading: .downloading
            case .supported: .missing
            default: .unsupported
            }
            then?()
        }
    }

    private func installSystemModel() {
        guard #available(macOS 26, iOS 26, *), installing == nil else { return }
        let language = settings.language
        systemError = nil
        systemDownload = 0
        installing = Task { @MainActor in
            do {
                try await SpeechEngine.install(language) { [weak self] fraction in
                    guard self?.systemDownload != nil else { return }
                    self?.systemDownload = fraction
                }
                systemDownload = nil
                installing = nil
                systemStatus = .installed
                announceReady()
            } catch {
                systemDownload = nil
                installing = nil
                systemError = Task.isCancelled ? nil : error.localizedDescription
                readSystemStatus()
            }
        }
    }

    // MARK: What the core says

    func received(settings: VoiceSettings) {
        let languageChanged = settings.language != self.settings.language
        self.settings = settings
        if languageChanged || systemStatus == .unknown { readSystemStatus() }
    }

    func received(models: VoiceModels, machine: String?) {
        guard let machine else {
            let downloaded = deviceModels?.preferred?.status == .downloading
            deviceModels = models
            guard !Self.systemRecognizer, let model = models.preferred, model.status == .ready, let path = model.path, !preparing else { return }
            if downloaded || UserDefaults.standard.string(forKey: Self.preparedKey(path)) != Self.system { prepare(path) }
            return
        }
        let downloaded = serverModels[machine]?.preferred?.status == .downloading
        serverModels[machine] = models
        if downloaded, models.preferred?.status == .ready { announceReady() }
    }

    func received(providers: [VoiceProvider], server: String) {
        self.providers[server] = providers
    }

    func received(text: String, session: String) {
        sessions[session]?.onText?(text)
    }

    /// The core finishing the dictation started cleaning up what it wrote out, which Skip leaves out.
    func received(cleaningUp: Bool, session: String) {
        guard cleaningUp, phase == .transcribing, let current = sessions[session], (engine as? CoreVoiceEngine) === current else { return }
        phase = .cleaning
    }

    static func wordsKey(server: String, project: String) -> String { "\(server)/\(project)" }

    // MARK: Recording

    var busy: Bool { phase != nil }

    /// It records or writes out in the composer it started in, which still shows its draft.
    var shown: Bool { scope.map { phase(in: $0) != nil } ?? false }

    func phase(in scope: ComposerScope) -> Phase? {
        self.scope == scope && key == store?.composerKey(scope) ? phase : nil
    }

    /// The composer of `scope` goes to another draft: what it records stops and is written into
    /// the draft it started in.
    func left(_ scope: ComposerScope) {
        guard self.scope == scope, phase == .recording else { return }
        stop()
    }

    /// What it heard, as it follows the draft of `scope`.
    func pending(in scope: ComposerScope) -> String {
        guard phase(in: scope) != nil, !heard.isEmpty, let store else { return "" }
        return Self.joining(heard, after: store.draft(scope))
    }

    static func joining(_ text: String, after draft: String) -> String {
        draft.isEmpty || draft.last?.isWhitespace == true ? text : " " + text
    }

    /// Records when dictation is ready, and otherwise offers what it needs first.
    func pressed(in scope: ComposerScope) {
        guard !busy else { return }
        if #available(macOS 26, iOS 26, *), target == .device, systemStatus == .unknown {
            return readSystemStatus { [weak self] in self?.pressed(in: scope) }
        }
        guard let target, need(target) == .ready else {
            if target == .device { readSystemStatus() }
            offered = scope
            return
        }
        if settings.target == nil {
            store?.setVoiceTarget(target)
            settings.target = target
        }
        startPending = true
        Task { @MainActor in await start(in: scope, to: target) }
    }

    /// The first use: records to `target` from now on, and now.
    func choose(_ target: VoiceTarget, startIn scope: ComposerScope) {
        offered = nil
        store?.setVoiceTarget(target)
        settings.target = target
        guard need(target) == .ready else { return download(target) }
        Task { @MainActor in await start(in: scope, to: target) }
    }

    /// A dictation shortcut went down: starts, or stops what it started, and sends it with `sends`.
    func shortcutPressed(in scope: ComposerScope, sends: Bool = false) {
        guard !busy else {
            if phase == .recording { stop(send: sends) }
            return
        }
        shortcutSends = sends
        pressed(in: scope)
    }

    /// The keys of the shortcut that just started dictating are down, so a hold records until they
    /// are let go.
    func shortcutHeld() {
        guard settings.shortcutMode != .toggle, startPending else { return }
        shortcutDown = Date()
    }

    /// The shortcut is held past a tap, and records until it is let go.
    var keysHeld: Bool { shortcutDown != nil && hold != nil && micDown == nil }

    /// Esc while the shortcut that started dictating is held drops what it heard, and letting go then
    /// does nothing. Whether it did.
    @discardableResult func shortcutCancelled() -> Bool {
        guard shortcutDown != nil, busy else { return false }
        shortcutDown = nil
        cancel()
        return true
    }

    /// The shortcut that started the recording, once held past a tap, says what letting it go does.
    private func armShortcut() {
        guard let down = shortcutDown else { return }
        let wait = settings.shortcutMode == .hold ? 0 : max(0, Self.hold - Date().timeIntervalSince(down))
        let sends = shortcutSends
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(wait))
            guard let self, self.shortcutDown == down, self.phase == .recording, self.hold == nil, self.micDown == nil else { return }
            self.hold = sends ? .send : .stop
        }
    }

    /// The dictation shortcut was let go: a hold stops the recording it started. Letting go because
    /// the app lost the keys only stops, never sends.
    func shortcutReleased(focusLost: Bool = false) {
        guard let down = shortcutDown else { return }
        shortcutDown = nil
        guard settings.shortcutMode == .hold || hold != nil || Date().timeIntervalSince(down) >= Self.hold else { return }
        if startPending { letGoEarly = true }
        stop(send: shortcutSends && !focusLost)
    }

    // MARK: Holding the microphone

    /// The microphone went down: it records at once, and held past a tap it records until it is let go.
    /// While it records, the press is the tap that stops it.
    func micPressed(in scope: ComposerScope) {
        guard phase(in: scope) == nil else {
            micDown = phase == .recording ? (Date(), true) : nil
            return
        }
        guard !busy else { return }
        pressed(in: scope)
        guard startPending || phase == .recording else { return }
        let down = Date()
        micDown = (down, false)
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(Self.hold))
            guard let self, self.micDown?.at == down, self.phase == .recording, self.hold == nil else { return }
            guard self.micSeen == down else { return self.micReleased(cancelled: true) }
            self.hold = .send
        }
    }

    /// The view drew the microphone held. A press it never drew was taken away by the system before
    /// it could, and lets go as a tap rather than holding with no finger down.
    func micDrawnHeld() {
        micSeen = micDown?.at
    }

    /// The finger holding the microphone moved to where letting go does `zone`. Leaving the row holds at once.
    func micMoved(to zone: Hold) {
        guard let down = micDown, !down.stops, phase == .recording, hold != nil || zone != .send else { return }
        hold = zone
    }

    /// The microphone or the shortcut is down on a press that started recording, which a release
    /// leaves recording or a hold ends.
    var pressing: Bool { micDown?.stops == false || shortcutDown != nil }

    /// The microphone was let go: a tap goes on recording, a hold does what the finger's place says.
    /// A touch the system took away never sends: it only stops.
    func micReleased(cancelled: Bool = false) {
        guard let down = micDown else { return }
        micDown = nil
        let held = hold
        hold = nil
        if down.stops { return stop() }
        switch held {
        case nil: break
        case .send: stop(send: !cancelled)
        case .stop: stop()
        case .cancel: cancel()
        }
    }

    /// What letting go does with the finger at `y` in the composer, whose top is 0: above the row
    /// it stops, above the composer it drops what it heard.
    static func holdZone(at y: CGFloat, rowTop: CGFloat) -> Hold {
        if y < min(0, rowTop - fingerHeight) { return .cancel }
        return y < rowTop ? .stop : .send
    }

    /// Stops recording and writes out what was said into the draft, then sends it with `send`.
    func stop(send: Bool = false) {
        guard phase == .recording, let scope, let engine else { return }
        hold = nil
        let recording = recorder.stop()
        guard !recording.isEmpty else {
            engine.cancel()
            return finish()
        }
        capping?.cancel()
        stoppedAt = Date()
        phase = .transcribing
        let run = run
        let starting = starting
        let draft = written(in: scope)
        Task { @MainActor in
            do {
                try await starting?.value
                var text = try await engine.finish(recording, draft: draft)
                guard self.run == run else { return }
                if !engine.polishes, !text.isEmpty {
                    raw = (text, send)
                    if settings.cleanup && cleanupServer(of: project) { phase = .cleaning }
                    text = (try? await polish(text, draft: draft)) ?? text
                    guard self.run == run, raw != nil else { return }
                    raw = nil
                }
                done(text, in: scope, send: send)
            } catch {
                guard self.run == run else { return }
                finish()
                store?.errorMessage = "Dictation didn’t work: \(error.localizedDescription)"
            }
        }
    }

    /// Leaves the cleanup out and inserts what was written out as it is.
    func skipCleanup() {
        guard phase == .cleaning, let scope else { return }
        guard let raw else { return engine?.skipCleanup() ?? () }
        self.raw = nil
        done(raw.text, in: scope, send: raw.send)
    }

    /// Drops what is being recorded or written out.
    func cancel() {
        guard busy else { return }
        if phase == .recording { _ = recorder.stop() }
        engine?.cancel()
        finish()
    }

    private func done(_ text: String, in scope: ComposerScope, send: Bool) {
        let here = phase(in: scope) != nil
        heard = ""
        insert(text, in: scope)
        finish()
        if send, here, !text.isEmpty { store?.send(in: scope) }
        unloadLater()
    }

    @MainActor private func start(in scope: ComposerScope, to target: VoiceTarget) async {
        let allowed = await Self.allowMicrophone()
        startPending = false
        guard allowed else {
            letGoEarly = false
            store?.errorMessage = Self.microphoneRefused
            return
        }
        guard !busy, let store else { return }
        guard let engine = engine(for: target, in: scope, raw: false, recorder: recorder) else { return }
        levels = []
        heard = ""
        run += 1
        let run = run
        self.engine = engine
        self.scope = scope
        key = store.composerKey(scope)
        project = self.project(in: scope)
        startedAt = Date()
        lastLevelAt = startedAt
        stoppedAt = nil
        phase = .recording
        armShortcut()
        unloading?.cancel()
        recorder.start(microphones: settings.microphones) { [weak self] level in
            self?.heard(level)
        } opened: { [weak self] error in
            guard let self, let error, self.run == run else { return }
            self.cancel()
            store.errorMessage = "The microphone couldn’t start: \(error.localizedDescription)"
        } lost: { [weak self] error in
            guard let self, self.run == run, self.phase == .recording else { return }
            self.stop()
            store.errorMessage = "The microphone stopped: \(error.localizedDescription)"
        }
        engine.onText = { [weak self] text in
            guard let self, self.run == run, self.phase == .recording else { return }
            self.heard = text
        }
        let recorder = recorder
        starting = Task { @MainActor [weak self] in
            try await engine.start()
            guard self?.run == run else { return }
            recorder.feed { engine.take($0) }
        }
        Task { @MainActor in
            do {
                try await starting?.value
            } catch {
                guard self.run == run, phase == .recording else { return }
                cancel()
                store.errorMessage = "Dictation couldn’t start: \(error.localizedDescription)"
            }
        }
        capping = Task { @MainActor [weak self] in
            try? await Task.sleep(for: Self.longest)
            guard !Task.isCancelled, self?.run == run else { return }
            self?.stop()
        }
        if letGoEarly {
            letGoEarly = false
            cancel()
        }
    }

    /// What writes out the recording for `target`. `raw` leaves out the dictionary's hints.
    @MainActor private func engine(for target: VoiceTarget, in scope: ComposerScope?, raw: Bool, recorder: DictationRecorder) -> VoiceEngine? {
        guard let store else { return nil }
        let project = scope.flatMap { self.project(in: $0) }
        switch target {
        case .device:
            if #available(macOS 26, iOS 26, *) {
                return SpeechEngine(language: settings.language) { [weak self] in
                    raw ? [] : await self?.hints(project) ?? []
                }
            }
            guard let path = deviceModels?.preferred?.path else { return nil }
            let options = WhisperEngine.Options(
                language: settings.language == "auto" ? nil : VoiceLanguage.code(settings.language), translate: settings.translate,
                skipSilence: settings.skipSilence
            )
            return WhisperVoiceEngine(
                whisper: whisper, folder: path, options: options, live: deviceModels?.streaming != false,
                hints: { [weak self] in raw ? [] : await self?.hints(project) ?? [] },
                progress: { [weak recorder] in recorder?.progress ?? ([], 0) }
            )
        case .server, .cloud:
            var fields: JSON = ["target": target.json, "raw": raw]
            if let project { fields["project"] = project }
            return CoreVoiceEngine(store: store, fields: fields)
        }
    }

    /// The project the composer of `scope` is in, whose dictionary dictation uses.
    func project(in scope: ComposerScope) -> JSON? {
        guard let project = store?.composerProject(scope), !project.noProject else { return nil }
        return ["server": project.serverID, "project": project.id]
    }

    /// A connected server can clean up what is dictated in `scope`: the project's, else the one
    /// the audio goes to, else any that takes dictations.
    func cleanupServer(in scope: ComposerScope?) -> Bool {
        cleanupServer(of: scope.flatMap { project(in: $0) })
    }

    private func cleanupServer(of project: JSON?) -> Bool {
        let takes = { (id: String) in
            self.serverModels[id] != nil && self.store?.servers.first { $0.id == id }?.state == .connected
        }
        guard let named = project?.optionalString("server") ?? target?.server else { return serverModels.keys.contains(where: takes) }
        return takes(named)
    }

    /// The dictionary's terms, for a recognizer that takes hints.
    @MainActor private func hints(_ project: JSON?) async -> [String] {
        var fields: JSON = [:]
        if let project { fields["project"] = project }
        return (try? await store?.ask("voice_hints", fields))?.strings("terms") ?? []
    }

    /// The dictionary, the fillers and, if on, the cleanup, done by the core, which says when the
    /// cleanup didn't work.
    @MainActor private func polish(_ text: String, draft: String) async throws -> String {
        guard let store else { return text }
        var fields: JSON = ["text": text, "draft": draft]
        if let project { fields["project"] = project }
        let value = try await store.ask("voice_polish", fields)
        if let notice = value.optionalString("notice") { store.showNotice(notice) }
        return value.string("text")
    }

    /// Whether to write out the recording again: new speech came since the last time, and it paused
    /// or went on long enough.
    static func writesAgain(recorded: Int, spoken: Int, written: Int) -> Bool {
        let new = recorded - written
        guard spoken > written, new >= least else { return false }
        return recorded - spoken >= pause || new >= unbroken
    }

    private func heard(_ level: Float) {
        guard phase == .recording else { return }
        if levels.count >= Self.levelCount { levels.removeFirst() }
        levels.append(level)
        lastLevelAt = Date()
    }

    private func finish() {
        run += 1
        hold = nil
        micDown = nil
        shortcutDown = nil
        capping?.cancel()
        starting = nil
        engine = nil
        raw = nil
        phase = nil
        scope = nil
        key = nil
        project = nil
        heard = ""
    }

    /// What is written in the draft it writes into.
    private func written(in scope: ComposerScope) -> String {
        guard let store, let key, key != store.composerKey(scope) else { return store?.draft(scope) ?? "" }
        return store.drafts[key] ?? ""
    }

    private func insert(_ text: String, in scope: ComposerScope) {
        guard let store, !text.isEmpty else { return }
        let draft = written(in: scope)
        let joined = draft + Self.joining(text, after: draft)
        guard let key, key != store.composerKey(scope) else { return store.setDraft(joined, in: scope) }
        store.setText(joined, for: key)
    }

    // MARK: Testing

    /// Records until `stopModelTest`, then shows what the chosen destination wrote out, without
    /// the dictionary or the cleanup.
    @MainActor func startModelTest() async {
        guard testEngine == nil, let target, need(target) == .ready else { return }
        guard await Self.allowMicrophone() else { return modelTest = .failed(Self.microphoneRefused) }
        let recorder = DictationRecorder()
        guard testEngine == nil, let engine = engine(for: target, in: nil, raw: true, recorder: recorder) else { return }
        testRecorder = recorder
        testEngine = engine
        do {
            try await recorder.open(microphones: settings.microphones) { _ in }
            guard testRecorder === recorder, testEngine != nil else { return }
            modelTest = .recording(Date())
            try await engine.start()
            recorder.feed { engine.take($0) }
        } catch {
            _ = recorder.stop()
            guard testRecorder === recorder, testEngine != nil else { return }
            testEngine = nil
            modelTest = .failed(error.localizedDescription)
        }
    }

    @MainActor func stopModelTest() async {
        guard modelTest?.recording != nil, let engine = testEngine else { return }
        let recording = testRecorder.stop()
        modelTest = .transcribing
        do {
            let text = try await engine.finish(recording, draft: "")
            modelTest = .heard(text)
        } catch {
            modelTest = .failed(error.localizedDescription)
        }
        testEngine = nil
    }

    func endModelTest() {
        if testEngine != nil, modelTest != .transcribing { _ = testRecorder.stop() }
        testEngine?.cancel()
        testEngine = nil
        modelTest = nil
    }

    // MARK: Whisper on this device

    /// The system Core ML last made the model ready on. It does so again after the system updates.
    private static func preparedKey(_ path: String) -> String { "dictation.prepared.\((path as NSString).lastPathComponent)" }
    private static let system = ProcessInfo.processInfo.operatingSystemVersionString

    /// Loads the model after its download or a system update, which has Core ML make it ready for this device.
    private func prepare(_ path: String) {
        preparing = true
        Task { @MainActor in
            do {
                try await whisper.load(path)
                UserDefaults.standard.set(Self.system, forKey: Self.preparedKey(path))
            } catch {
                store?.errorMessage = "Dictation couldn’t get ready: \(error.localizedDescription)"
            }
            preparing = false
            announceReady()
            unloadLater()
        }
    }

    private func announceReady() {
        justReady = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(4))
            justReady = false
        }
    }

    private func unloadLater() {
        unloading?.cancel()
        let idle = deviceModels.map { Duration.seconds($0.idleUnloadSecs) } ?? Self.idle
        unloading = Task { [whisper] in
            try? await Task.sleep(for: idle)
            guard !Task.isCancelled else { return }
            await whisper.unload()
        }
    }

    /// Unloads this device's Whisper now.
    func unloadWhisper() {
        unloading?.cancel()
        Task { await whisper.unload() }
    }

    // MARK: The microphone

    #if os(macOS)
    static let microphoneRefused = "Motile can’t use the microphone. Allow it in System Settings, Privacy & Security, Microphone."
    #else
    static let microphoneRefused = "Motile can’t use the microphone. Allow it in Settings, Motile."
    #endif

    static func allowMicrophone() async -> Bool {
        guard DictationRecorder.standIn == nil else { return true }
        #if os(macOS)
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: return true
        case .notDetermined: return await AVCaptureDevice.requestAccess(for: .audio)
        default: return false
        }
        #else
        switch AVAudioApplication.shared.recordPermission {
        case .granted: return true
        case .undetermined: return await AVAudioApplication.requestRecordPermission()
        default: return false
        }
        #endif
    }
}

extension DictationModel.ModelTest {
    var recording: Date? {
        guard case .recording(let date) = self else { return nil }
        return date
    }
}
