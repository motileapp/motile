package app.motile.core

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.platform.Platform
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Records the microphone as the recognizers take it: one channel of 16-bit samples at 16 kHz, with
 * how loud it was every 60 milliseconds. In the dev apps `MOTILE_DICTATION_INPUT` names a file of
 * 32-bit floats, raw and little-endian, that stands in for the microphone, played as it would be said.
 */
class DictationRecorder {
    var standIn: String? = null

    private val main = Handler(Looper.getMainLooper())
    /** Counts the recordings; a recording's thread ends once it isn't the latest. */
    @Volatile private var session = 0
    private var record: AudioRecord? = null

    /**
     * Starts recording from the first microphone of `microphones` that is connected, which opens on the recorder's thread as that
     * takes a moment. `take` gets the samples on that thread, `level` how loud they were on the main one, and `failed` there why the
     * microphone didn't open.
     */
    fun start(microphones: List<MicrophoneKind>, take: (ShortArray) -> Unit, level: (Float) -> Unit, failed: (Exception) -> Unit = {}) {
        val mine = synchronized(this) { ++session }
        val standIn = standIn
        thread(name = "motile-dictation", isDaemon = true) {
            var opened: AudioRecord? = null
            val read = try {
                standIn?.let { played(File(it)) } ?: microphone(microphones).let { record ->
                    opened = record
                    synchronized(this) { if (session == mine) this.record = record }
                    val read: (ShortArray) -> Boolean = { chunk -> record.read(chunk, 0, chunk.size, AudioRecord.READ_BLOCKING) == chunk.size }
                    read
                }
            } catch (error: Exception) {
                main.post { if (session == mine) failed(error) }
                return@thread
            }
            val chunk = ShortArray(CHUNK)
            val scale = WaveScale()
            try {
                while (session == mine && read(chunk)) {
                    if (session != mine) break
                    take(chunk.copyOf())
                    val shown = scale.level(loudness(chunk))
                    main.post { if (session == mine) level(shown) }
                }
            } finally {
                opened?.release()
            }
        }
    }

    fun stop() {
        synchronized(this) {
            session += 1
            record?.let { runCatching { it.stop() } }
            record = null
        }
    }

    @SuppressLint("MissingPermission")
    private fun microphone(microphones: List<MicrophoneKind>): AudioRecord {
        val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (least <= 0) error("There is no microphone.")
        val record = AudioRecord(
            MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, max(least, CHUNK * 2 * 4),
        )
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            error("There is no microphone.")
        }
        Microphones.preferred(microphones)?.let { record.setPreferredDevice(it) }
        record.startRecording()
        return record
    }

    /** Hands over the file's samples as fast as they would be spoken, as the microphone would, then silence. */
    private fun played(file: File): (ShortArray) -> Boolean {
        val bytes = ByteBuffer.wrap(file.readBytes()).order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer()
        val all = FloatArray(bytes.remaining()).also { bytes.get(it) }
        val started = SystemClock.elapsedRealtime()
        var at = 0
        return { chunk ->
            val due = ((SystemClock.elapsedRealtime() - started) * RATE / 1000).toInt()
            val ahead = at + chunk.size - due
            if (ahead > 0) Thread.sleep(ahead * 1000L / RATE + 1)
            for (index in chunk.indices) chunk[index] = sample(all.getOrElse(at + index) { 0f })
            at += chunk.size
            true
        }
    }

    companion object {
        const val RATE = 16_000
        /** 60 milliseconds, a stretch of the wave. */
        const val CHUNK = 960

        /** How loud a stretch was: the root of its mean square, from 0 to 1. */
        fun loudness(chunk: ShortArray): Float {
            if (chunk.isEmpty()) return 0f
            val power = chunk.fold(0.0) { sum, sample -> val value = sample / 32768.0; sum + value * value } / chunk.size
            return sqrt(power).toFloat()
        }

        fun sample(value: Float): Short = (value.coerceIn(-1f, 1f) * Short.MAX_VALUE).roundToInt().toShort()

        /** The samples as little-endian bytes, as the core and ML Kit take them. */
        fun bytes(samples: ShortArray): ByteArray {
            val buffer = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
            buffer.asShortBuffer().put(samples)
            return buffer.array()
        }
    }
}

/** The microphones Android has, by the kinds the priority ranks. */
object Microphones {
    @SuppressLint("InlinedApi")
    fun kind(type: Int): MicrophoneKind? = when (type) {
        AudioDeviceInfo.TYPE_BUILTIN_MIC -> MicrophoneKind.BuiltIn
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_ACCESSORY -> MicrophoneKind.Wired
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET -> MicrophoneKind.Bluetooth
        else -> null
    }

    /** What is connected of the first kind of `ranking` that is. */
    fun <T> first(ranking: List<MicrophoneKind>, connected: List<Pair<MicrophoneKind, T>>): T? =
        ranking.firstNotNullOfOrNull { kind -> connected.firstOrNull { it.first == kind }?.second }

    fun preferred(ranking: List<MicrophoneKind>): AudioDeviceInfo? {
        val audio = Platform.context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val connected = audio.getDevices(AudioManager.GET_DEVICES_INPUTS).mapNotNull { device -> kind(device.type)?.let { it to device } }
        return first(ranking, connected)
    }
}

/** Settings, Voice's Test Microphone: ten seconds recorded, then played back, and nothing written out. */
class MicrophoneTest {
    enum class Phase { Recording, Playing }

    var phase by mutableStateOf<Phase?>(null)
        private set
    var startedAt by mutableLongStateOf(0L)
        private set

    private val recorder = DictationRecorder()
    private val work = MainScope()
    private val recorded = mutableListOf<ShortArray>()
    private var ending: Job? = null
    @Volatile private var track: AudioTrack? = null

    /** Records from now on; `failed` says on the main thread why the microphone didn't open. */
    fun start(microphones: List<MicrophoneKind>, standIn: String?, failed: (Exception) -> Unit) {
        if (phase != null) return
        recorder.standIn = standIn
        synchronized(recorded) { recorded.clear() }
        startedAt = SystemClock.elapsedRealtime()
        phase = Phase.Recording
        recorder.start(microphones, take = { synchronized(recorded) { recorded += it } }, level = {}) { error ->
            if (phase != Phase.Recording) return@start
            ending?.cancel()
            recorder.stop()
            phase = null
            failed(error)
        }
        ending = work.launch {
            delay(LENGTH)
            play()
        }
    }

    /** Plays back what it has recorded so far, or stops playing. */
    fun stop() {
        when (phase) {
            Phase.Recording -> play()
            Phase.Playing -> runCatching { track?.stop() }
            null -> Unit
        }
    }

    private fun play() {
        if (phase != Phase.Recording) return
        ending?.cancel()
        recorder.stop()
        val samples = synchronized(recorded) { recorded.flatMap { it.asIterable() }.toShortArray() }
        phase = Phase.Playing
        thread(name = "motile-microphone-test", isDaemon = true) {
            runCatching { playBack(samples) }
            work.launch { phase = null }
        }
    }

    private fun playBack(samples: ShortArray) {
        val least = AudioTrack.getMinBufferSize(DictationRecorder.RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val track = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(
                AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(DictationRecorder.RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build(),
            )
            .setBufferSizeInBytes(max(least, DictationRecorder.CHUNK * 2))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        this.track = track
        try {
            track.play()
            var at = 0
            while (at < samples.size && track.playState == AudioTrack.PLAYSTATE_PLAYING) {
                val written = track.write(samples, at, min(DictationRecorder.CHUNK, samples.size - at))
                if (written <= 0) break
                at += written
            }
            if (track.playState == AudioTrack.PLAYSTATE_PLAYING) {
                Thread.sleep(least * 1000L / (DictationRecorder.RATE * 2))
                track.stop()
            }
        } finally {
            this.track = null
            track.release()
        }
    }

    companion object {
        const val LENGTH = 10_000L
    }
}

/**
 * How tall the wave draws each stretch, by the voice it hears rather than the microphone's own level: as loud as the
 * loudest of the last few seconds is a full bar, and the room is a dot. `WaveScale` in the Apple kit's
 * `DictationRecorder.swift` is the same on iOS.
 */
class WaveScale {
    /** The room's level in decibels, which follows quieter stretches quickly and slightly louder ones slowly. */
    var floor = -50f
        private set
    /** The loudest lately in decibels, which falls back by [FALL] each level. */
    var peak = -30f
        private set

    /** Takes the next stretch, as loud as `rms`, and answers with its height from 0 to 1. */
    fun level(rms: Float): Float {
        val decibels = 20 * log10(max(rms, 1e-6f))
        if (decibels < floor) {
            floor += (decibels - floor) * FLOOR_FALLS
        } else if (decibels < floor + GATE) {
            floor += (decibels - floor) * FLOOR_RISES
        }
        floor = floor.coerceIn(LOWEST_FLOOR, HIGHEST_FLOOR)
        val gate = floor + GATE
        peak = maxOf(decibels, peak - FALL, gate + SPAN)
        return ((decibels - gate) / (peak - gate)).coerceIn(0f, 1f)
    }

    private companion object {
        const val LOWEST_FLOOR = -55f
        const val HIGHEST_FLOOR = -43f
        /** Up to this far above the room's level is still the room. */
        const val GATE = 6f
        /** A full bar is at least this far above the gate, so the room's noise never fills the wave. */
        const val SPAN = 12f
        /** 2.7 dB a second. */
        const val FALL = 0.16f
        /** How much of the way the room's level goes each level, to a quieter stretch and to one within the gate. */
        const val FLOOR_FALLS = 0.28f
        const val FLOOR_RISES = 0.027f
    }
}
