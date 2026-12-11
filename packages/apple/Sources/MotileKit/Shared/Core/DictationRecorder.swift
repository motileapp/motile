import AVFoundation
import Foundation
import Observation
#if os(macOS)
import CoreAudio
import IOKit
#endif

/// How tall the wave draws each stretch, by the voice it hears rather than the microphone's own
/// level: as loud as the loudest of the last few seconds is a full bar, and the room is a dot. The
/// GPUI app's `WaveScale` and the Android app's are the same.
struct WaveScale {
    /// The room's level in decibels, which follows quieter stretches quickly and slightly louder ones slowly.
    private(set) var floor: Float = -50
    /// The loudest lately in decibels, which falls back by `fall` each level.
    private(set) var peak: Float = -30

    static let lowestFloor: Float = -55
    static let highestFloor: Float = -43
    /// Up to this far above the room's level is still the room.
    static let gate: Float = 6
    /// A full bar is at least this far above the gate, so the room's noise never fills the wave.
    static let span: Float = 12
    /// 2.7 dB a second.
    static let fall: Float = 0.16
    /// How much of the way the room's level goes each level, to a quieter stretch and to one within the gate.
    static let floorFalls: Float = 0.28
    static let floorRises: Float = 0.027

    /// Takes the next stretch, whose loudest is `rms`, and answers with its height from 0 to 1.
    mutating func level(_ rms: Float) -> Float {
        let decibels = 20 * log10(max(rms, 1e-6))
        if decibels < floor {
            floor += (decibels - floor) * Self.floorFalls
        } else if decibels < floor + Self.gate {
            floor += (decibels - floor) * Self.floorRises
        }
        floor = min(Self.highestFloor, max(Self.lowestFloor, floor))
        let gate = floor + Self.gate
        peak = max(decibels, peak - Self.fall, gate + Self.span)
        return min(1, max(0, (decibels - gate) / (peak - gate)))
    }
}

/// Records the microphone as the recognizers hear it: one channel of floats at 16 kHz, with how
/// loud it was every 60 milliseconds or so. The first connected microphone of the kinds the user
/// ranked is used. In the dev apps `MOTILE_DICTATION_INPUT` names an audio file that stands in for
/// the microphone, played as it would be said.
final class DictationRecorder {
    static let standIn = ProcessInfo.processInfo.environment["MOTILE_DICTATION_INPUT"].map(URL.init(fileURLWithPath:))
    static let sampleRate = 16_000.0
    static let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false)!
    /// The samples of each of the wave's levels: 60 milliseconds, `DictationWave.interval`.
    static let stretch = 960

    /// Louder than this is the voice rather than the room.
    private static let voice: Float = 0.02

    /// Opens and closes the microphone, which takes a moment, away from the main thread.
    private let queue = DispatchQueue(label: "app.motile.dictation.microphone", qos: .userInitiated)
    /// The microphone, on `queue` only.
    private var engine: AVAudioEngine?
    /// Hears the engine's input move to another route, on `queue` only.
    private var changes: NSObjectProtocol?
    /// Hears a call or another app take the microphone away, on `queue` only.
    private var interruptions: NSObjectProtocol?
    private var playing: Timer?
    private let lock = NSLock()
    /// Counts the recordings, under the lock: what an earlier one hears is dropped.
    private var generation = 0
    private var samples: [Float] = []
    private var loudest: Float = 0
    private var counted = 0
    private var spoken = 0
    private var scale = WaveScale()
    /// Where each new stretch goes once a recognizer takes it, on the audio's thread.
    private var feeding: (([Float]) -> Void)?

    /// Records from now on. The microphone opens on a queue of its own, so what records shows at
    /// once; `opened` says on the main thread whether it did, and `lost` if it stops hearing later.
    func start(
        microphones: [String] = [], level: @escaping (Float) -> Void, opened: @escaping (Error?) -> Void = { _ in },
        lost: @escaping (Error) -> Void = { _ in }
    ) {
        let mine = lock.withLock {
            samples = []
            samples.reserveCapacity(Int(Self.sampleRate) * 60)
            loudest = 0
            counted = 0
            spoken = 0
            scale = WaveScale()
            feeding = nil
            generation += 1
            return generation
        }
        if let standIn = Self.standIn {
            do {
                try play(standIn, generation: mine, level: level)
                opened(nil)
            } catch {
                opened(error)
            }
            return
        }
        queue.async { [self] in
            var failure: Error?
            if lock.withLock({ generation == mine }) {
                do {
                    try listen(microphones, generation: mine, level: level, lost: lost)
                } catch is CancellationError {
                    close()
                } catch {
                    close()
                    failure = error
                }
            }
            DispatchQueue.main.async { opened(failure) }
        }
    }

    /// Starts recording and waits until the microphone is open.
    @MainActor func open(microphones: [String], level: @escaping (Float) -> Void) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            start(microphones: microphones, level: level, opened: { error in
                guard let error else { return continuation.resume() }
                continuation.resume(throwing: error)
            })
        }
    }

    private func listen(_ microphones: [String], generation mine: Int, level: @escaping (Float) -> Void, lost: @escaping (Error) -> Void) throws {
        let recording = { [self] in lock.withLock { generation == mine } }
        #if os(iOS)
        try VoiceMicrophones.activate(microphones, while: recording)
        do {
            try open(microphones, generation: mine, level: level, lost: lost)
        } catch {
            guard recording(), VoiceMicrophones.preferBuiltIn() else { throw error }
            shut()
            try open(microphones, generation: mine, level: level, lost: lost)
        }
        #else
        try open(microphones, generation: mine, level: level, lost: lost)
        #endif
    }

    /// Opens an engine on the chosen microphone and records from it, on from a new route when the
    /// route changes.
    private func open(_ microphones: [String], generation mine: Int, level: @escaping (Float) -> Void, lost: @escaping (Error) -> Void) throws {
        try current(mine)
        let engine = AVAudioEngine()
        self.engine = engine
        #if os(macOS)
        try VoiceMicrophones.choose(microphones, for: engine.inputNode)
        #endif
        changes = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [weak self] _ in
            self?.queue.async { self?.resume(engine, microphones: microphones, generation: mine, level: level, lost: lost) }
        }
        #if os(iOS)
        interruptions = NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: nil) { [weak self] note in
            guard (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) == .began else { return }
            self?.queue.async { self?.interrupted(engine, generation: mine, lost: lost) }
        }
        #endif
        try tap(engine, generation: mine, level: level)
    }

    /// A call or another app took the microphone, which stops the engine until it gives it back.
    private func interrupted(_ engine: AVAudioEngine, generation mine: Int, lost: @escaping (Error) -> Void) {
        guard self.engine === engine, lock.withLock({ generation == mine }) else { return }
        close()
        let error = NSError(domain: "Dictation", code: 2, userInfo: [NSLocalizedDescriptionKey: "Another app took the microphone."])
        DispatchQueue.main.async { lost(error) }
    }

    /// The microphone went to another route, as a headset connecting does, which stops the engine:
    /// it records on from the new one, or says it lost the microphone.
    private func resume(_ engine: AVAudioEngine, microphones: [String], generation mine: Int, level: @escaping (Float) -> Void, lost: @escaping (Error) -> Void) {
        guard self.engine === engine, lock.withLock({ generation == mine }) else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        do {
            #if os(macOS)
            try VoiceMicrophones.choose(microphones, for: engine.inputNode)
            #endif
            try tap(engine, generation: mine, level: level)
        } catch {
            close()
            guard !(error is CancellationError) else { return }
            DispatchQueue.main.async { lost(error) }
        }
    }

    /// Records what the engine's input hears from now on, once its route is up: a microphone that
    /// has just connected says what it hears only after a moment. The tap takes the format each
    /// buffer comes in, as the route can change before it starts.
    private func tap(_ engine: AVAudioEngine, generation mine: Int, level: @escaping (Float) -> Void) throws {
        let input = engine.inputNode
        let deadline = Date().addingTimeInterval(Self.settling)
        while !Self.hears(input) {
            try current(mine)
            guard Date() < deadline else {
                throw NSError(domain: "Dictation", code: 1, userInfo: [NSLocalizedDescriptionKey: "No microphone answered. Check that one is connected and try again."])
            }
            Thread.sleep(forTimeInterval: 0.05)
        }
        try current(mine)
        let format = Self.format
        var converter: AVAudioConverter?
        input.installTap(onBus: 0, bufferSize: 1024, format: nil) { [weak self] buffer, _ in
            guard buffer.format.sampleRate > 0 else { return }
            if converter?.inputFormat != buffer.format { converter = AVAudioConverter(from: buffer.format, to: format) }
            let frames = AVAudioFrameCount(Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate) + 1
            guard let self, let converter, let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return }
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
            guard let channel = out.floatChannelData?[0] else { return }
            let chunk = Array(UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
            let shown = self.append(chunk, generation: mine)
            guard !shown.isEmpty else { return }
            DispatchQueue.main.async { shown.forEach(level) }
        }
        engine.prepare()
        try engine.start()
    }

    /// Throws once the recording `mine` was stopped, which a microphone that is slow to open outlasts.
    private func current(_ mine: Int) throws {
        guard lock.withLock({ generation == mine }) else { throw CancellationError() }
    }

    private static func hears(_ input: AVAudioInputNode) -> Bool {
        let heard = input.outputFormat(forBus: 0)
        return heard.sampleRate > 0 && heard.channelCount > 0
    }

    /// How long a route that is still coming up is waited for.
    static let settling: TimeInterval = 1.5

    /// Lets the engine go, on `queue`.
    private func shut() {
        if let changes { NotificationCenter.default.removeObserver(changes) }
        if let interruptions { NotificationCenter.default.removeObserver(interruptions) }
        changes = nil
        interruptions = nil
        guard let engine else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        self.engine = nil
    }

    /// Lets the microphone go, on `queue`.
    private func close() {
        shut()
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        try? AVAudioSession.sharedInstance().setCategory(.soloAmbient)
        #endif
    }

    /// Does `work` on the main thread once the microphone of the last recording has been let go.
    func whenClosed(_ work: @escaping () -> Void) {
        queue.async { DispatchQueue.main.async(execute: work) }
    }

    /// What it has recorded so far, and how far into it the voice was last heard.
    var progress: (samples: [Float], spoken: Int) { lock.withLock { (samples, spoken) } }

    /// Hands what was recorded so far to `take`, and from then on each new stretch as it comes.
    func feed(_ take: @escaping ([Float]) -> Void) {
        lock.withLock {
            if !samples.isEmpty { take(samples) }
            feeding = take
        }
    }

    /// Keeps the samples, and answers with how loud each stretch was that the chunk completed.
    private func append(_ chunk: [Float], generation mine: Int) -> [Float] {
        lock.withLock {
            guard generation == mine else { return [] }
            let before = samples.count
            samples.append(contentsOf: chunk)
            feeding?(chunk)
            var shown: [Float] = []
            var start = 0
            while start < chunk.count {
                let end = min(chunk.count, start + Self.stretch - counted)
                let loudness = (chunk[start..<end].reduce(0) { $0 + $1 * $1 } / Float(end - start)).squareRoot()
                if loudness > Self.voice { spoken = before + end }
                loudest = max(loudest, loudness)
                counted += end - start
                start = end
                guard counted == Self.stretch else { continue }
                shown.append(scale.level(loudest))
                loudest = 0
                counted = 0
            }
            return shown
        }
    }

    /// Hands over the file's samples as fast as they would be spoken, a tenth of a second at a time
    /// as a Mac's microphone does.
    private func play(_ file: URL, generation mine: Int, level: @escaping (Float) -> Void) throws {
        let all = try Self.read(file)
        let started = Date()
        let size = Int(Self.sampleRate / 10)
        var at = 0
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
            let due = Int(Date().timeIntervalSince(started) * Self.sampleRate)
            while at + size <= due {
                let chunk = at + size <= all.count ? Array(all[at..<at + size]) : [Float](repeating: 0, count: size)
                at += size
                self?.append(chunk, generation: mine).forEach(level)
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        playing = timer
    }

    /// The file's audio as the recorder records it.
    static func read(_ file: URL) throws -> [Float] {
        let audio = try AVAudioFile(forReading: file)
        guard let read = AVAudioPCMBuffer(pcmFormat: audio.processingFormat, frameCapacity: AVAudioFrameCount(audio.length)),
              let converter = AVAudioConverter(from: audio.processingFormat, to: format) else { return [] }
        try audio.read(into: read)
        let frames = AVAudioFrameCount(Double(read.frameLength) * sampleRate / audio.processingFormat.sampleRate) + 1
        guard let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return [] }
        var given = false
        converter.convert(to: out, error: nil) { _, status in
            guard !given else {
                status.pointee = .endOfStream
                return nil
            }
            given = true
            status.pointee = .haveData
            return read
        }
        guard let channel = out.floatChannelData?[0] else { return [] }
        return Array(UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
    }

    func stop() -> [Float] {
        playing?.invalidate()
        playing = nil
        queue.async { [self] in close() }
        return lock.withLock {
            generation += 1
            feeding = nil
            let recorded = samples
            samples = []
            return recorded
        }
    }

    /// The samples as a buffer of the recorder's format.
    static func buffer(_ samples: [Float]) -> AVAudioPCMBuffer? {
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(max(samples.count, 1))),
              let channel = buffer.floatChannelData?[0] else { return nil }
        samples.withUnsafeBufferPointer { channel.update(from: $0.baseAddress!, count: samples.count) }
        buffer.frameLength = AVAudioFrameCount(samples.count)
        return buffer
    }

    /// The samples as 16-bit little-endian PCM, as the core takes them.
    static func pcm16(_ samples: [Float]) -> Data {
        var data = Data(capacity: samples.count * 2)
        for sample in samples {
            let value = Int16(max(-1, min(1, sample)) * Float(Int16.max)).littleEndian
            withUnsafeBytes(of: value) { data.append(contentsOf: $0) }
        }
        return data
    }
}

/// The microphones the device has, by kind, and using the first of the kinds the user ranked.
enum VoiceMicrophones {
    #if os(macOS)
    /// Points the engine's input at the first connected microphone of the ranked kinds; the
    /// system's choice when none are ranked or connected, unless that is the built-in one of a
    /// closed lid, which records only silence.
    static func choose(_ ranked: [String], for input: AVAudioInputNode) throws {
        guard let unit = input.audioUnit else { return }
        let devices = usableDevices()
        let preferred = defaultInput()
        let rankedDevice = ranked.compactMap(VoiceMicrophone.init).lazy.compactMap { kind in
            let matching = devices.filter { $0.kind == kind }
            return matching.first(where: { $0.id == preferred }) ?? matching.first
        }.first
        let cutOff = lidClosed && preferred.map { kind(of: $0) == .builtIn } != false
        guard let device = rankedDevice ?? (cutOff ? devices.first : nil) else {
            guard cutOff else { return }
            throw NSError(domain: "Dictation", code: 2, userInfo: [NSLocalizedDescriptionKey: lidClosedText])
        }
        var id = device.id
        AudioUnitSetProperty(unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &id, UInt32(MemoryLayout<AudioDeviceID>.size))
    }

    static let lidClosedText = "The Mac’s lid is closed, which turns off its microphone. Open it or connect another microphone."

    /// The kinds of microphone connected now that hear anything.
    static var connected: Set<VoiceMicrophone> { Set(usableDevices().map(\.kind)) }

    /// A laptop's lid is closed, which cuts its built-in microphone off: it is still listed, but records silence.
    static var lidClosed: Bool {
        let root = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPMrootDomain"))
        guard root != 0 else { return false }
        defer { IOObjectRelease(root) }
        let state = IORegistryEntryCreateCFProperty(root, "AppleClamshellState" as CFString, kCFAllocatorDefault, 0)
        return state?.takeRetainedValue() as? Bool ?? false
    }

    private static func usableDevices() -> [(id: AudioDeviceID, kind: VoiceMicrophone)] {
        let devices = inputDevices()
        return lidClosed ? devices.filter { $0.kind != .builtIn } : devices
    }

    private static func inputDevices() -> [(id: AudioDeviceID, kind: VoiceMicrophone)] {
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDevices, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr else { return [] }
        var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &ids) == noErr else { return [] }
        return ids.compactMap { id in
            guard hasInput(id), let kind = kind(of: id) else { return nil }
            return (id, kind)
        }
    }

    private static func hasInput(_ id: AudioDeviceID) -> Bool {
        var address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreams, mScope: kAudioDevicePropertyScopeInput, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        return AudioObjectGetPropertyDataSize(id, &address, 0, nil, &size) == noErr && size > 0
    }

    private static func kind(of id: AudioDeviceID) -> VoiceMicrophone? {
        var address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyTransportType, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var transport: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        guard AudioObjectGetPropertyData(id, &address, 0, nil, &size, &transport) == noErr else { return nil }
        switch transport {
        case kAudioDeviceTransportTypeBuiltIn: return .builtIn
        case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE: return .bluetooth
        case kAudioDeviceTransportTypeUSB, kAudioDeviceTransportTypeFireWire, kAudioDeviceTransportTypeThunderbolt, kAudioDeviceTransportTypePCI,
             kAudioDeviceTransportTypeHDMI, kAudioDeviceTransportTypeDisplayPort, kAudioDeviceTransportTypeAVB:
            return .wired
        default: return nil
        }
    }

    private static func defaultInput() -> AudioDeviceID? {
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var id = AudioDeviceID(0)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &id) == noErr else { return nil }
        return id
    }
    #else
    /// Sets the session up to record, with the first connected microphone of the ranked kinds as
    /// its input; the system's choice when none are ranked or connected. It waits for the route to
    /// come up on that input, as a headset that just connected takes a moment to.
    static func activate(_ ranked: [String], while recording: () -> Bool) throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .default, options: [.duckOthers, .allowBluetoothHFP])
        try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
        try session.setActive(true)
        let inputs = session.availableInputs ?? []
        let port = ranked.compactMap(VoiceMicrophone.init).lazy.compactMap { kind in inputs.first { Self.kind(of: $0.portType) == kind } }.first
        try? session.setPreferredInput(port)
        let deadline = Date().addingTimeInterval(DictationRecorder.settling)
        while Date() < deadline, recording() {
            if let port, session.preferredInput?.uid != port.uid { return }
            let current = session.currentRoute.inputs
            if let port, current.contains(where: { $0.uid == port.uid }) { return }
            if port == nil, !current.isEmpty { return }
            Thread.sleep(forTimeInterval: 0.05)
        }
    }

    /// Records from the built-in microphone, unless it already does or there is none.
    static func preferBuiltIn() -> Bool {
        let session = AVAudioSession.sharedInstance()
        guard session.preferredInput?.portType != .builtInMic,
              let port = session.availableInputs?.first(where: { $0.portType == .builtInMic }) else { return false }
        return (try? session.setPreferredInput(port)) != nil
    }

    /// The kinds of microphone connected now.
    static var connected: Set<VoiceMicrophone> {
        Set((AVAudioSession.sharedInstance().availableInputs ?? []).compactMap { kind(of: $0.portType) })
    }

    private static func kind(of port: AVAudioSession.Port) -> VoiceMicrophone? {
        switch port {
        case .builtInMic: .builtIn
        case .headsetMic, .usbAudio, .lineIn: .wired
        case .bluetoothHFP, .bluetoothLE: .bluetooth
        case .carAudio: .carPlay
        default: nil
        }
    }
    #endif
}

/// Settings → Voice → Test microphone: ten seconds recorded, then played back, without writing
/// anything out.
@Observable
final class MicrophoneTest {
    enum Phase: Equatable {
        case recording, playing
    }

    static let length: TimeInterval = 10

    private(set) var phase: Phase?
    private(set) var levels = WaveLevels()
    private(set) var startedAt = Date()
    @ObservationIgnored private let recorder = DictationRecorder()
    @ObservationIgnored private var player: AVAudioPlayer?
    @ObservationIgnored private var timer: Task<Void, Never>?

    func start(microphones: [String]) async throws {
        guard phase == nil else { return }
        guard await DictationModel.allowMicrophone() else { throw NSError(domain: "Dictation", code: 2, userInfo: [NSLocalizedDescriptionKey: DictationModel.microphoneRefused]) }
        levels = WaveLevels()
        try await recorder.open(microphones: microphones) { [weak self] level in
            guard let self, self.phase == .recording else { return }
            self.levels.append(level)
        }
        startedAt = Date()
        phase = .recording
        timer = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(Self.length))
            guard !Task.isCancelled else { return }
            self?.play()
        }
    }

    /// Stops recording early and plays what it has, once the microphone is let go.
    func play() {
        guard phase == .recording else { return }
        timer?.cancel()
        phase = .playing
        let samples = recorder.stop()
        recorder.whenClosed { [weak self] in self?.playBack(samples) }
    }

    private func playBack(_ samples: [Float]) {
        guard phase == .playing, let buffer = DictationRecorder.buffer(samples) else { return stop() }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("motile-microphone-test.caf")
        do {
            try? FileManager.default.removeItem(at: file)
            let audio = try AVAudioFile(forWriting: file, settings: DictationRecorder.format.settings)
            try audio.write(from: buffer)
            #if os(iOS)
            try AVAudioSession.sharedInstance().setCategory(.playback)
            try AVAudioSession.sharedInstance().setActive(true)
            #endif
            let player = try AVAudioPlayer(contentsOf: file)
            self.player = player
            player.play()
            timer = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .seconds(player.duration + 0.2))
                guard !Task.isCancelled else { return }
                self?.stop()
            }
        } catch {
            stop()
        }
    }

    func stop() {
        timer?.cancel()
        if phase == .recording { _ = recorder.stop() }
        player?.stop()
        player = nil
        phase = nil
    }
}
