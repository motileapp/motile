package app.motile.core

import android.os.Build
import android.os.ParcelFileDescriptor
import com.google.mlkit.genai.common.DownloadStatus
import com.google.mlkit.genai.common.FeatureStatus
import com.google.mlkit.genai.common.GenAiException
import com.google.mlkit.genai.common.audio.AudioSource
import com.google.mlkit.genai.speechrecognition.SpeechRecognition
import com.google.mlkit.genai.speechrecognition.SpeechRecognizer
import com.google.mlkit.genai.speechrecognition.SpeechRecognizerOptions
import com.google.mlkit.genai.speechrecognition.SpeechRecognizerResponse
import com.google.mlkit.genai.speechrecognition.speechRecognizerOptions
import com.google.mlkit.genai.speechrecognition.speechRecognizerRequest
import java.io.Closeable
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** The languages dictation offers, by their BCP 47 tags, and the one Google's recognizer is given. */
object SpeechLocales {
    /** What the settings offer, as the other clients do. */
    val offered = listOf(
        "en-US", "en-GB", "tr-TR", "de-DE", "fr-FR", "es-ES", "es-MX", "it-IT", "pt-BR", "pt-PT", "nl-NL", "sv-SE", "da-DK", "nb-NO",
        "fi-FI", "pl-PL", "uk-UA", "ru-RU", "cs-CZ", "el-GR", "he-IL", "ar-SA", "hi-IN", "ja-JP", "ko-KR", "zh-CN", "zh-TW", "id-ID", "vi-VN", "th-TH",
    )

    /** What ML Kit's basic mode writes out. */
    val basic = listOf(
        "en-US", "cmn-Hans-CN", "cmn-Hant-TW", "de-DE", "es-ES", "fr-FR", "hi-IN", "it-IT", "ja-JP", "ko-KR", "pl-PL", "pt-BR", "ru-RU",
        "tr-TR", "vi-VN",
    )

    /** A language's name, in the user's language. */
    fun name(tag: String): String {
        if (tag == VoiceSettings.AUTO) return "Auto"
        val locale = Locale.forLanguageTag(tag.replace("cmn-", "zh-"))
        return locale.getDisplayName(Locale.getDefault()).replaceFirstChar { it.titlecase(Locale.getDefault()) }
    }

    /** The language without its region, as Whisper names it. */
    fun code(tag: String): String {
        val code = tag.substringBefore('-').substringBefore('_').lowercase()
        return if (code == "cmn") "zh" else code
    }

    /** A locale as ML Kit takes it: without the extensions Android adds for regional preferences, and Chinese as Mandarin. */
    fun tag(locale: Locale): String {
        val plain = locale.stripExtensions()
        if (plain.language != "zh") return plain.toLanguageTag()
        val traditional = plain.script == "Hant" || (plain.script.isEmpty() && plain.country in setOf("TW", "HK", "MO"))
        return if (traditional) "cmn-Hant-TW" else "cmn-Hans-CN"
    }

    /** The language Google's recognizer writes out: the one chosen, or for Auto the system's first it knows, else English. */
    fun pick(language: String, system: List<Locale>): String {
        if (language != VoiceSettings.AUTO) return tag(Locale.forLanguageTag(language)).let { match(it) ?: it }
        return system.firstNotNullOfOrNull { match(tag(it)) } ?: "en-US"
    }

    /** The language of basic mode that is `tag`, or failing that has its language. */
    private fun match(tag: String): String? {
        basic.firstOrNull { it.equals(tag, ignoreCase = true) }?.let { return it }
        return basic.firstOrNull { code(it) == code(tag) }
    }
}

/**
 * Google's speech recognition on this device, through ML Kit's GenAI API in its basic mode, from
 * Android 12. It writes out the 16-bit samples it is given down a pipe as they are said, with
 * partial text as it goes; no Google interface and no sounds.
 */
class OnDeviceSpeech private constructor(val language: String, private val recognizer: SpeechRecognizer) : Closeable {
    /** One of ML Kit's [FeatureStatus]es: unavailable, downloadable, downloading or available. */
    suspend fun status(): Int = try {
        recognizer.checkStatus()
    } catch (_: GenAiException) {
        FeatureStatus.UNAVAILABLE
    }

    fun download(): Flow<DownloadStatus> = recognizer.download()

    suspend fun warmup() {
        runCatching { recognizer.warmup() }
    }

    /** Starts writing out what is fed; `heard` gets the whole text so far as it changes. */
    fun listen(scope: CoroutineScope, heard: (String) -> Unit) = Listening(recognizer, scope, heard)

    override fun close() = recognizer.close()

    /** One recording, written out as it comes. */
    class Listening(private val recognizer: SpeechRecognizer, scope: CoroutineScope, heard: (String) -> Unit) {
        /** The whole text so far. */
        private var latest = ""
        private val pipe = ParcelFileDescriptor.createPipe()
        private val chunks = Channel<ByteArray>(Channel.UNLIMITED)
        private val writer = scope.launch(Dispatchers.IO) {
            runCatching { ParcelFileDescriptor.AutoCloseOutputStream(pipe[1]).use { out -> for (chunk in chunks) out.write(chunk) } }
        }

        /** The whole text once the recording has ended and been written out. */
        val text: Deferred<String> = scope.async {
            val source = AudioSource.fromPfd(pipe[0], AudioSource.Mode.STREAMING)
            val written = StringBuilder()
            var partial = ""
            try {
                recognizer.startRecognition(speechRecognizerRequest { audioSource = source })
                    .takeWhile { it !is SpeechRecognizerResponse.CompletedResponse }
                    .collect { response ->
                        when (response) {
                            is SpeechRecognizerResponse.FinalTextResponse -> {
                                written.append(response.text)
                                partial = ""
                            }
                            is SpeechRecognizerResponse.PartialTextResponse -> partial = response.text
                            is SpeechRecognizerResponse.ErrorResponse -> throw response.e
                            else -> return@collect
                        }
                        latest = "$written$partial".trim()
                        heard(latest)
                    }
                "$written$partial".trim()
            } finally {
                withContext(NonCancellable) { runCatching { recognizer.stopRecognition() } }
                runCatching { source.close() }
            }
        }

        /** Hands over 16-bit samples; from any thread. */
        fun feed(pcm: ByteArray) {
            chunks.trySend(pcm)
        }

        /** No more is coming: the whole text once the recognizer has finished with what it has, or what it had if it takes too long. */
        suspend fun finish(): String {
            chunks.close()
            return withTimeoutOrNull(FINISHING) { text.await() } ?: latest.also { cancel() }
        }

        fun cancel() {
            chunks.close()
            writer.cancel()
            text.cancel()
        }
    }

    companion object {
        /** How long the recognizer gets to write out the end of a recording. */
        private const val FINISHING = 8_000L

        /** Basic mode runs from Android 12. */
        val possible: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

        /** The recognizer for `language`, where this Android has Google's speech services. */
        fun of(language: String): OnDeviceSpeech? {
            if (!possible) return null
            return runCatching {
                val recognizer = SpeechRecognition.getClient(
                    speechRecognizerOptions {
                        locale = Locale.forLanguageTag(language)
                        preferredMode = SpeechRecognizerOptions.Mode.MODE_BASIC
                    },
                )
                OnDeviceSpeech(language, recognizer)
            }.getOrNull()
        }
    }
}
