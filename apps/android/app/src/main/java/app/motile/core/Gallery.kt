package app.motile.core

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.motile.composer.PickedFile
import app.motile.platform.Platform
import kotlin.concurrent.thread

/** An image or a video of the open thread, as its Media tab shows it. */
data class GalleryMedia(
    val id: String,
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
                id = json.string("id"),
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

/**
 * A thread's images and videos as far as the core has loaded them, the oldest first, and how many the
 * thread has on either side of those.
 */
data class ThreadMedia(val items: List<GalleryMedia>, val older: Int = 0, val newer: Int = 0, val videos: Int = 0) {
    /** The core's lists: the Media tab's, from the newest back, and the viewer's, around the one it shows. */
    enum class Listed {
        Tab, Viewer;

        companion object {
            fun of(name: String): Listed = if (name == "viewer") Viewer else Tab
        }
    }

    /** What the core sent of a list: all of it, or what goes on it at one side. */
    data class Change(val placed: String, val media: List<GalleryMedia>, val older: Int, val newer: Int, val videos: Int) {
        companion object {
            fun of(json: JSON): Change =
                Change(json.string("placed"), json.objects("media").map(GalleryMedia::of), json.int("older"), json.int("newer"), json.int("videos"))
        }
    }

    val count: Int get() = older + items.size + newer

    /** "3 images · 1 video", leaving out what there is none of. */
    val summary: String
        get() = listOf(count - videos to "image", videos to "video")
            .filter { it.first > 0 }
            .joinToString(" · ") { (count, kind) -> "$count $kind${if (count == 1) "" else "s"}" }
            .ifEmpty { NONE }

    companion object {
        /** The summary of a thread without any. */
        const val NONE = "0 images · 0 videos"

        /** The list with the change made to it. One that only goes on a list that isn't here is dropped. */
        fun taking(change: Change, media: ThreadMedia?): ThreadMedia? {
            val items = when (change.placed) {
                "older" -> change.media + (media ?: return null).items
                "newer" -> (media ?: return null).items + change.media
                else -> change.media
            }
            return ThreadMedia(items, change.older, change.newer, change.videos)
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

/** What changed of a thread's images and videos, for the Media tab or the viewer. */
internal fun AppStore.takeThreadMedia(event: JSON): (() -> Unit)? {
    val threadID = event.string("thread_id")
    if (!ShownThreads.contains(threadID)) return null
    val list = ThreadMedia.Listed.of(event.string("list"))
    val change = ThreadMedia.Change.of(event)
    return { if (ShownThreads.contains(threadID)) take(change, list, threadID) }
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
