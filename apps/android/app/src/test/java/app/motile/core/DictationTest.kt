package app.motile.core

import app.motile.composer.DictationPending
import app.motile.composer.WaveLevels
import com.google.mlkit.genai.common.FeatureStatus
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.pow

class DictationTest {
    @Test
    fun whatIsHeardFollowsTheDraftAfterASpace() {
        assertEquals("hello there", DictationModel.joining("hello there", ""))
        assertEquals(" hello", DictationModel.joining("hello", "Look:"))
        assertEquals("hello", DictationModel.joining("hello", "Look: "))
        assertEquals("hello", DictationModel.joining("hello", "Look\n"))
    }

    @Test
    fun aHeldMicrophoneStopsAboveTheRowAndCancelsAboveTheComposer() {
        assertEquals(DictationModel.Hold.Send, DictationModel.holdZone(130f, rowTop = 100f))
        assertEquals(DictationModel.Hold.Stop, DictationModel.holdZone(99f, rowTop = 100f))
        assertEquals(DictationModel.Hold.Stop, DictationModel.holdZone(1f, rowTop = 100f))
        assertEquals(DictationModel.Hold.Cancel, DictationModel.holdZone(-1f, rowTop = 100f))
    }

    @Test
    fun aOneLineComposerStillHasRoomToStop() {
        assertEquals(DictationModel.Hold.Stop, DictationModel.holdZone(-30f, rowTop = 0f))
        assertEquals(DictationModel.Hold.Cancel, DictationModel.holdZone(-45f, rowTop = 0f))
    }

    @Test
    fun theRecordingsLengthReadsAsMinutesAndSeconds() {
        assertEquals("0:00", DictationModel.elapsed(400))
        assertEquals("0:07", DictationModel.elapsed(7_999))
        assertEquals("1:05", DictationModel.elapsed(65_000))
        assertEquals("0:00", DictationModel.elapsed(-30))
    }

    @Test
    fun aCloudProvidersRowSaysWhichServersKeepItsKey() {
        assertEquals("No Key", VoiceProvider.keySummary(emptyList(), 1, oneServer = true))
        assertEquals("Key Set", VoiceProvider.keySummary(listOf("vibe"), 1, oneServer = true))
        assertEquals("No Key", VoiceProvider.keySummary(emptyList(), 4, oneServer = false))
        assertEquals("Every Server", VoiceProvider.keySummary(listOf("vibe", "ymacb"), 2, oneServer = false))
        assertEquals("vibe, ymacb", VoiceProvider.keySummary(listOf("vibe", "ymacb"), 4, oneServer = false))
    }

    @Test
    fun theSettingsReadTheCoresEvent() {
        val settings = VoiceSettings.of(
            json(
                "target" to json("kind" to "cloud", "server" to "studio", "provider" to "openai"),
                "language" to "tr-TR",
                "translate" to true,
                "remove_fillers" to true,
                "correction_cue" to "scratch that",
                "shortcut_mode" to "hold",
                "microphones" to listOf("bluetooth", "car_play", "built_in"),
                "words" to listOf(json("term" to "Motile", "aliases" to listOf("motel", "mobile"))),
            ),
        )
        assertEquals(VoiceTarget.Cloud("studio", "openai"), settings.target)
        assertEquals("tr-TR", settings.language)
        assertTrue(settings.translate)
        assertTrue(settings.skipSilence)
        assertTrue(settings.removeFillers)
        assertFalse(settings.cleanup)
        assertEquals("scratch that", settings.correctionCue)
        assertEquals(DictationShortcut.Hold, settings.shortcut)
        assertEquals(listOf(MicrophoneKind.Bluetooth, MicrophoneKind.BuiltIn, MicrophoneKind.Wired), settings.microphones)
        assertEquals(listOf(VoiceWord("Motile", listOf("motel", "mobile"))), settings.words)

        val fresh = VoiceSettings.of(EmptyJSON)
        assertNull(fresh.target)
        assertEquals(VoiceSettings.AUTO, fresh.language)
        assertEquals(DictationShortcut.Auto, fresh.shortcut)
        assertEquals(MicrophoneKind.entries, fresh.microphones)
    }

    @Test
    fun aTargetGoesBackAsItCame() {
        for (target in listOf(VoiceTarget.Device, VoiceTarget.Server("studio"), VoiceTarget.Cloud("studio", "grok"))) {
            assertEquals(target, VoiceTarget.of(jsonOf(target.json) as JSON))
        }
        assertNull(VoiceTarget.of(json("kind" to "carrier pigeon")))
        assertNull(VoiceTarget.Device.machine)
        assertNull(VoiceTarget.Cloud("studio", "grok").machine)
        assertEquals("studio", VoiceTarget.Server("studio").machine)
    }

    @Test
    fun aMachinesNeedIsItsChosenModel() {
        val turbo = model("large-v3-turbo", "missing", size = 1_624_000_000.0)
        val base = model("base", "ready", selected = false)
        assertEquals(DictationNeed.Unavailable, DictationNeed.of(null))
        assertEquals(DictationNeed.Unavailable, DictationNeed.of(models(supported = false, turbo)))
        assertEquals(DictationNeed.Download("1.6 GB"), DictationNeed.of(models(supported = true, base, turbo)))
        assertEquals(DictationNeed.Ready, DictationNeed.of(models(supported = true, base.copy(selected = true), turbo)))
        val downloading = turbo.copy(status = VoiceModel.Status.Downloading, received = 406_000_000.0)
        assertEquals(DictationNeed.Downloading(0.25), DictationNeed.of(models(supported = true, downloading)))
        assertEquals(DictationNeed.Failed("disk full"), DictationNeed.of(models(supported = true, turbo.copy(status = VoiceModel.Status.Failed, error = "disk full"))))
    }

    @Test
    fun googlesNeedFollowsMlKitAndItsDownload() {
        assertEquals(DictationNeed.Ready, DictationNeed.ofGoogle(FeatureStatus.AVAILABLE, null, null, preparing = false))
        assertEquals(DictationNeed.Download(null), DictationNeed.ofGoogle(FeatureStatus.DOWNLOADABLE, null, null, preparing = false))
        assertEquals(DictationNeed.Downloading(0.4), DictationNeed.ofGoogle(FeatureStatus.DOWNLOADABLE, 0.4, null, preparing = false))
        assertEquals(DictationNeed.Failed("no network"), DictationNeed.ofGoogle(FeatureStatus.DOWNLOADABLE, null, "no network", preparing = false))
        assertEquals(DictationNeed.Preparing, DictationNeed.ofGoogle(FeatureStatus.AVAILABLE, null, null, preparing = true))
    }

    @Test
    fun googleGetsTheChosenLanguageOrTheSystemsFirstItKnows() {
        assertEquals("tr-TR", SpeechLocales.pick("tr-TR", emptyList()))
        assertEquals("cmn-Hant-TW", SpeechLocales.pick("zh-TW", emptyList()))
        assertEquals("cmn-Hans-CN", SpeechLocales.pick("zh-CN", emptyList()))
        assertEquals("en-US", SpeechLocales.pick("en-GB", emptyList()))
        val system = listOf(Locale.forLanguageTag("nl-NL"), Locale.forLanguageTag("tr-TR-u-mu-celsius"), Locale.forLanguageTag("de-DE"))
        assertEquals("tr-TR", SpeechLocales.pick(VoiceSettings.AUTO, system))
        assertEquals("en-US", SpeechLocales.pick(VoiceSettings.AUTO, listOf(Locale.forLanguageTag("nl-NL"))))
        assertEquals("cmn-Hant-TW", SpeechLocales.tag(Locale.forLanguageTag("zh-HK")))
    }

    @Test
    fun aModelSpeaksItsLanguagesOrEvery() {
        val english = model("base.en", "missing").copy(languages = listOf("en"))
        val every = model("base", "missing").copy(languages = listOf("multilingual"))
        assertTrue(english.speaks("en-GB"))
        assertFalse(english.speaks("tr-TR"))
        assertTrue(english.speaks(VoiceSettings.AUTO))
        assertTrue(every.speaks("tr-TR"))
    }

    @Test
    fun microphonesAreRankedAndTheFirstConnectedIsUsed() {
        assertEquals(listOf(MicrophoneKind.Wired, MicrophoneKind.BuiltIn, MicrophoneKind.Bluetooth), MicrophoneKind.ranked(listOf("wired", "wired", "built_in")))
        val connected = listOf(MicrophoneKind.BuiltIn to "phone", MicrophoneKind.Bluetooth to "buds")
        assertEquals("buds", Microphones.first(listOf(MicrophoneKind.Wired, MicrophoneKind.Bluetooth, MicrophoneKind.BuiltIn), connected))
        assertEquals("phone", Microphones.first(MicrophoneKind.entries, connected))
        assertNull(Microphones.first(MicrophoneKind.entries, emptyList<Pair<MicrophoneKind, String>>()))
    }

    @Test
    fun dictionaryWordsAreTypedWithCommasAndReplacedByTerm() {
        assertEquals(listOf("motel", "mobile"), VoiceWord.aliases(" motel, mobile ,, motel"))
        val words = listOf(VoiceWord("Motile", listOf("motel")), VoiceWord("Ricrac"))
        assertEquals(listOf(VoiceWord("motile", listOf("mobile")), VoiceWord("Ricrac")), VoiceWord.replacing(words, VoiceWord("motile", listOf("mobile"))))
        assertEquals(3, VoiceWord.replacing(words, VoiceWord("Unbind")).size)
        assertEquals(58, VoiceWord.room(40, 2))
        assertEquals(0, VoiceWord.room(70, 40))
    }

    @Test
    fun theShortcutStopsOnReleaseByItsMode() {
        assertTrue(DictationShortcut.Hold.stopsOnRelease(50))
        assertFalse(DictationShortcut.Toggle.stopsOnRelease(5_000))
        assertFalse(DictationShortcut.Auto.stopsOnRelease(DictationShortcut.HOLD - 1))
        assertTrue(DictationShortcut.Auto.stopsOnRelease(DictationShortcut.HOLD))
    }

    @Test
    fun samplesGoAsLittleEndianSixteenBits() {
        assertEquals(listOf<Byte>(0x01, 0x02, -1, -1), DictationRecorder.bytes(shortArrayOf(0x0201, -1)).toList())
        assertEquals(Short.MAX_VALUE, DictationRecorder.sample(2f))
        assertEquals(0f, DictationRecorder.loudness(ShortArray(960)), 0f)
        assertEquals(1f, DictationRecorder.loudness(ShortArray(960) { Short.MAX_VALUE }), 0.001f)
    }

    private fun WaveScale.heights(vararg decibels: Float): List<Float> {
        var last = emptyList<Float>()
        repeat(60) { last = decibels.map { level(10f.pow(it / 20)) } }
        return last
    }

    @Test
    fun aQuietMicrophonesVoiceFillsTheWave() {
        val heard = WaveScale().heights(-60f, -60f, -36f, -38f)
        assertEquals(0f, heard[0], 0f)
        assertEquals(1f, heard[2], 0.05f)
        assertTrue(heard[3] > 0.8f)
    }

    @Test
    fun aLoudMicrophoneKeepsItsQuieterWordsShorter() {
        val heard = WaveScale().heights(-50f, -20f, -30f)
        assertEquals(1f, heard[1], 0.05f)
        assertTrue(heard[2] < 0.7f)
    }

    @Test
    fun theRoomStaysQuiet() {
        val heard = WaveScale().heights(-50f, -47f, -49f, -46f)
        assertTrue(heard.toString(), heard.all { it <= WaveLevels.QUIET })
    }

    @Test
    fun theSweepSettlesCharactersBehindItsSoftEdge() {
        assertEquals(1f, DictationPending.settled(index = 3, front = 0f, from = 5), 0f)
        assertEquals(0f, DictationPending.settled(index = 10, front = 10f, from = 5), 0f)
        assertEquals(0.5f, DictationPending.settled(index = 10, front = 13f, from = 5), 0.001f)
        assertEquals(1f, DictationPending.settled(index = 10, front = 16f, from = 5), 0f)
    }

    @Test
    fun barsAreDrawnIntoADotAtTheLeftEdge() {
        val (bar, dot, height) = Triple(3f, 2f, 20f)
        assertEquals(3f to 10f, WaveLevels.mark(0.5f, at = 20f, bar, dot, height))
        assertEquals(2f to 2f, WaveLevels.mark(0.01f, at = 20f, bar, dot, height))
        assertEquals(2f to 2f, WaveLevels.mark(0.5f, at = 1f, bar, dot, height))
        val halfway = WaveLevels.mark(0.5f, at = 2f, bar, dot, height)
        assertEquals(2.5f, halfway.first, 0.001f)
        assertEquals(6f, halfway.second, 0.001f)
        assertEquals(1f to 1f, WaveLevels.mark(0.5f, at = 0.5f, bar, dot, height))
        assertEquals(0f to 0f, WaveLevels.mark(0.5f, at = 0f, bar, dot, height))
    }

    @Test
    fun theFirstLevelComesInAfterThePlaceToCome() {
        val wave = WaveLevels(startedAt = 1000).plus(0.1f, at = 1350).plus(0.2f, at = 1400).plus(0.3f, at = 1400)
        assertNull(wave.level(6))
        assertEquals(listOf(0.1f, 0.2f, 0.3f), (7..9).map { wave.level(it) })
    }

    @Test
    fun aLevelAfterAStallLeavesDotsBeforeIt() {
        val wave = WaveLevels(startedAt = 1000).plus(0.5f, at = 1350).plus(0.7f, at = 3000)
        assertEquals(0f, wave.level(20))
        assertEquals(0.7f, wave.level(35))
        assertNull(wave.level(36))
    }

    @Test
    fun theWaveKeepsItsNewestLevels() {
        var wave = WaveLevels(startedAt = 1000)
        repeat(WaveLevels.COUNT + 10) { wave = wave.plus(0.5f, at = 1350) }
        assertEquals(WaveLevels.COUNT, wave.levels.size)
        assertNull(wave.level(7 + 9))
        assertEquals(0.5f, wave.level(7 + WaveLevels.COUNT + 9))
    }

    private fun model(id: String, status: String, size: Double = 1_624_000_000.0, selected: Boolean = false) =
        VoiceModel.of(json("id" to id, "name" to id, "size" to size, "status" to status, "selected" to selected))

    private fun models(supported: Boolean, vararg models: VoiceModel) = VoiceModels(null, supported, models.toList(), "auto", 180, true, false)
}
