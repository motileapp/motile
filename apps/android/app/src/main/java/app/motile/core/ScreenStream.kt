package app.motile.core

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.Surface
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread

/** The frames of the watched servers' screens, which the core hands over on a thread of their own: one stream for each server, which every view that shows the screen draws from. */
object ScreenStreams {
    /** Asks the server for a keyframe, on the main thread. */
    var askKeyframe: ((String) -> Unit)? = null
    private val streams = ConcurrentHashMap<String, ScreenStream>()
    private var started = false

    /** Has the core send the frames here from now on. */
    fun start() {
        if (started) return
        started = true
        Native.screenStart()
        thread(name = "motile-screen-frames", isDaemon = true) {
            while (true) received(Native.screenNext())
        }
    }

    fun stream(serverID: String): ScreenStream = streams.getOrPut(serverID) { ScreenStream(serverID) }

    private fun received(packed: ByteArray) {
        if (packed.size < 11) return
        val keyframe = packed[0].toInt() != 0
        val timestamp = ByteBuffer.wrap(packed, 1, 8).long
        val idLength = ((packed[9].toInt() and 0xFF) shl 8) or (packed[10].toInt() and 0xFF)
        if (packed.size < 11 + idLength) return
        val serverID = String(packed, 11, idLength)
        stream(serverID).take(ScreenFrame(packed, 11 + idLength, keyframe, timestamp))
    }
}

/** An H.264 access unit in Annex B form: `data` from `offset` on. */
class ScreenFrame(val data: ByteArray, val offset: Int, val keyframe: Boolean, val timestampUs: Long) {
    val length: Int get() = data.size - offset
}

/** A server's screen as H.264, decoded in hardware into the surface of each view that shows it. */
class ScreenStream(val serverID: String) {
    private val decoders = CopyOnWriteArrayList<ScreenDecoder>()
    private val askedKeyframe = AtomicLong(0)
    private val main = Handler(Looper.getMainLooper())
    private val shownCount = AtomicLong(0)
    /** How many frames the views have been given to show. */
    val shownFrames: Long get() = shownCount.get()

    /** The surface shows the screen from the next keyframe on, which is asked for. */
    fun attach(surface: Surface): ScreenDecoder {
        val decoder = ScreenDecoder(surface, ::askKeyframe) { shownCount.incrementAndGet() }
        decoders.add(decoder)
        askKeyframe()
        return decoder
    }

    /** The surface no longer shows the screen. `then` runs once the decoder has let go of it. */
    fun detach(decoder: ScreenDecoder, then: () -> Unit = {}) {
        decoders.remove(decoder)
        decoder.release(then)
    }

    /** The stream starts over: what comes next is shown from its first keyframe. */
    fun reset() {
        for (decoder in decoders) decoder.restart()
    }

    fun take(frame: ScreenFrame) {
        for (decoder in decoders) decoder.take(frame)
    }

    private fun askKeyframe() {
        val now = SystemClock.uptimeMillis()
        val last = askedKeyframe.get()
        if (now - last < KEYFRAME_EVERY_MS || !askedKeyframe.compareAndSet(last, now)) return
        main.post { ScreenStreams.askKeyframe?.invoke(serverID) }
    }

    private companion object {
        /** How long a request for a keyframe waits before another goes. */
        const val KEYFRAME_EVERY_MS = 500L
    }
}

/**
 * One view's decoder, on a thread of its own. It starts at a keyframe, with the size its SPS says,
 * and starts again at the next one when the SPS changes or decoding fails.
 */
class ScreenDecoder(private val surface: Surface, private val askKeyframe: () -> Unit, private val shown: () -> Unit) {
    private val thread = HandlerThread("motile-screen-decoder").apply { start() }
    private val handler = Handler(thread.looper)
    private var codec: MediaCodec? = null
    private var sps: ByteArray? = null
    private var waiting = true
    private val freeInputs = ArrayDeque<Int>()
    private val pending = ArrayDeque<ScreenFrame>()

    fun take(frame: ScreenFrame) {
        handler.post { received(frame) }
    }

    fun restart() {
        handler.post { stop() }
    }

    fun release(then: () -> Unit) {
        handler.post {
            stop()
            then()
            thread.quitSafely()
        }
    }

    private fun received(frame: ScreenFrame) {
        if (frame.keyframe) {
            val units = ScreenNAL.units(frame.data, frame.offset)
            val sps = units.firstOrNull { ScreenNAL.type(frame.data, it) == ScreenNAL.SPS }?.let { frame.data.copyOfRange(it.first, it.last + 1) }
            val pps = units.firstOrNull { ScreenNAL.type(frame.data, it) == ScreenNAL.PPS }?.let { frame.data.copyOfRange(it.first, it.last + 1) }
            if (sps != null && pps != null && (codec == null || !sps.contentEquals(this.sps))) configure(sps, pps)
            if (codec != null) waiting = false
        }
        if (waiting) return
        pending.addLast(frame)
        // A decoder that falls this far behind drops what waits and starts again at a keyframe.
        if (pending.size > MOST_PENDING) {
            pending.clear()
            waiting = true
            askKeyframe()
            return
        }
        feed()
    }

    private fun configure(sps: ByteArray, pps: ByteArray) {
        stop()
        val size = ScreenNAL.size(sps) ?: return askKeyframe()
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, size.first, size.second).apply {
            setByteBuffer("csd-0", ByteBuffer.wrap(ScreenNAL.START + sps))
            setByteBuffer("csd-1", ByteBuffer.wrap(ScreenNAL.START + pps))
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        }
        val created = runCatching {
            MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC).apply {
                setCallback(callback, handler)
                configure(format, surface, null, 0)
                start()
            }
        }.getOrNull() ?: return askKeyframe()
        codec = created
        this.sps = sps
    }

    private fun stop() {
        codec?.let { runCatching { it.stop() }; runCatching { it.release() } }
        codec = null
        sps = null
        waiting = true
        freeInputs.clear()
        pending.clear()
    }

    private fun feed() {
        val codec = codec ?: return
        while (freeInputs.isNotEmpty() && pending.isNotEmpty()) {
            val index = freeInputs.removeFirst()
            val frame = pending.removeFirst()
            val queued = runCatching {
                val buffer = codec.getInputBuffer(index) ?: error("No input buffer")
                buffer.clear()
                buffer.put(frame.data, frame.offset, frame.length)
                codec.queueInputBuffer(index, 0, frame.length, frame.timestampUs, if (frame.keyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
            }
            if (queued.isFailure) return failed()
        }
    }

    private fun failed() {
        stop()
        askKeyframe()
    }

    private val callback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
            if (codec !== this@ScreenDecoder.codec) return
            freeInputs.addLast(index)
            feed()
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (codec !== this@ScreenDecoder.codec) return
            val rendered = runCatching { codec.releaseOutputBuffer(index, info.size > 0) }
            if (rendered.isFailure) return failed()
            if (info.size > 0) shown()
        }

        override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) {
            if (codec !== this@ScreenDecoder.codec) return
            failed()
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {}
    }

    private companion object {
        const val MOST_PENDING = 30
    }
}

/** H.264's network units, read out of Annex B. */
object ScreenNAL {
    const val SPS = 7
    const val PPS = 8
    val START = byteArrayOf(0, 0, 0, 1)

    fun type(data: ByteArray, unit: IntRange): Int = data[unit.first].toInt() and 0x1F

    /** Where the units between the start codes are, each without its start code. */
    fun units(data: ByteArray, from: Int = 0): List<IntRange> {
        val units = mutableListOf<IntRange>()
        var start = -1
        var index = from
        while (index + 2 < data.size) {
            if (data[index].toInt() != 0 || data[index + 1].toInt() != 0 || data[index + 2].toInt() != 1) {
                index += 1
                continue
            }
            if (start >= 0) {
                var end = index
                while (end > start && data[end - 1].toInt() == 0) end -= 1
                if (end > start) units.add(start until end)
            }
            index += 3
            start = index
        }
        if (start in 0 until data.size) units.add(start until data.size)
        return units
    }

    /** The width and height of the pictures an SPS (with its NAL header, without a start code) describes, cropped. */
    fun size(sps: ByteArray): Pair<Int, Int>? = runCatching {
        val bits = Bits(unescaped(sps), 1)
        val profile = bits.read(8)
        bits.read(16)
        bits.ue()
        var chroma = 1
        if (profile in HIGH_PROFILES) {
            chroma = bits.ue()
            if (chroma == 3) bits.read(1)
            bits.ue()
            bits.ue()
            bits.read(1)
            if (bits.read(1) == 1) {
                for (list in 0 until if (chroma == 3) 12 else 8) {
                    if (bits.read(1) == 1) skipScalingList(bits, if (list < 6) 16 else 64)
                }
            }
        }
        bits.ue()
        when (bits.ue()) {
            0 -> bits.ue()
            1 -> {
                bits.read(1)
                bits.se()
                bits.se()
                repeat(bits.ue()) { bits.se() }
            }
        }
        bits.ue()
        bits.read(1)
        val widthInMbs = bits.ue() + 1
        val heightInMapUnits = bits.ue() + 1
        val frameMbsOnly = bits.read(1)
        if (frameMbsOnly == 0) bits.read(1)
        bits.read(1)
        var (left, right, top, bottom) = listOf(0, 0, 0, 0)
        if (bits.read(1) == 1) {
            left = bits.ue()
            right = bits.ue()
            top = bits.ue()
            bottom = bits.ue()
        }
        val unitX = if (chroma == 0 || chroma == 3) 1 else 2
        val unitY = (if (chroma == 1) 2 else 1) * (2 - frameMbsOnly)
        val width = widthInMbs * 16 - (left + right) * unitX
        val height = (2 - frameMbsOnly) * heightInMapUnits * 16 - (top + bottom) * unitY
        if (width > 0 && height > 0) width to height else null
    }.getOrNull()

    private val HIGH_PROFILES = setOf(100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135)

    private fun skipScalingList(bits: Bits, size: Int) {
        var last = 8
        var next = 8
        repeat(size) {
            if (next != 0) next = (last + bits.se() + 256) % 256
            if (next != 0) last = next
        }
    }

    /** The unit without the bytes that keep start codes out of it. */
    private fun unescaped(unit: ByteArray): ByteArray {
        val out = java.io.ByteArrayOutputStream(unit.size)
        var zeros = 0
        for (byte in unit) {
            if (zeros >= 2 && byte.toInt() == 3) {
                zeros = 0
                continue
            }
            out.write(byte.toInt())
            zeros = if (byte.toInt() == 0) zeros + 1 else 0
        }
        return out.toByteArray()
    }

    private class Bits(private val data: ByteArray, byteOffset: Int) {
        private var position = byteOffset * 8

        fun read(count: Int): Int {
            var value = 0
            repeat(count) {
                val byte = data[position / 8].toInt()
                value = (value shl 1) or ((byte shr (7 - position % 8)) and 1)
                position += 1
            }
            return value
        }

        fun ue(): Int {
            var zeros = 0
            while (read(1) == 0) zeros += 1
            return (1 shl zeros) - 1 + read(zeros)
        }

        fun se(): Int {
            val value = ue()
            return if (value % 2 == 1) (value + 1) / 2 else -(value / 2)
        }
    }
}
