package app.motile.core

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.motile.composer.PickedFile
import app.motile.platform.Platform
import kotlin.concurrent.thread

/** An image or a video of the open thread, as its Media tab shows it. */
data class GalleryMedia(
    /** Its place in the list as well: a message can show the same file twice. */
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
        fun of(json: JSON, index: Int): GalleryMedia {
            val shownIn = ShownIn(json.string("item"), json.string("row"))
            val media = json.string("media")
            val width = json.double("width").toFloat()
            val height = json.double("height").toFloat()
            return GalleryMedia(
                id = "${shownIn.row}/$media/$index",
                media = media,
                shownIn = shownIn,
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

/** The images and videos of one thread. */
data class Gallery(val threadID: String, val media: List<GalleryMedia>) {
    /** "3 images · 1 video", leaving out what there is none of. */
    val summary: String
        get() {
            val videos = media.count { it.video }
            return listOf(media.size - videos to "image", videos to "video")
                .filter { it.first > 0 }
                .joinToString(" · ") { (count, kind) -> "$count $kind${if (count == 1) "" else "s"}" }
        }

    companion object {
        fun of(event: JSON) = Gallery(event.string("thread_id"), event.objects("media").mapIndexed { index, json -> GalleryMedia.of(json, index) })
    }
}

internal fun AppStore.takeGallery(event: JSON): () -> Unit {
    val gallery = Gallery.of(event)
    return {
        if (transcript.threadID == gallery.threadID) this.gallery = gallery
    }
}

/** Has the core send the thread's images and videos, and again whenever one is added. */
fun AppStore.watchGallery(threadID: String, watch: Boolean) {
    if (!watch && gallery?.threadID == threadID) gallery = null
    core.send("watch_gallery", json("thread_id" to threadID, "watch" to watch))
}

/** Scrolls the open thread to where it shows the image or the video, out from behind the viewer and the panel. */
fun AppStore.showInChat(shownIn: ShownIn) {
    val threadID = transcript.threadID ?: return
    uncoverThread()
    val looking = Finding(threadID, shownIn.row)
    finding = looking
    val main = Handler(Looper.getMainLooper())
    main.postDelayed({ if (finding == looking) finding = looking.copy(shownAt = SystemClock.uptimeMillis()) }, Finding.SHOW_AFTER)
    main.postDelayed({ if (finding?.rowID == looking.rowID) finding = null }, Finding.GIVE_UP_AFTER)
    core.send("reveal_row", json("thread_id" to threadID, "item_id" to shownIn.item, "row_id" to shownIn.row))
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
