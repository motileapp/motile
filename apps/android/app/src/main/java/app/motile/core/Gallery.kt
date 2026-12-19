package app.motile.core

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.motile.composer.PickedFile
import app.motile.platform.Platform
import kotlin.concurrent.thread

/** An image or a video of the open thread, as its Media tab shows it. */
data class GalleryMedia(
    val media: String,
    val shownIn: ShownIn,
    val name: String,
    val video: Boolean,
    /** The image that stands for a video until it plays. */
    val poster: String?,
    val pixels: Pair<Float, Float>?,
    val at: Double,
) {
    /** The image its square shows: the image itself, or a video's poster. */
    val picture: String? get() = if (video) poster else media

    val viewed: ViewedMedia get() = ViewedMedia(name, video, ViewedMedia.Source.Media(media), pixels = pixels, shownIn = shownIn)

    companion object {
        fun of(json: JSON): GalleryMedia {
            val width = json.double("width").toFloat()
            val height = json.double("height").toFloat()
            return GalleryMedia(
                media = json.string("media"),
                shownIn = ShownIn(json.string("item"), json.string("row")),
                name = json.string("name"),
                video = json.bool("video"),
                poster = json.optionalString("poster"),
                pixels = if (width > 0 && height > 0) width to height else null,
                at = json.double("at"),
            )
        }
    }
}

/** The row Show in Chat is looking for. */
data class Finding(val threadID: String, val rowID: String, val shownAt: Long? = null) {
    val shown: Boolean get() = shownAt != null

    companion object {
        const val SHOW_AFTER = 150L
        /** So that it doesn't flash when the row comes just after it shows. */
        const val SHOWN_AT_LEAST = 150L
        const val GIVE_UP_AFTER = 15_000L
    }
}

/**
 * A thread's images and videos as the viewer and the Media tab step through them: how many it shows,
 * and those the core has sent so far, by their place, the oldest first.
 */
data class ThreadMedia(val total: Int = 0, val videos: Int = 0, val known: Map<Int, GalleryMedia> = emptyMap()) {
    /** "3 images · 1 video", leaving out what there is none of. */
    val summary: String
        get() = listOf(total - videos to "image", videos to "video")
            .filter { it.first > 0 }
            .joinToString(" · ") { (count, kind) -> "$count $kind${if (count == 1) "" else "s"}" }

    /** The place of the Media tab's cell, which shows the newest first. */
    fun placeOfCell(cell: Int): Int = total - 1 - cell

    /** With what a `thread_media` event brings; after a `reset`, only that. */
    fun taking(change: ThreadMediaChange): ThreadMedia {
        val kept = if (change.reset) emptyMap() else known
        val brought = change.media.withIndex().associate { (offset, media) -> change.start + offset to media }
        return ThreadMedia(change.total, change.videos, kept + brought)
    }

    companion object {
        /** Past the last place, which the core takes as the last. */
        const val LAST = 4294967295L
    }
}

/** A `thread_media` event: `media[i]` is at the place `start + i`. */
data class ThreadMediaChange(
    val threadID: String,
    val total: Int,
    val videos: Int,
    val reset: Boolean,
    val start: Int,
    val media: List<GalleryMedia>,
) {
    companion object {
        fun of(event: JSON) = ThreadMediaChange(
            event.string("thread_id"), event.int("total"), event.int("videos"), event.bool("reset"), event.int("start"),
            event.objects("media").map(GalleryMedia::of),
        )
    }
}

internal fun AppStore.takeThreadMedia(event: JSON): () -> Unit {
    val change = ThreadMediaChange.of(event)
    return { take(change) }
}

/** The viewer or the Media tab shows the place: the core fetches those around it unless it has them. */
fun AppStore.wantMedia(threadID: String, place: Int) {
    core.send("want_media", json("thread_id" to threadID, "index" to place))
}

/** Scrolls the open thread to where it shows the image or the video, out from behind the viewer and the panel, and lights its edge. */
fun AppStore.showInChat(media: ViewedMedia) {
    val threadID = transcript.threadID ?: return
    val shownIn = media.shownIn ?: return
    uncoverThread()
    val looking = Finding(threadID, shownIn.row)
    finding = looking
    val main = Handler(Looper.getMainLooper())
    main.postDelayed({ if (finding == looking) finding = looking.copy(shownAt = SystemClock.uptimeMillis()) }, Finding.SHOW_AFTER)
    main.postDelayed({ if (finding?.rowID == looking.rowID) finding = null }, Finding.GIVE_UP_AFTER)
    val id = (media.source as? ViewedMedia.Source.Media)?.id
    core.send("reveal_row", json("thread_id" to threadID, "item_id" to shownIn.item, "row_id" to shownIn.row, "media" to id))
}

/** The transcript brought the row into sight. */
fun AppStore.revealed(rowID: String) {
    val looking = finding?.takeIf { it.rowID == rowID } ?: return
    val left = looking.shownAt?.let { Finding.SHOWN_AT_LEAST - (SystemClock.uptimeMillis() - it) } ?: 0
    if (left <= 0) {
        finding = null
        return
    }
    Handler(Looper.getMainLooper()).postDelayed({ if (finding == looking) finding = null }, left)
}

/** Whether the open thread shows that Show in Chat is still looking. */
val AppStore.showsFinding: Boolean
    get() {
        val finding = finding?.takeIf { it.shown } ?: return false
        return selection == Selection.Thread(finding.threadID)
    }

/** Puts the image or the video in the composer, under its name. */
fun AppStore.addToMessage(media: String, name: String) {
    fetchMedia(media) { fetched ->
        val file = fetched.getOrNull() ?: return@fetchMedia
        thread(isDaemon = true) {
            val copy = PickedFile.copy(file, name) ?: file
            Handler(Looper.getMainLooper()).post {
                uncoverThread()
                attach(listOf(copy))
            }
        }
    }
}

/** Closes the viewer, and the panel where it covers the thread. */
fun AppStore.uncoverThread() {
    if (viewing != null) closeViewer()
    if (rightPanel.isMaximized) rightPanel.toggleMaximized()
    if (Platform.panelCoversThread) rightPanel.isOpen = false
}
