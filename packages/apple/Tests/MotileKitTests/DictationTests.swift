import XCTest

@testable import MotileKit

/// When dictation writes out the recording again, for the composer to show what was said as it is
/// said: at a pause after new speech, or after a long stretch of it. Samples are at 16 kHz.
final class DictationTests: XCTestCase {
    private func again(recorded seconds: Double, spoken: Double, written: Double = 0) -> Bool {
        DictationModel.writesAgain(recorded: Int(seconds * 16_000), spoken: Int(spoken * 16_000), written: Int(written * 16_000))
    }

    func testAPauseAfterSpeechWritesItOut() {
        XCTAssertFalse(again(recorded: 2.5, spoken: 2.0))
        XCTAssertTrue(again(recorded: 2.8, spoken: 2.0))
    }

    func testTooLittleSpeechWaitsForMore() {
        XCTAssertFalse(again(recorded: 0.75, spoken: 0.02))
    }

    func testSilenceSinceTheLastTimeWritesNothing() {
        XCTAssertFalse(again(recorded: 6, spoken: 3, written: 4))
    }

    func testSpeechWithoutAPauseIsWrittenOutAnyway() {
        XCTAssertFalse(again(recorded: 7.9, spoken: 7.9, written: 4))
        XCTAssertTrue(again(recorded: 8.1, spoken: 8.1, written: 4))
    }

    func testAPauseAfterMoreSpeechWritesItAllOutAgain() {
        XCTAssertTrue(again(recorded: 9, spoken: 8, written: 5))
    }

    func testAHeldMicrophoneStopsAboveTheRowAndCancelsAboveTheComposer() {
        XCTAssertEqual(DictationModel.holdZone(at: 130, rowTop: 100), .send)
        XCTAssertEqual(DictationModel.holdZone(at: 99, rowTop: 100), .stop)
        XCTAssertEqual(DictationModel.holdZone(at: 1, rowTop: 100), .stop)
        XCTAssertEqual(DictationModel.holdZone(at: -1, rowTop: 100), .cancel)
    }

    func testAOneLineComposerStillHasRoomToStop() {
        XCTAssertEqual(DictationModel.holdZone(at: -30, rowTop: 0), .stop)
        XCTAssertEqual(DictationModel.holdZone(at: -45, rowTop: 0), .cancel)
    }

    func testTextJoinsTheDraftWithOneSpace() {
        XCTAssertEqual(DictationModel.joining("hello", after: ""), "hello")
        XCTAssertEqual(DictationModel.joining("hello", after: "Say "), "hello")
        XCTAssertEqual(DictationModel.joining("hello", after: "Say"), " hello")
    }
}

/// What the core says of the voice settings and models, and what the client sends back.
final class VoiceTests: XCTestCase {
    func testSettingsReadTheCoreDefaults() {
        let settings = VoiceSettings(json: ["type": "voice_settings", "target": NSNull(), "correction_cue": NSNull()])
        XCTAssertNil(settings.target)
        XCTAssertEqual(settings.language, "auto")
        XCTAssertTrue(settings.skipSilence)
        XCTAssertFalse(settings.cleanup)
        XCTAssertEqual(settings.shortcutMode, .auto)
        XCTAssertEqual(settings.correctionCue, "")
    }

    func testSettingsReadTheirFields() {
        let settings = VoiceSettings(json: [
            "target": ["kind": "cloud", "server": "s1", "provider": "openai"], "language": "tr-TR", "skip_silence": false, "shortcut_mode": "hold",
            "microphones": ["bluetooth", "built_in"], "words": [["term": "Motile", "aliases": ["motel"]]],
        ])
        XCTAssertEqual(settings.target, .cloud(server: "s1", provider: "openai"))
        XCTAssertEqual(settings.language, "tr-TR")
        XCTAssertFalse(settings.skipSilence)
        XCTAssertEqual(settings.shortcutMode, .hold)
        XCTAssertEqual(settings.words, [VoiceWord(term: "Motile", aliases: ["motel"])])
    }

    func testTargetsGoBackAsTheyCame() {
        for target in [VoiceTarget.device, .server("s1"), .cloud(server: "s1", provider: "grok")] {
            XCTAssertEqual(VoiceTarget(json: target.json), target)
        }
        XCTAssertNil(VoiceTarget(json: ["kind": "elsewhere"]))
    }

    func testAModelWithoutLanguagesSpeaksThemAll() {
        let all = VoiceLocalModel(json: ["id": "large", "languages": [String]()])
        let english = VoiceLocalModel(json: ["id": "base.en", "languages": ["en"]])
        XCTAssertTrue(all.speaks("tr-TR"))
        XCTAssertTrue(english.speaks("en-GB"))
        XCTAssertFalse(english.speaks("tr-TR"))
        XCTAssertTrue(english.speaks("auto"))
    }

    func testThePreferredModelIsTheSelectedOneElseTurbo() {
        let models = VoiceModels(json: ["supported": true, "models": [["id": "tiny"], ["id": "large-v3-turbo"]]])
        XCTAssertEqual(models.preferred?.id, "large-v3-turbo")
        let picked = VoiceModels(json: ["models": [["id": "tiny", "selected": true], ["id": "large-v3-turbo"]]])
        XCTAssertEqual(picked.preferred?.id, "tiny")
    }

    func testMicrophonesKeepTheUsersOrderThenTheRest() {
        let order = VoiceMicrophone.ordered(["bluetooth", "unknown"])
        XCTAssertEqual(order.first, .bluetooth)
        XCTAssertEqual(Set(order), Set(VoiceMicrophone.shown))
    }

    func testAliasesAreSplitAtCommas() {
        XCTAssertEqual(VoiceText.aliases(" motel,  mo tile ,,"), ["motel", "mo tile"])
    }

    func testSamplesGoToTheCoreAs16BitLittleEndian() {
        let data = DictationRecorder.pcm16([0, 1, -1, 2])
        XCTAssertEqual([UInt8](data), [0x00, 0x00, 0xFF, 0x7F, 0x01, 0x80, 0xFF, 0x7F])
    }
}

/// The wave: bars shrink to dots at its left end, and once stopped it runs out of bars.
final class DictationWaveTests: XCTestCase {
    func testABarShrinksToADotThenToNothingAtTheLeft() {
        let tall = DictationWave.shape(level: 1, fromLeft: 20, height: 20)
        XCTAssertEqual(tall.0, DictationWave.bar)
        XCTAssertEqual(tall.1, 20)
        let edge = DictationWave.shape(level: 1, fromLeft: 1, height: 20)
        XCTAssertEqual(edge.0, DictationWave.dot)
        XCTAssertEqual(edge.1, DictationWave.dot)
        let half = DictationWave.shape(level: 1, fromLeft: 0.5, height: 20)
        XCTAssertEqual(half.1, DictationWave.dot / 2)
    }

    func testAQuietLevelIsADot() {
        let quiet = DictationWave.shape(level: 0, fromLeft: 20, height: 20)
        XCTAssertEqual(quiet.0, DictationWave.dot)
        XCTAssertEqual(quiet.1, DictationWave.dot)
    }
}

/// The wave scrolls by the clock, and each level comes in at a place still to come.
final class WaveLevelsTests: XCTestCase {
    private let start = Date(timeIntervalSince1970: 1000)

    private func at(_ seconds: TimeInterval) -> Date {
        start.addingTimeInterval(seconds)
    }

    func testTheFirstLevelComesInAfterThePlaceToCome() {
        var wave = WaveLevels(startedAt: start)
        wave.append(0.5, at: at(0.35))
        XCTAssertNil(wave.level(at: 6))
        XCTAssertEqual(wave.level(at: 7), 0.5)
    }

    func testLevelsThatComeTogetherTakeTheNextPlaces() {
        var wave = WaveLevels(startedAt: start)
        wave.append(0.1, at: at(0.35))
        wave.append(0.2, at: at(0.4))
        wave.append(0.3, at: at(0.4))
        XCTAssertEqual([7, 8, 9].map { wave.level(at: $0) }, [0.1, 0.2, 0.3])
    }

    func testALevelAfterAStallLeavesDotsBeforeIt() {
        var wave = WaveLevels(startedAt: start)
        wave.append(0.5, at: at(0.35))
        wave.append(0.7, at: at(2))
        XCTAssertEqual(wave.level(at: 20), 0)
        XCTAssertEqual(wave.level(at: 35), 0.7)
        XCTAssertNil(wave.level(at: 36))
    }

    func testItKeepsTheNewestLevels() {
        var wave = WaveLevels(startedAt: start)
        for _ in 0..<(WaveLevels.count + 10) {
            wave.append(0.5, at: at(0.35))
        }
        XCTAssertEqual(wave.levels.count, WaveLevels.count)
        XCTAssertNil(wave.level(at: 7 + 9))
        XCTAssertEqual(wave.level(at: 7 + WaveLevels.count + 9), 0.5)
    }
}

/// The wave's height follows the voice, whatever the microphone's own level.
final class WaveScaleTests: XCTestCase {
    private func heights(_ decibels: [Float], repeated times: Int, in scale: inout WaveScale) -> [Float] {
        var last: [Float] = []
        for _ in 0..<times {
            last = decibels.map { scale.level(pow(10, $0 / 20)) }
        }
        return last
    }

    func testAQuietMicrophonesVoiceFillsTheWave() {
        var scale = WaveScale()
        let heard = heights([-60, -60, -36, -38], repeated: 60, in: &scale)
        XCTAssertEqual(heard[0], 0)
        XCTAssertEqual(heard[2], 1, accuracy: 0.05)
        XCTAssertGreaterThan(heard[3], 0.8)
    }

    func testALoudMicrophoneKeepsItsQuieterWordsShorter() {
        var scale = WaveScale()
        let heard = heights([-50, -20, -30], repeated: 60, in: &scale)
        XCTAssertEqual(heard[1], 1, accuracy: 0.05)
        XCTAssertLessThan(heard[2], 0.7)
    }

    func testTheRoomStaysQuiet() {
        var scale = WaveScale()
        let heard = heights([-50, -47, -49, -46], repeated: 60, in: &scale)
        XCTAssertTrue(heard.allSatisfy { $0 <= DictationWave.quiet }, "\(heard)")
    }
}
