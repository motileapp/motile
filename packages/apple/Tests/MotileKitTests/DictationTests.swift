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

    func testTheWaveRunsOutOnceTheNewestBarHasCrossedIt() {
        let width = DictationWave.pitch * 10
        XCTAssertEqual(DictationWave.runOut([0, 0], width: width), 0)
        XCTAssertEqual(DictationWave.runOut([0.5, 0, 0], width: width), 8 * DictationWave.runOutInterval, accuracy: 0.0001)
        XCTAssertEqual(DictationWave.runOut([0.5], width: width), 10 * DictationWave.runOutInterval, accuracy: 0.0001)
    }

    func testALongWaveRunsOutWithinTheLongest() {
        XCTAssertEqual(DictationWave.runOut([0.5], width: DictationWave.pitch * 200), DictationWave.longestRunOut, accuracy: 0.0001)
    }
}
