package app.motile.core

import app.motile.platform.Symbol
import java.util.Locale
import kotlin.math.min
import kotlin.math.roundToInt

/** Where dictation's audio goes: this device, a server's own model, or a cloud provider through a server's key. */
sealed interface VoiceTarget {
    /** The server it goes through, if any. */
    val server: String?

    data object Device : VoiceTarget {
        override val server: String? get() = null
    }

    data class Server(override val server: String) : VoiceTarget
    data class Cloud(override val server: String, val provider: String) : VoiceTarget

    /** The machine whose model writes it out: null for this device, none for a cloud provider. */
    val machine: String? get() = (this as? Server)?.server

    val json: Map<String, Any?>
        get() = when (this) {
            Device -> mapOf("kind" to "device")
            is Server -> mapOf("kind" to "server", "server" to server)
            is Cloud -> mapOf("kind" to "cloud", "server" to server, "provider" to provider)
        }

    companion object {
        fun of(json: JSON?): VoiceTarget? {
            json ?: return null
            return when (json.string("kind")) {
                "device" -> Device
                "server" -> Server(json.string("server"))
                "cloud" -> Cloud(json.string("server"), json.string("provider"))
                else -> null
            }
        }
    }
}

/** A word of a dictionary: the term, and what it is misheard as, which becomes it. */
data class VoiceWord(val term: String, val aliases: List<String> = emptyList()) {
    val json: Map<String, Any?> get() = mapOf("term" to term, "aliases" to aliases)

    companion object {
        /** Personal and project words together. */
        const val LIMIT = 100

        fun of(json: JSON) = VoiceWord(json.string("term"), json.strings("aliases"))

        /** The aliases as typed, split at commas. */
        fun aliases(typed: String): List<String> = typed.split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinct()

        /** `words` with `word` in place of the one of its term, or added after them. */
        fun replacing(words: List<VoiceWord>, word: VoiceWord): List<VoiceWord> {
            val index = words.indexOfFirst { it.term.equals(word.term, ignoreCase = true) }
            if (index < 0) return words + word
            return words.toMutableList().also { it[index] = word }
        }

        /** How many more a dictionary takes, with `others` in the other one. */
        fun room(words: Int, others: Int): Int = maxOf(0, LIMIT - words - others)
    }
}

/** What the dictation shortcut does: a tap toggles and a hold is push-to-talk, only push-to-talk, or only toggles. */
enum class DictationShortcut(val raw: String, val label: String) {
    Auto("auto", "Auto"), Hold("hold", "Hold"), Toggle("toggle", "Toggle");

    val description: String
        get() = when (this) {
            Auto -> "A tap starts and stops dictation; holding the keys dictates until you let go."
            Hold -> "Dictates while the keys are held."
            Toggle -> "A press starts dictation and the next stops it."
        }

    /** Whether letting the keys go after `held` milliseconds stops the recording they started. */
    fun stopsOnRelease(held: Long): Boolean = when (this) {
        Auto -> held >= HOLD
        Hold -> true
        Toggle -> false
    }

    companion object {
        /** Keys held this long dictate until they are let go. */
        const val HOLD = 300L

        fun of(raw: String) = entries.firstOrNull { it.raw == raw } ?: Auto
    }
}

/** A kind of microphone, which the priority ranks. */
enum class MicrophoneKind(val raw: String, val label: String) {
    BuiltIn("built_in", "Built-in"), Wired("wired", "Wired"), Bluetooth("bluetooth", "Bluetooth");

    companion object {
        /** The ranking as written, with the kinds it leaves out after it in their own order. */
        fun ranked(raw: List<String>): List<MicrophoneKind> {
            val named = raw.mapNotNull { name -> entries.firstOrNull { it.raw == name } }.distinct()
            return named + entries.filter { it !in named }
        }
    }
}

/** Dictation's settings, which the core keeps for this device. */
data class VoiceSettings(
    /** Where audio goes; null until the user picks, when this device is where there is one. */
    val target: VoiceTarget? = null,
    /** `auto` or a BCP 47 tag. */
    val language: String = AUTO,
    val translate: Boolean = false,
    val skipSilence: Boolean = true,
    val removeFillers: Boolean = false,
    val cleanup: Boolean = false,
    val correctionCue: String = "",
    val shortcut: DictationShortcut = DictationShortcut.Auto,
    val microphones: List<MicrophoneKind> = MicrophoneKind.entries,
    val words: List<VoiceWord> = emptyList(),
) {
    companion object {
        const val AUTO = "auto"

        fun of(json: JSON) = VoiceSettings(
            target = VoiceTarget.of(json.obj("target")),
            language = json.optionalString("language") ?: AUTO,
            translate = json.bool("translate"),
            skipSilence = json.optionalBool("skip_silence") ?: true,
            removeFillers = json.bool("remove_fillers"),
            cleanup = json.bool("cleanup"),
            correctionCue = json.string("correction_cue"),
            shortcut = DictationShortcut.of(json.string("shortcut_mode")),
            microphones = MicrophoneKind.ranked(json.strings("microphones")),
            words = json.objects("words").map(VoiceWord::of),
        )
    }
}

/** A Whisper model of a machine's catalog, and how it stands there. */
data class VoiceModel(
    val id: String,
    val name: String,
    val languages: List<String>,
    val size: Double,
    val status: Status,
    val received: Double,
    val error: String?,
    val selected: Boolean,
) {
    enum class Status { Missing, Downloading, Ready, Failed }

    val fraction: Double get() = if (size > 0) min(received / size, 1.0) else 0.0

    /** Its size as people read it, when it is known. */
    val sizeText: String? get() = sizeText(size)

    /** It writes out `language`, or every language. */
    fun speaks(language: String): Boolean {
        if (language == VoiceSettings.AUTO || languages.isEmpty()) return true
        val code = SpeechLocales.code(language)
        return languages.any { it == "multilingual" || it == "*" || SpeechLocales.code(it) == code }
    }

    companion object {
        fun sizeText(bytes: Double): String? {
            if (bytes <= 0) return null
            val megabytes = bytes / 1_000_000
            if (megabytes < 1000) return "${megabytes.roundToInt()} MB"
            return String.format(Locale.US, "%.1f GB", megabytes / 1000)
        }

        fun of(json: JSON) = VoiceModel(
            id = json.string("id"),
            name = json.string("name"),
            languages = json.strings("languages"),
            size = json.double("size"),
            status = Status.entries.firstOrNull { it.name.lowercase() == json.string("status") } ?: Status.Missing,
            received = json.double("received"),
            error = json.optionalString("error"),
            selected = json.bool("selected"),
        )
    }
}

/** The Whisper models of a machine: this device's core, or a server. */
data class VoiceModels(
    /** Null for this device. */
    val machine: String?,
    val supported: Boolean,
    val models: List<VoiceModel>,
    /** `auto`, `gpu` or `cpu`. */
    val device: String,
    val idleUnloadSecs: Int,
    val streaming: Boolean,
    val loaded: Boolean,
) {
    val selected: VoiceModel? get() = models.firstOrNull { it.selected }

    /** The model dictation uses, or would get first: the one selected, else large-v3-turbo. */
    val chosen: VoiceModel? get() = selected ?: models.firstOrNull { it.id.contains(DEFAULT_MODEL) } ?: models.firstOrNull()

    val downloading: VoiceModel? get() = models.firstOrNull { it.status == VoiceModel.Status.Downloading }

    companion object {
        const val DEFAULT_MODEL = "large-v3-turbo"

        fun of(json: JSON) = VoiceModels(
            machine = json.optionalString("machine"),
            supported = json.bool("supported"),
            models = json.objects("models").map(VoiceModel::of),
            device = json.optionalString("device") ?: "auto",
            idleUnloadSecs = json.optionalInt("idle_unload_secs") ?: 180,
            streaming = json.optionalBool("streaming") ?: true,
            loaded = json.bool("loaded"),
        )
    }
}

/** A cloud provider a server forwards recordings to with its key. */
data class VoiceProvider(val id: String, val configured: Boolean, val model: String?, val models: List<String>) {
    val name: String get() = name(id)
    val symbol: Symbol get() = symbol(id)

    companion object {
        val ids = listOf("openai", "grok", "openrouter", "elevenlabs")

        fun name(id: String): String = when (id) {
            "openai" -> "OpenAI"
            "grok" -> "Grok"
            "openrouter" -> "OpenRouter"
            "elevenlabs" -> "ElevenLabs"
            else -> id
        }

        fun symbol(id: String): Symbol = when (id) {
            "openai" -> Symbol.OpenAI
            "grok" -> Symbol.Grok
            "openrouter" -> Symbol.OpenRouter
            "elevenlabs" -> Symbol.ElevenLabs
            else -> Symbol.Cloud
        }

        fun of(json: JSON) = VoiceProvider(json.string("id"), json.bool("configured"), json.optionalString("model")?.ifEmpty { null }, json.strings("models"))

        /** Where a provider's key is set: `keyed` are the names of its servers with one, of `offered` that offer it. */
        fun keySummary(keyed: List<String>, offered: Int, oneServer: Boolean): String = when {
            keyed.isEmpty() -> "No Key"
            oneServer -> "Key Set"
            keyed.size == offered -> "Every Server"
            else -> keyed.joinToString(", ")
        }
    }
}
