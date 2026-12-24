package app.motile.core

import app.motile.panel.MediaGrid
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GalleryTest {
    private fun shown(media: String, row: String, video: Boolean = false, poster: String? = null, width: Int? = null, height: Int? = null) = mapOf(
        "media" to media, "row" to row, "item" to "item-$row", "name" to "$media.png", "video" to video.takeIf { it },
        "poster" to poster, "width" to width, "height" to height, "size" to 1024, "at" to 1700000000.5,
    )

    private fun change(total: Int, start: Int, vararg media: Map<String, Any?>, reset: Boolean = false, videos: Int = 0) = ThreadMediaChange.of(
        json("thread_id" to "t", "total" to total, "videos" to videos, "reset" to reset, "start" to start, "media" to media.toList()),
    )

    @Test
    fun theThreadMediaEventReadsAsImagesAndVideosAtTheirPlacesWithWhereEachIsShown() {
        val event = change(
            40, 10,
            shown("clip", "r2", video = true, poster = "clip-poster", width = 1280, height = 720),
            shown("shot", "r1", width = 800, height = 600),
            shown("shot", "r1"),
            reset = true, videos = 3,
        )
        assertEquals("t", event.threadID)
        assertTrue(event.reset)
        val media = ThreadMedia().taking(event)
        assertEquals(40, media.total)
        assertEquals(3, media.videos)
        assertEquals(setOf(10, 11, 12), media.known.keys)
        val clip = media.known.getValue(10)
        val shot = media.known.getValue(11)
        assertTrue(clip.video)
        assertEquals("clip-poster", clip.picture)
        assertEquals(1280f to 720f, clip.pixels)
        assertFalse(shot.video)
        assertEquals("shot", shot.picture)
        assertEquals(ShownIn("item-r1", "r1"), shot.shownIn)
        assertEquals(1700000000.5, shot.at, 0.0)
        assertNull(media.known.getValue(12).pixels)
        assertEquals(ViewedMedia.Source.Media("clip"), clip.viewed.source)
        assertEquals(ShownIn("item-r2", "r2"), clip.viewed.shownIn)
    }

    @Test
    fun anEventAddsToThePlacesKnownUntilOneResetsThem() {
        val first = ThreadMedia().taking(change(100, 0, shown("a", "r1"), shown("b", "r2")))
        val more = first.taking(change(100, 50, shown("c", "r3")))
        assertEquals(setOf(0, 1, 50), more.known.keys)
        val reset = more.taking(change(101, 99, shown("d", "r4"), shown("e", "r5"), reset = true))
        assertEquals(101, reset.total)
        assertEquals(setOf(99, 100), reset.known.keys)
    }

    @Test
    fun theMediaTabShowsTheNewestFirst() {
        val media = ThreadMedia(total = 5)
        assertEquals(4, media.placeOfCell(0))
        assertEquals(0, media.placeOfCell(4))
    }

    @Test
    fun mediaOpenedFromItsRowOpensAmongTheThreadsAtItsPlaceKeepingWhatItCameWith() {
        val thread = ThreadMedia().taking(change(2000, 1000, shown("a", "r1"), shown("shot", "r3"), shown("b", "r4")))
        val opened = ViewedMedia("shot.png", false, ViewedMedia.Source.Media("shot"), drawnSize = 40f to 30f, shownIn = ShownIn("item-r3", "r3"))
        val viewing = Viewing.ofThread("t", thread, 2000, 1001, opened)
        assertEquals(1001, viewing.index)
        assertEquals(2000, viewing.count)
        assertEquals(opened, viewing.item)
        assertEquals(thread.known.getValue(1000).viewed, viewing.known[1000])
        assertNull(viewing.known[999])

        val later = viewing.taking(thread.taking(change(2000, 1003, shown("c", "r5"))))
        assertEquals(opened, later.item)
        assertEquals(ViewedMedia.Source.Media("c"), later.known[1003]?.source)
        assertEquals(1002, later.stepped(1).index)
        assertEquals(1999, Viewing.ofThread("t", thread, 2000, 0, null).stepped(-1).index)
    }

    @Test
    fun theViewerGoesThroughTheMediaTabsInItsOrderAndTheTranscriptsInItsOwn() {
        val thread = ThreadMedia().taking(change(10, 8, shown("a", "r1"), shown("b", "r2")))
        val tab = Viewing.ofThread("t", thread, 10, 9, null, newestFirst = true)
        assertEquals("the newest comes first", 0, tab.position)
        assertEquals("next is older", 8, tab.stepped(1).index)
        assertEquals(1, tab.stepped(1).position)
        assertEquals("around the end", 0, tab.stepped(-1).index)

        val grown = tab.taking(thread.taking(change(11, 10, shown("c", "r3"), reset = true)))
        assertEquals("what is shown stays as a new one comes before it", tab.item, grown.item)
        assertEquals(1, grown.position)

        val transcript = Viewing.ofThread("t", thread, 10, 8, null)
        assertEquals(8, transcript.position)
        assertEquals("next is newer", 9, transcript.stepped(1).index)
    }

    @Test
    fun theViewerKeepsWhatItShowsThroughAResetAndStaysWithinTheThreadWhenItShrinks() {
        val thread = ThreadMedia().taking(change(10, 4, shown("a", "r1"), shown("b", "r2")))
        val viewing = Viewing.ofThread("t", thread, 10, 5, null)
        val reset = viewing.taking(thread.taking(change(10, 0, shown("x", "r9"), reset = true)))
        assertEquals(viewing.item, reset.item)
        assertNull(reset.known[4])

        val shrunk = viewing.taking(thread.taking(change(3, 0, shown("x", "r9"), reset = true)))
        assertEquals(2, shrunk.index)
        assertEquals(3, shrunk.count)
        assertNull(shrunk.item)
    }

    @Test
    fun theSummaryCountsImagesAndVideosLeavingOutWhatThereIsNoneOf() {
        assertEquals("1 image", ThreadMedia(1, 0).summary)
        assertEquals("1 video", ThreadMedia(1, 1).summary)
        assertEquals("2 images · 1 video", ThreadMedia(3, 1).summary)
        assertEquals("3 videos", ThreadMedia(3, 3).summary)
    }

    @Test
    fun theGridHasAColumnForEvery128PointsAndNeverFewerThanThree() {
        assertEquals(3, MediaGrid.columns(200f))
        assertEquals(3, MediaGrid.columns(511f))
        assertEquals(4, MediaGrid.columns(512f))
        assertEquals(7, MediaGrid.columns(900f))
    }

    @Test
    fun aPictureIsDecodedForItsShorterSideToFillTheSquareInStepsOf64Points() {
        assertEquals(256, MediaGrid.decodedPixels(100f, 2f, 800f to 800f))
        assertEquals(256, MediaGrid.decodedPixels(128f, 2f, 800f to 800f))
        assertEquals(512, MediaGrid.decodedPixels(100f, 2f, 1600f to 800f))
        assertEquals(1024, MediaGrid.decodedPixels(100f, 2f, 100f to 4000f))
        assertEquals(512, MediaGrid.decodedPixels(100f, 2f, null))
    }
}
