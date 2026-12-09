package app.motile.core

import android.Manifest
import android.content.pm.PackageManager
import android.os.LocaleList
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.platform.Platform
import app.motile.platform.Symbol
import com.google.mlkit.genai.common.DownloadStatus
import com.google.mlkit.genai.common.FeatureStatus
import java.io.ByteArrayOutputStream
import java.util.Base64
import java.util.Locale
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.json.JsonElement

/** What dictation needs before it records where its audio goes. */
sealed interface DictationNeed {
    data object Ready : DictationNeed
    /** Its model, or Google's speech model, has to be downloaded, of this size when known. */
    data class Download(val size: String?) : DictationNeed
    data class Downloading(val fraction: Double) : DictationNeed
    /** Google's speech model is made ready after its download. */
    data object Preparing : DictationNeed
    data class Failed(val error: String?) : DictationNeed
    /** The server isn't connected. */
    data object Offline : DictationNeed
    /** The server has no voice, or the provider no key. */
    data object Unavailable : DictationNeed
    /** The voice language isn't one this device writes out. */
    data object Unsupported : DictationNeed

    companion object {
        /** What a machine's Whisper needs: its chosen model, downloaded. */
        fun of(models: VoiceModels?): DictationNeed {
            val model = models?.takeIf { it.supported }?.chosen ?: return Unavailable
            return when (model.status) {
                VoiceModel.Status.Ready -> Ready
                VoiceModel.Status.Downloading -> Downloading(model.fraction)
                VoiceModel.Status.Failed -> Failed(model.error)
                VoiceModel.Status.Missing -> Download(model.sizeText)
            }
        }

        /** What Google's recognizer needs, from ML Kit's status and the download under way. */
        fun ofGoogle(status: Int?, progress: Double?, error: String?, preparing: Boolean): DictationNeed {
            progress?.let { return Downloading(it) }
            error?.let { return Failed(it) }
            if (preparing) return Preparing
            return when (status) {
                FeatureStatus.AVAILABLE -> Ready
                FeatureStatus.DOWNLOADING -> Downloading(0.0)
                FeatureStatus.UNAVAILABLE -> Unsupported
                else -> Download(null)
            }
        }
    }
}

/** What writes out what is said on this device: Google's recognizer where Android has it, else Whisper in the core. */
enum class DeviceEngine { Google, Whisper }

/**
 * Dictation in the composer: where its audio goes, what that needs first, then recording what is
 * said and writing it into the draft it was started from.
 */
class DictationModel {
    enum class Phase {
        Recording, Transcribing,
        /** The finished text is being cleaned up, which Skip leaves out. */
        Cleaning,
    }

    /** What letting go of the held microphone does, by where the finger is. */
    enum class Hold { Send, Stop, Cancel }

    /** When the microphone went down, and whether letting it go stops what was recording before. */
    private class MicDown(val at: Long, val stops: Boolean)

    /** Settings, Voice's Test Model: a few seconds recorded and written out as they are. */
    sealed interface ModelTest {
        data class Recording(val since: Long) : ModelTest
        data object Transcribing : ModelTest
        data class Heard(val text: String) : ModelTest
        data class Failed(val error: String) : ModelTest
    }

    var store: AppStore? = null
    var settings by mutableStateOf(VoiceSettings())
        private set
    /** Each machine's Whisper models, from the core: null is this device. */
    private var models by mutableStateOf(mapOf<String?, VoiceModels>())
    private var providers by mutableStateOf(mapOf<String, List<VoiceProvider>>())
    /** The projects' dictionaries, by [wordsKey]. */
    var projectWords by mutableStateOf(mapOf<String, List<VoiceWord>>())
        private set
    /** How Google's speech model for the voice language stands, as one of ML Kit's [FeatureStatus]es, once asked. */
    var googleStatus by mutableStateOf<Int?>(null)
        private set
    private var googleProgress by mutableStateOf<Double?>(null)
    private var googleError by mutableStateOf<String?>(null)
    /** Google's speech model is made ready after its download. */
    var preparing by mutableStateOf(false)
        private set
    /** What dictation needed just became ready, which the sidebar says for a moment. */
    var justReady by mutableStateOf(false)
        private set
    /** The composer whose microphone shows what dictation needs first. */
    var offered by mutableStateOf<ComposerScope?>(null)
    /** The composer whose microphone asks Android for the microphone, to record once it is allowed. */
    var asking by mutableStateOf<ComposerScope?>(null)
        private set
    var scope by mutableStateOf<ComposerScope?>(null)
        private set

    /** The draft it writes into: the thread's or side chat's it started in, wherever the composer goes since. */
    private var key by mutableStateOf<String?>(null)

    /** The project whose dictionary it uses, as the core names it. */
    private var project: Map<String, Any?>? = null
        private set
    var phase by mutableStateOf<Phase?>(null)
        private set
    /** How loud each stretch was, newest last. */
    var levels by mutableStateOf(emptyList<Float>())
        private set
    /** When the recording started, in [SystemClock.elapsedRealtime]'s milliseconds. */
    var startedAt by mutableLongStateOf(0L)
        private set
    /** What it heard so far, before it is written into the draft. */
    var heard by mutableStateOf("")
        private set
    /** The microphone is held past a tap, and what letting it go does. */
    var hold by mutableStateOf<Hold?>(null)
        private set
    var modelTest by mutableStateOf<ModelTest?>(null)
        private set
    val microphoneTest = MicrophoneTest()

    private val recorder = DictationRecorder()
    private val testRecorder = DictationRecorder()
    private val work = MainScope()
    private var google: OnDeviceSpeech? = null
    private var installing: Job? = null
    private var session: VoiceSession? = null
    private var starting: Deferred<Unit>? = null
    private var capping: Job? = null
    private var testSession: VoiceSession? = null
    private var testStarting: Deferred<Unit>? = null
    private var testCapping: Job? = null
    /** The core's sessions, by their id, for the text they send as it comes. */
    private val sessions = mutableMapOf<String, CoreSession>()
    /** Which recording the work under way belongs to; a later one drops what an earlier one finishes. */
    private var run = 0
    /** What was written out, waiting for its cleanup, which Skip inserts as it is, and whether it is then sent. */
    private var raw: Pair<String, Boolean>? = null
    /** When the shortcut that started it went down, while it is held. */
    private var shortcutDown by mutableStateOf<Long?>(null)
    /** The held shortcut sends what it wrote out once it is let go. */
    private var shortcutSends = false
    private var micDown by mutableStateOf<MicDown?>(null)
    /** The held shortcut was let go while Android asked for the microphone, which drops the start. */
    private var letGoEarly = false
    /** The models downloaded from the offer, by machine, to use once they are ready. */
    private val toUse = mutableMapOf<String?, String>()

    // Where the audio goes

    /** What writes out what is said on this device, once Google's recognizer has said whether it is here. */
    val deviceEngine: DeviceEngine?
        get() {
            val status = googleStatus
            if (status != null && status != FeatureStatus.UNAVAILABLE) return DeviceEngine.Google
            if (status == null && OnDeviceSpeech.possible) return null
            return if (models[null]?.supported == true) DeviceEngine.Whisper else null
        }

    val deviceAvailable: Boolean get() = deviceEngine != null

    /** Where the audio goes: the user's choice, else this device where it can. */
    val target: VoiceTarget? get() = settings.target ?: VoiceTarget.Device.takeIf { deviceAvailable }

    /** The microphone shows wherever dictation could go. */
    val available: Boolean
        get() = deviceAvailable || models.any { (machine, it) -> machine != null && it.supported } || providers.values.any { list -> list.any { it.configured } }

    fun models(machine: String?): VoiceModels? = models[machine]

    fun providers(server: String): List<VoiceProvider> = providers[server].orEmpty()

    /** The servers whose own models write out what is said. */
    val voiceServers: List<Server> get() = store?.servers?.filter { models[it.id]?.supported == true }.orEmpty()

    /** The servers that forward recordings to cloud providers. */
    val providerServers: List<Server> get() = store?.servers?.filter { providers[it.id].orEmpty().isNotEmpty() }.orEmpty()

    /** Each cloud provider once, in the order its servers offer them. */
    val providerIDs: List<String> get() = providerServers.flatMap { server -> providers(server.id).map { it.id } }.distinct()

    /** The servers that forward recordings to `provider`. */
    fun providerServers(provider: String): List<Server> = providerServers.filter { server -> providers(server.id).any { it.id == provider } }

    fun hasKey(server: String, provider: String): Boolean = providers(server).any { it.id == provider && it.configured }

    fun keySummary(provider: String): String {
        val servers = providerServers(provider)
        val keyed = servers.filter { hasKey(it.id, provider) }.map { it.name }
        return VoiceProvider.keySummary(keyed, servers.size, oneServer = providerServers.size == 1)
    }

    fun name(target: VoiceTarget): String = when (target) {
        VoiceTarget.Device -> "This ${Platform.device}"
        is VoiceTarget.Server -> serverName(target.server)
        is VoiceTarget.Cloud -> "${VoiceProvider.name(target.provider)} on ${serverName(target.server)}"
    }

    fun symbol(target: VoiceTarget): Symbol = when (target) {
        VoiceTarget.Device -> Platform.deviceSymbol
        is VoiceTarget.Server -> serverSymbol(target.server)
        is VoiceTarget.Cloud -> VoiceProvider.symbol(target.provider)
    }

    fun serverSymbol(id: String): Symbol = store?.server(id)?.icon?.symbol ?: Symbol.Server

    fun serverName(id: String): String = store?.server(id)?.name ?: "the server"

    /** What dictation needs before it records to `target`. */
    fun need(target: VoiceTarget? = this.target): DictationNeed {
        target ?: return DictationNeed.Unavailable
        target.server?.let { server -> if (store?.server(server)?.state != Server.State.Connected) return DictationNeed.Offline }
        return when (target) {
            is VoiceTarget.Cloud -> if (providers(target.server).any { it.id == target.provider && it.configured }) DictationNeed.Ready else DictationNeed.Unavailable
            is VoiceTarget.Server -> DictationNeed.of(models[target.server])
            VoiceTarget.Device -> when (deviceEngine) {
                DeviceEngine.Google -> DictationNeed.ofGoogle(googleStatus, googleProgress, googleError, preparing)
                DeviceEngine.Whisper -> DictationNeed.of(models[null])
                null -> if (settings.language != VoiceSettings.AUTO && googleStatus == FeatureStatus.UNAVAILABLE) DictationNeed.Unsupported else DictationNeed.Unavailable
            }
        }
    }

    /** Asks ML Kit how Google's speech model for the voice language stands, then does `then`. */
    fun readGoogleStatus(then: (() -> Unit)? = null) {
        if (installing != null) return
        if (!OnDeviceSpeech.possible) {
            googleStatus = FeatureStatus.UNAVAILABLE
            then?.invoke()
            return
        }
        val language = SpeechLocales.pick(settings.language, systemLocales())
        val speech = google?.takeIf { it.language == language } ?: OnDeviceSpeech.of(language).also {
            google?.close()
            google = it
            googleStatus = null
            googleError = null
        }
        if (speech == null) {
            googleStatus = FeatureStatus.UNAVAILABLE
            then?.invoke()
            return
        }
        work.launch {
            val status = speech.status()
            if (google !== speech) return@launch
            googleStatus = status
            if (status == FeatureStatus.DOWNLOADING) installGoogle()
            then?.invoke()
        }
    }

    private fun installGoogle() {
        val speech = google ?: return
        if (installing != null) return
        googleError = null
        googleProgress = 0.0
        installing = work.launch {
            var size = 0L
            var failure: String? = null
            try {
                speech.download().collect { status ->
                    when (status) {
                        is DownloadStatus.DownloadStarted -> size = status.bytesToDownload
                        is DownloadStatus.DownloadProgress -> if (size > 0) googleProgress = min(1.0, status.totalBytesDownloaded.toDouble() / size)
                        is DownloadStatus.DownloadFailed -> failure = status.e.message ?: DOWNLOAD_STOPPED
                        else -> Unit
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                failure = error.message ?: DOWNLOAD_STOPPED
            } finally {
                googleProgress = null
                installing = null
            }
            googleError = failure
            googleStatus = speech.status()
            if (failure != null || googleStatus != FeatureStatus.AVAILABLE) return@launch
            preparing = true
            speech.warmup()
            preparing = false
            announceReady()
        }
    }

    /** Downloads what `target` needs: Google's speech model or a Whisper model. */
    fun download(target: VoiceTarget? = this.target) {
        target ?: return
        offered = null
        if (settings.target == null) setTarget(target)
        if (target == VoiceTarget.Device && deviceEngine == DeviceEngine.Google) return installGoogle()
        if (target is VoiceTarget.Cloud) return
        val machine = target.machine
        val model = models[machine]?.chosen ?: return
        toUse[machine] = model.id
        modelCommand("voice_model_download", machine, mapOf("model" to model.id))
    }

    fun cancelDownload(target: VoiceTarget? = this.target) {
        target ?: return
        if (target == VoiceTarget.Device && deviceEngine == DeviceEngine.Google) {
            installing?.cancel()
            installing = null
            googleProgress = null
            readGoogleStatus()
            return
        }
        if (target is VoiceTarget.Cloud) return
        val machine = target.machine
        val model = models[machine]?.let { it.downloading ?: it.chosen } ?: return
        toUse.remove(machine)
        modelCommand("voice_model_cancel", machine, mapOf("model" to model.id))
    }

    /** Removes the model dictation uses from where it runs. */
    fun removeModel(target: VoiceTarget? = this.target) {
        target ?: return
        if (target is VoiceTarget.Cloud) return
        val model = models[target.machine]?.chosen ?: return
        cancel()
        modelCommand("voice_model_remove", target.machine, mapOf("model" to model.id))
    }

    private fun announceReady() {
        justReady = true
        work.launch {
            delay(READY_SHOWN)
            justReady = false
        }
    }

    // What the core says

    fun received(settings: VoiceSettings) {
        val languageChanged = settings.language != this.settings.language
        this.settings = settings
        if (languageChanged) readGoogleStatus()
    }

    fun received(models: VoiceModels) {
        val machine = models.machine
        val downloaded = this.models[machine]?.chosen?.status == VoiceModel.Status.Downloading
        this.models += machine to models
        toUse[machine]?.let { id ->
            val model = models.models.firstOrNull { it.id == id }
            when (model?.status) {
                VoiceModel.Status.Ready -> {
                    toUse.remove(machine)
                    if (!model.selected) modelCommand("voice_model_use", machine, mapOf("model" to id))
                }
                VoiceModel.Status.Failed, null -> toUse.remove(machine)
                else -> Unit
            }
        }
        if (downloaded && models.chosen?.status == VoiceModel.Status.Ready) announceReady()
    }

    fun received(providers: List<VoiceProvider>, server: String) {
        this.providers += server to providers
    }

    fun received(words: List<VoiceWord>, server: String, project: String) {
        projectWords += wordsKey(server, project) to words
    }

    fun received(text: String, session: String) {
        sessions[session]?.onText?.invoke(text)
    }

    /** A core session's finish started its cleanup. */
    fun receivedCleaning(session: String) {
        if (sessions[session] == null || this.session !== sessions[session] || phase != Phase.Transcribing) return
        phase = Phase.Cleaning
    }

    // What the settings change

    fun setTarget(target: VoiceTarget) = set(settings.copy(target = target), "target" to target.json)

    fun setWords(words: List<VoiceWord>) = set(settings.copy(words = words), "words" to words.map { it.json })

    /** Changes the settings here at once and has the core keep `fields`, which it then sends back. */
    fun set(changed: VoiceSettings, vararg fields: Pair<String, Any?>) {
        settings = changed
        command("voice_set", mapOf(*fields))
    }

    fun words(project: Project): List<VoiceWord> = projectWords[wordsKey(project.serverID, project.id)].orEmpty()

    fun setWords(words: List<VoiceWord>, project: Project) {
        projectWords += wordsKey(project.serverID, project.id) to words
        command("voice_project_words", mapOf("server" to project.serverID, "project" to project.id, "words" to words.map { it.json }))
    }

    /** Asks the core for the project's dictionary, which comes as a `voice_project_words` event. */
    fun readWords(project: Project) {
        command("voice_project_words_get", mapOf("server" to project.serverID, "project" to project.id))
    }

    /** A connected server takes dictations, so cleanup can run. */
    val canCleanUp: Boolean
        get() = store?.servers.orEmpty().any { it.state == Server.State.Connected && models.containsKey(it.id) }

    /** A command about the Whisper models of `machine`: null for this device, else a server. */
    fun modelCommand(type: String, machine: String?, fields: Map<String, Any?> = emptyMap()) = command(type, fields + ("machine" to machine))

    fun setProvider(server: String, provider: String, key: String? = null, model: String? = null) {
        val fields = buildMap {
            put("server", server)
            put("provider", provider)
            key?.let { put("key", it) }
            model?.let { put("model", it) }
        }
        command("voice_provider_set", fields)
    }

    private fun command(type: String, fields: Map<String, Any?>) {
        val store = store ?: return
        store.core.send(type, fields) { result -> result.coreError?.let { store.errorMessage = it.message } }
    }

    // Recording

    val busy: Boolean get() = phase != null

    /** The microphone has to be allowed before it records. */
    val asksMicrophone: Boolean
        get() = recorder.standIn == null &&
            Platform.context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED

    /** A file that stands in for the microphone, in the dev apps. */
    fun standIn(path: String?) {
        recorder.standIn = path
        testRecorder.standIn = path
    }

    val standIn: String? get() = recorder.standIn

    fun phase(scope: ComposerScope): Phase? = if (this.scope == scope && key == store?.composerKey(scope)) phase else null

    /** It records or writes out in the composer it started in, which still shows its draft. */
    val shown: Boolean get() = scope?.let { phase(it) } != null

    /** The composer of `scope` went to another draft: what it records stops and is written into the draft it started in. */
    fun left(scope: ComposerScope) {
        if (this.scope == scope && phase == Phase.Recording) stop()
    }

    /** What it heard, as it follows the draft of `scope`. */
    fun pending(scope: ComposerScope): String {
        if (phase(scope) == null || heard.isEmpty()) return ""
        val store = store ?: return ""
        return joining(heard, store.draft(scope))
    }

    /** Records when dictation is ready, and otherwise offers what it needs first. */
    fun pressed(scope: ComposerScope) {
        if (busy) return
        val target = target
        if (target == VoiceTarget.Device && deviceEngine == DeviceEngine.Google && googleStatus == null) {
            return readGoogleStatus { pressed(scope) }
        }
        if (target == null || need(target) != DictationNeed.Ready) {
            if (target == VoiceTarget.Device) readGoogleStatus()
            offered = scope
            return
        }
        if (settings.target == null) setTarget(target)
        begin(scope)
    }

    /** The first use: records to `target` from now on, and now. */
    fun choose(target: VoiceTarget, scope: ComposerScope) {
        offered = null
        setTarget(target)
        if (need(target) != DictationNeed.Ready) return download(target)
        begin(scope)
    }

    /** A dictation shortcut went down: starts, or stops what it started, and sends it with `sends`. */
    fun shortcutPressed(scope: ComposerScope, sends: Boolean = false) {
        if (busy) {
            if (phase == Phase.Recording) stop(send = sends)
            return
        }
        shortcutDown = if (settings.shortcut == DictationShortcut.Toggle) null else SystemClock.elapsedRealtime()
        shortcutSends = sends
        pressed(scope)
        if (phase != Phase.Recording) shortcutDown = null
    }

    /** The shortcut is held past a tap, and records until it is let go. */
    val keysHeld get() = shortcutDown != null && hold != null && micDown == null

    /** Esc while the shortcut that started dictating is held drops what it heard, and letting go then does nothing. Whether it did. */
    fun shortcutCancelled(): Boolean {
        if (shortcutDown == null || !busy) return false
        shortcutDown = null
        cancel()
        return true
    }

    /** The shortcut that started the recording, once held past a tap, says what letting it go does. */
    private fun armShortcut() {
        val down = shortcutDown ?: return
        val wait = if (settings.shortcut == DictationShortcut.Hold) 0L else (DictationShortcut.HOLD - (SystemClock.elapsedRealtime() - down)).coerceAtLeast(0)
        val sends = shortcutSends
        work.launch {
            delay(wait)
            if (shortcutDown != down || phase != Phase.Recording || hold != null || micDown != null) return@launch
            hold = if (sends) Hold.Send else Hold.Stop
        }
    }

    /** The dictation shortcut was let go: a hold stops the recording it started. */
    fun shortcutReleased(focusLost: Boolean = false) {
        val down = shortcutDown ?: return
        shortcutDown = null
        if (hold == null && !settings.shortcut.stopsOnRelease(SystemClock.elapsedRealtime() - down)) return
        if (asking != null) letGoEarly = true
        stop(send = shortcutSends && !focusLost)
    }

    // Holding the microphone

    /** The microphone went down: it records at once, and held past a tap it records until it is let go. While it records, the press is the tap that stops it. */
    fun micPressed(scope: ComposerScope) {
        if (phase(scope) != null) {
            micDown = if (phase == Phase.Recording) MicDown(SystemClock.elapsedRealtime(), stops = true) else null
            return
        }
        if (busy) return
        pressed(scope)
        if (asking == null && phase != Phase.Recording) return
        val down = MicDown(SystemClock.elapsedRealtime(), stops = false)
        micDown = down
        work.launch {
            delay(DictationShortcut.HOLD)
            if (micDown !== down || phase != Phase.Recording || hold != null) return@launch
            hold = Hold.Send
        }
    }

    /** The finger holding the microphone moved to where letting go does `zone`. Leaving the row holds at once. */
    fun micMoved(zone: Hold) {
        val down = micDown ?: return
        if (down.stops || phase != Phase.Recording || (hold == null && zone == Hold.Send)) return
        hold = zone
    }

    /** The microphone or the shortcut is down on a press that started recording, which a release leaves recording or a hold ends. */
    val pressing get() = micDown?.stops == false || shortcutDown != null

    /** The microphone was let go: a tap goes on recording, a hold does what the finger's place says. A touch the system took away never sends: it only stops. */
    fun micReleased(cancelled: Boolean = false) {
        val down = micDown ?: return
        micDown = null
        val held = hold
        hold = null
        if (down.stops) return stop()
        when (held) {
            null -> Unit
            Hold.Send -> stop(send = !cancelled)
            Hold.Stop -> stop()
            Hold.Cancel -> cancel()
        }
    }

    /** Android answered whether the microphone is allowed, which it was asked for a start. */
    fun answered(allowed: Boolean) {
        val scope = asking ?: return
        asking = null
        val dropped = letGoEarly
        letGoEarly = false
        if (!allowed) {
            store?.errorMessage = MICROPHONE_REFUSED
            return
        }
        if (dropped) return
        start(scope)
    }

    /** Stops recording and writes out what was said into the draft, then sends it with `send`. */
    fun stop(send: Boolean = false) {
        if (phase != Phase.Recording) return
        val scope = scope ?: return
        val session = session ?: return
        hold = null
        recorder.stop()
        capping?.cancel()
        phase = Phase.Transcribing
        val run = run
        val starting = starting
        val draft = written(scope)
        work.launch {
            try {
                starting?.await()
                var text = session.finish(draft)
                if (this@DictationModel.run != run) return@launch
                if (!session.polishes && text.isNotEmpty()) {
                    raw = text to send
                    if (settings.cleanup && canCleanUp) phase = Phase.Cleaning
                    text = polish(text, draft)
                    if (this@DictationModel.run != run || raw == null) return@launch
                    raw = null
                }
                done(text, scope, send)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                if (this@DictationModel.run != run) return@launch
                finish()
                store?.errorMessage = "Dictation didn’t work: ${error.message}"
            }
        }
    }

    /** Leaves the cleanup out and inserts what was written out as it is. */
    fun skipCleanup() {
        if (phase != Phase.Cleaning) return
        val scope = scope ?: return
        val raw = raw ?: return session?.skipCleanup() ?: Unit
        this.raw = null
        done(raw.first, scope, raw.second)
    }

    /** Drops what is being recorded or written out. */
    fun cancel() {
        if (!busy) return
        if (phase == Phase.Recording) recorder.stop()
        capping?.cancel()
        session?.cancel()
        finish()
    }

    private fun begin(scope: ComposerScope) {
        if (asksMicrophone) {
            asking = scope
            return
        }
        start(scope)
    }

    private fun start(scope: ComposerScope) {
        val store = store ?: return
        val target = target ?: return
        if (busy) return
        val session = session(target, scope, raw = false) ?: return
        run += 1
        val run = run
        levels = emptyList()
        heard = ""
        this.session = session
        this.scope = scope
        key = store.composerKey(scope)
        project = projectFields(scope)
        startedAt = SystemClock.elapsedRealtime()
        phase = Phase.Recording
        armShortcut()
        recorder.start(settings.microphones, session::take, level = { heard(it, run) }) { error ->
            if (this.run != run) return@start
            cancel()
            store.errorMessage = "The microphone couldn’t start: ${error.message}"
        }
        session.onText = { text -> if (this.run == run && phase == Phase.Recording) heard = text }
        val starting = work.async { session.start() }
        this.starting = starting
        work.launch {
            try {
                starting.await()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                if (this@DictationModel.run != run || phase != Phase.Recording) return@launch
                cancel()
                store.errorMessage = "Dictation couldn’t start: ${error.message}"
            }
        }
        capping = work.launch {
            delay(LONGEST)
            if (this@DictationModel.run == run) stop()
        }
    }

    private fun heard(level: Float, run: Int) {
        if (this.run != run || phase != Phase.Recording) return
        levels = (if (levels.size >= LEVEL_COUNT) levels.drop(1) else levels) + level
    }

    private fun done(text: String, scope: ComposerScope, send: Boolean) {
        val here = phase(scope) != null
        heard = ""
        insert(text, scope)
        finish()
        if (send && here && text.isNotEmpty()) store?.send(scope)
    }

    private fun finish() {
        run += 1
        hold = null
        micDown = null
        shortcutDown = null
        phase = null
        scope = null
        key = null
        project = null
        heard = ""
        session = null
        starting = null
        raw = null
    }

    /** What is written in the draft it writes into. */
    private fun written(scope: ComposerScope): String {
        val store = store ?: return ""
        val key = key?.takeIf { it != store.composerKey(scope) } ?: return store.draft(scope)
        return store.written(key)
    }

    private fun insert(text: String, scope: ComposerScope) {
        val store = store ?: return
        if (text.isEmpty()) return
        val draft = written(scope)
        val joined = draft + joining(text, draft)
        val key = key?.takeIf { it != store.composerKey(scope) } ?: return store.setDraft(joined, scope)
        store.setText(joined, key)
    }

    /** What writes out a recording to `target`. `raw` leaves out the dictionary, the fillers and the cleanup. */
    private fun session(target: VoiceTarget, scope: ComposerScope?, raw: Boolean): VoiceSession? {
        val store = store ?: return null
        if (target == VoiceTarget.Device && deviceEngine == DeviceEngine.Google) {
            val speech = google ?: return null
            return GoogleSession(speech, work)
        }
        val fields = buildMap {
            put("target", target.json)
            scope?.let(::projectFields)?.let { put("project", it) }
            if (raw) put("raw", true)
        }
        return CoreSession(store.core, fields, work, sessions) { store.notice(it) }
    }

    /** Has the core put Google's text through the dictionary, the fillers and the cleanup; as it is if that fails. */
    private suspend fun polish(text: String, draft: String): String {
        val core = store?.core ?: return text
        val fields = buildMap {
            put("text", text)
            put("draft", draft)
            project?.let { put("project", it) }
        }
        return try {
            val value = core.ask("voice_polish", fields)
            value.optionalString("notice")?.let { store?.notice(it) }
            value.string("text")
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            text
        }
    }

    /** The project the composer of `scope` is in, as the core names it. */
    private fun projectFields(scope: ComposerScope): Map<String, Any?>? {
        val project = store?.composerProject(scope)?.takeIf { !it.noProject } ?: return null
        return mapOf("server" to project.serverID, "project" to project.id)
    }

    // Testing

    /** Records a few seconds to where dictation goes, to show what comes back as it is. The microphone is allowed by then. */
    fun startModelTest() {
        if (modelTest is ModelTest.Recording || modelTest == ModelTest.Transcribing) return
        val target = target ?: return
        if (need(target) != DictationNeed.Ready) {
            modelTest = ModelTest.Failed("Dictation isn’t ready where it goes yet.")
            return
        }
        val session = session(target, null, raw = true) ?: return
        testRecorder.start(settings.microphones, session::take, level = {}) { error ->
            if (testSession !== session || modelTest !is ModelTest.Recording) return@start
            testCapping?.cancel()
            session.cancel()
            testSession = null
            modelTest = ModelTest.Failed("The microphone couldn’t start: ${error.message}")
        }
        testSession = session
        modelTest = ModelTest.Recording(SystemClock.elapsedRealtime())
        testStarting = work.async { session.start() }
        testCapping = work.launch {
            delay(MicrophoneTest.LENGTH)
            stopModelTest()
        }
    }

    fun stopModelTest() {
        if (modelTest !is ModelTest.Recording) return
        val session = testSession ?: return
        testRecorder.stop()
        testCapping?.cancel()
        modelTest = ModelTest.Transcribing
        val starting = testStarting
        work.launch {
            modelTest = try {
                starting?.await()
                ModelTest.Heard(session.finish(""))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                ModelTest.Failed(error.message ?: "It didn’t work.")
            }
            testSession = null
        }
    }

    /** Drops the test, as the settings close. */
    fun endTests() {
        if (modelTest is ModelTest.Recording) {
            testRecorder.stop()
            testCapping?.cancel()
            testSession?.cancel()
            testSession = null
        }
        modelTest = null
        microphoneTest.stop()
    }

    private fun systemLocales(): List<Locale> {
        val list = LocaleList.getDefault()
        return (0 until list.size()).map { list[it] }
    }

    companion object {
        /** The levels the wave keeps. */
        const val LEVEL_COUNT = 240
        /** A recording stops by itself after this long, as Stop does. */
        const val LONGEST = 300_000L
        /** Cancelling starts at least this far above where stopping does, so a short composer still has room to stop. */
        const val FINGER_HEIGHT = 44f
        private const val READY_SHOWN = 4_000L
        private const val DOWNLOAD_STOPPED = "The download stopped."
        const val MICROPHONE_REFUSED = "Motile can’t use the microphone. Allow it in Settings, Apps, Motile, Permissions."

        fun wordsKey(server: String, project: String) = "$server/$project"

        /** `text` to follow `draft`, a space between them unless the draft ends in one. */
        fun joining(text: String, draft: String): String = if (draft.isEmpty() || draft.last().isWhitespace()) text else " $text"

        /** What letting go does with the finger at `y` in the composer, whose top is 0: above the row it stops, above the composer it drops what it heard. */
        fun holdZone(y: Float, rowTop: Float): Hold {
            if (y < min(0f, rowTop - FINGER_HEIGHT)) return Hold.Cancel
            return if (y < rowTop) Hold.Stop else Hold.Send
        }

        /** How long it has recorded, as "0:07". */
        fun elapsed(millis: Long): String {
            val seconds = max(0L, millis / 1000)
            return "${seconds / 60}:${(seconds % 60).toString().padStart(2, '0')}"
        }
    }
}

/** One recording on its way to being written out. */
private interface VoiceSession {
    /** It puts its text through the dictionary, the fillers and the cleanup itself. */
    val polishes: Boolean
    /** The whole text so far, as it changes. */
    var onText: ((String) -> Unit)?

    suspend fun start() {}

    /** Samples, from the recorder's thread. */
    fun take(samples: ShortArray)

    suspend fun finish(draft: String): String

    fun skipCleanup() {}

    fun cancel()
}

/** Google's recognizer on this device, fed the recording as it comes. */
private class GoogleSession(speech: OnDeviceSpeech, scope: CoroutineScope) : VoiceSession {
    override val polishes = false
    override var onText: ((String) -> Unit)? = null
    private val listening = speech.listen(scope) { onText?.invoke(it) }

    override fun take(samples: ShortArray) = listening.feed(DictationRecorder.bytes(samples))

    override suspend fun finish(draft: String): String = listening.finish()

    override fun cancel() = listening.cancel()
}

/** A session of the core's: Whisper on this device, a server's model, or a cloud provider through a server. Audio goes every 100 milliseconds. */
private class CoreSession(
    private val core: CoreBridge,
    /** `voice_start`'s beyond the sample rate: the target, the project, and `raw`. */
    private val fields: Map<String, Any?>,
    private val scope: CoroutineScope,
    private val sessions: MutableMap<String, CoreSession>,
    /** Said quietly when the cleanup was tried and failed, and the text comes as it was said. */
    private val notice: (String) -> Unit,
) : VoiceSession {
    override val polishes = true
    override var onText: ((String) -> Unit)? = null
    private var id: JsonElement? = null
    private val waiting = ByteArrayOutputStream()
    private var sending: Job? = null
    private var cancelled = false

    override suspend fun start() {
        val value = core.ask("voice_start", fields + ("sample_rate" to DictationRecorder.RATE))
        val id = value["session"] ?: throw CoreError("Dictation didn’t start.")
        if (cancelled) {
            core.send("voice_cancel", mapOf("session" to id))
            return
        }
        this.id = id
        sessions[id.toString()] = this
        sending = scope.launch {
            while (true) {
                delay(SENDING)
                send()
            }
        }
    }

    override fun take(samples: ShortArray) {
        val bytes = DictationRecorder.bytes(samples)
        synchronized(waiting) { waiting.write(bytes) }
    }

    private fun send() {
        val id = id ?: return
        val bytes = synchronized(waiting) { waiting.toByteArray().also { waiting.reset() } }
        if (bytes.isEmpty()) return
        core.send("voice_audio", mapOf("session" to id, "pcm" to Base64.getEncoder().encodeToString(bytes)))
    }

    override suspend fun finish(draft: String): String {
        sending?.cancel()
        send()
        val id = id ?: return ""
        try {
            val value = core.ask("voice_finish", mapOf("session" to id, "draft" to draft))
            value.optionalString("notice")?.let(notice)
            return value.string("text")
        } finally {
            sessions.remove(id.toString())
        }
    }

    override fun skipCleanup() {
        val id = id ?: return
        core.send("voice_skip_cleanup", mapOf("session" to id))
    }

    override fun cancel() {
        cancelled = true
        sending?.cancel()
        val id = id ?: return
        sessions.remove(id.toString())
        core.send("voice_cancel", mapOf("session" to id))
    }

    companion object {
        private const val SENDING = 100L
    }
}

/** Sends a command and waits for its answer, on the main thread. */
private suspend fun CoreBridge.ask(type: String, fields: Map<String, Any?>): JSON = suspendCancellableCoroutine { going ->
    send(type, fields) { result -> if (going.isActive) going.resumeWith(result) }
}
