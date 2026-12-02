import AVFoundation
import CMotileCore
import CoreMedia
import Foundation

/// The frames of the watched servers' screens, which the core hands over on a thread of its own:
/// one stream for each server, which every view that shows the screen draws from.
final class ScreenStreams {
    static let shared = ScreenStreams()

    /// Asks the server for a keyframe, on the main thread.
    var askKeyframe: ((String) -> Void)?
    private var streams: [String: ScreenStream] = [:]
    private let lock = NSLock()

    /// Has the core send the frames here from now on.
    func start() {
        motile_screen_frames(screenFrame, nil)
    }

    func stream(_ serverID: String) -> ScreenStream {
        lock.withLock {
            if let stream = streams[serverID] { return stream }
            let stream = ScreenStream(serverID: serverID)
            streams[serverID] = stream
            return stream
        }
    }

    fileprivate func received(_ serverID: String, _ data: Data, keyframe: Bool, at timestamp: UInt64) {
        stream(serverID).take(data, keyframe: keyframe, at: timestamp)
    }
}

private func screenFrame(
    _ serverID: UnsafePointer<CChar>?, _ data: UnsafePointer<UInt8>?, _ length: UInt, _ timestamp: UInt64, _ keyframe: Bool,
    _ context: UnsafeMutableRawPointer?
) {
    guard let serverID, let data else { return }
    ScreenStreams.shared.received(String(cString: serverID), Data(bytes: data, count: Int(length)), keyframe: keyframe, at: timestamp)
}

/// A server's screen as H.264 in Annex B form, turned into sample buffers that the layers showing
/// it decode in hardware. Everything but attaching a layer happens on its own queue.
final class ScreenStream {
    let serverID: String
    private let queue: DispatchQueue
    private var format: CMVideoFormatDescription?
    private var parameterSets: [Data] = []
    private var outputs: [Output] = []
    private var askedKeyframe: TimeInterval = 0
    private var shownCount = 0
    private let countLock = NSLock()
    /// How many frames the layers have been given to show.
    var shownFrames: Int { countLock.withLock { shownCount } }
    /// How long a request for a keyframe waits before another goes.
    private static let keyframeEvery: TimeInterval = 0.5

    private final class Output {
        weak var layer: AVSampleBufferDisplayLayer?
        let renderer: AVSampleBufferVideoRenderer
        /// It shows nothing until a keyframe comes.
        var waiting = true

        var id: ObjectIdentifier? { layer.map(ObjectIdentifier.init) }

        init(_ layer: AVSampleBufferDisplayLayer) {
            self.layer = layer
            renderer = layer.sampleBufferRenderer
        }
    }

    init(serverID: String) {
        self.serverID = serverID
        queue = DispatchQueue(label: "app.motile.screen", qos: .userInteractive)
    }

    /// The layer shows the screen from the next keyframe on, which is asked for.
    func attach(_ layer: AVSampleBufferDisplayLayer) {
        let output = Output(layer)
        let id = ObjectIdentifier(layer)
        queue.async { [self] in
            outputs.removeAll { $0.id == nil || $0.id == id }
            outputs.append(output)
            askKeyframe()
        }
    }

    func detach(_ layer: AVSampleBufferDisplayLayer) {
        let id = ObjectIdentifier(layer)
        queue.async { [self] in
            outputs.removeAll { $0.id == nil || $0.id == id }
        }
    }

    /// The stream starts over: what comes next is shown from its first keyframe.
    func reset() {
        queue.async { [self] in
            format = nil
            parameterSets = []
            for output in outputs {
                output.waiting = true
                output.renderer.flush(removingDisplayedImage: false)
            }
        }
    }

    fileprivate func take(_ data: Data, keyframe: Bool, at timestamp: UInt64) {
        queue.async { [self] in
            guard !outputs.isEmpty else { return }
            let units = ScreenNAL.units(in: data)
            if keyframe { readParameterSets(units) }
            guard let format, let sample = ScreenNAL.sample(units, format: format, at: timestamp) else {
                return askKeyframe()
            }
            show(sample, keyframe: keyframe)
        }
    }

    private func readParameterSets(_ units: [Data]) {
        let sets = units.filter { [ScreenNAL.sps, ScreenNAL.pps].contains(ScreenNAL.type(of: $0)) }
        guard sets.count >= 2, sets != parameterSets else { return }
        parameterSets = sets
        format = ScreenNAL.format(sets)
    }

    private func show(_ sample: CMSampleBuffer, keyframe: Bool) {
        outputs.removeAll { $0.layer == nil }
        for output in outputs {
            let renderer = output.renderer
            if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
                renderer.flush()
                output.waiting = true
                askKeyframe()
            }
            if keyframe { output.waiting = false }
            guard !output.waiting else { continue }
            renderer.enqueue(sample)
            countLock.withLock { shownCount += 1 }
        }
    }

    private func askKeyframe() {
        let now = ProcessInfo.processInfo.systemUptime
        guard now - askedKeyframe > Self.keyframeEvery else { return }
        askedKeyframe = now
        let serverID = serverID
        DispatchQueue.main.async { ScreenStreams.shared.askKeyframe?(serverID) }
    }
}

/// H.264's network units: read out of Annex B, and put into the length-prefixed form sample
/// buffers carry.
enum ScreenNAL {
    static let sps: UInt8 = 7
    static let pps: UInt8 = 8
    static let delimiter: UInt8 = 9

    static func type(of unit: Data) -> UInt8 {
        (unit.first ?? 0) & 0x1F
    }

    /// The units between the start codes, each without its start code.
    static func units(in data: Data) -> [Data] {
        let bytes = [UInt8](data)
        var units: [Data] = []
        var start: Int?
        var index = 0
        while index + 2 < bytes.count {
            guard bytes[index] == 0, bytes[index + 1] == 0, bytes[index + 2] == 1 else {
                index += 1
                continue
            }
            if let start {
                var end = index
                while end > start, bytes[end - 1] == 0 { end -= 1 }
                if end > start { units.append(Data(bytes[start..<end])) }
            }
            index += 3
            start = index
        }
        if let start, start < bytes.count { units.append(Data(bytes[start...])) }
        return units
    }

    static func format(_ parameterSets: [Data]) -> CMVideoFormatDescription? {
        let pointers = parameterSets.map { set -> UnsafeMutablePointer<UInt8> in
            let pointer = UnsafeMutablePointer<UInt8>.allocate(capacity: set.count)
            set.copyBytes(to: pointer, count: set.count)
            return pointer
        }
        defer { pointers.forEach { $0.deallocate() } }
        let sizes = parameterSets.map(\.count)
        var format: CMVideoFormatDescription?
        let status = pointers.map { UnsafePointer($0) }.withUnsafeBufferPointer { sets in
            CMVideoFormatDescriptionCreateFromH264ParameterSets(
                allocator: kCFAllocatorDefault, parameterSetCount: sets.count, parameterSetPointers: sets.baseAddress!,
                parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &format)
        }
        return status == noErr ? format : nil
    }

    /// The picture's units, each after its length, in a sample shown as soon as it is decoded.
    static func sample(_ units: [Data], format: CMVideoFormatDescription, at timestamp: UInt64) -> CMSampleBuffer? {
        let picture = units.filter { ![sps, pps, delimiter].contains(type(of: $0)) }
        guard !picture.isEmpty else { return nil }
        var data = Data(capacity: picture.reduce(0) { $0 + $1.count + 4 })
        for unit in picture {
            var length = UInt32(unit.count).bigEndian
            withUnsafeBytes(of: &length) { data.append(contentsOf: $0) }
            data.append(unit)
        }
        var block: CMBlockBuffer?
        guard
            CMBlockBufferCreateWithMemoryBlock(
                allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: data.count, blockAllocator: kCFAllocatorDefault,
                customBlockSource: nil, offsetToData: 0, dataLength: data.count, flags: 0, blockBufferOut: &block) == noErr,
            let block
        else { return nil }
        let copied = data.withUnsafeBytes { CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: data.count) }
        guard copied == noErr else { return nil }
        var timing = CMSampleTimingInfo(
            duration: .invalid, presentationTimeStamp: CMTime(value: CMTimeValue(timestamp), timescale: 1_000_000), decodeTimeStamp: .invalid)
        var size = data.count
        var sample: CMSampleBuffer?
        guard
            CMSampleBufferCreateReady(
                allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 1,
                sampleTimingArray: &timing, sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr,
            let sample
        else { return nil }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true), CFArrayGetCount(attachments) > 0 {
            let first = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                first, Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        return sample
    }
}
