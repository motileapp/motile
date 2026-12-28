package app.motile.core

import app.motile.panel.MediaGrid
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GalleryTest {
    private fun shown(media: String, row: String, video: Boolean = false, poster: String? = null, width: Int? = null, height: Int? = null) =
        GalleryMedia.of(
            json(
                "id" to "item-$row/$media", "media" to media, "row" to row, "item" to "item-$row", "name" to "$media.png",
                "video" to video.takeIf { it }, "poster" to poster, "width" to width, "height" to height, "size" to 1024, "at" to 1700000000.5,
            ),
        )

    @Test
    fun anImageOrAVideoIsReadWithWhereItIsShown() {
        val clip = shown("clip", "r2", video = true, poster = "clip-poster", width = 1280, height = 720)
        val shot = shown("shot", "r1")
        assertEquals("item-r2/clip", clip.id)
        assertTrue(clip.video)
        assertEquals("clip-poster", clip.picture)
        assertEquals(1280f to 720f, clip.pixels)
        assertEquals(ViewedMedia.Source.Media("clip"), clip.viewed.source)
        assertEquals(ShownIn("item-r2", "r2"), clip.viewed.shownIn)
        assertFalse(shot.video)
        assertEquals("shot", shot.picture)
        assertNull(shot.pixels)
        assertEquals(1700000000.5, shot.at, 0.0)
    }

    private fun change(placed: String, media: List<GalleryMedia>, older: Int = 0, newer: Int = 0) =
        ThreadMedia.Change(placed, media, older, newer, videos = 0)

    private val a = shown("a", "r1")
    private val b = shown("b", "r2")
    private val c = shown("c", "r3")
    private val tab = ThreadMedia.Listed.Tab
    private val viewer = ThreadMedia.Listed.Viewer

    @Test
    fun pagesGoOnTheListAtTheirSide() {
        val first = ThreadMedia.taking(change("all", listOf(b), older = 1), null)
        val media = ThreadMedia.taking(change("newer", listOf(c)), ThreadMedia.taking(change("older", listOf(a)), first))
        assertEquals(ThreadMedia(listOf(a, b, c)), media)
        assertNull(ThreadMedia.taking(change("older", listOf(a)), null))
    }

    @Test
    fun mediaOpenedFromItsRowGoesOnAmongTheThreadsKeepingWhatItCameWith() {
        val opened = b.viewed.copy(drawnSize = 40f to 30f)
        val viewing = Viewing(listOf(opened), 0, "t")
        assertEquals(viewing, viewing.taking(ThreadMedia(listOf(a), older = 3), viewer))
        val among = viewing.taking(ThreadMedia(listOf(a, b, c), older = 172, newer = 15), viewer)
        assertEquals(173, among.index)
        assertEquals(190, among.count)
        assertEquals(opened, among.item)
    }

    @Test
    fun theViewerStaysOnWhatItShowsAsPagesLoadAndOthersComeAndGo() {
        val viewing = Viewing.ofThread("t", ThreadMedia(listOf(b), older = 1), b.id)!!
        assertEquals(1, viewing.index)
        assertEquals(viewing.item, viewing.taking(ThreadMedia(listOf(a, b, c)), tab).item)
        val moved = viewing.taking(ThreadMedia(listOf(b, c)), tab)
        assertEquals(0, moved.index)
        assertEquals(b.viewed, moved.item)
        assertEquals(c.viewed, viewing.taking(ThreadMedia(listOf(a, c)), tab).item)
        assertEquals(a.viewed, viewing.taking(ThreadMedia(listOf(a)), tab).item)
    }

    @Test
    fun theViewerGoesAroundTheEndsOnlyToWhatIsLoaded() {
        val viewing = Viewing.ofThread("t", ThreadMedia(listOf(b, c), older = 1), c.id)!!
        assertEquals(viewing, viewing.stepped(-1))
        assertEquals(b.viewed, viewing.stepped(1).item)
        assertEquals(a.viewed, viewing.taking(ThreadMedia(listOf(a, b, c)), tab).stepped(-1).item)
    }

    @Test
    fun theViewerGoesThroughTheMediaTabsInItsOrderAndTheTranscriptsInItsOwn() {
        val newest = Viewing.ofThread("t", ThreadMedia(listOf(a, b)), b.id)!!
        assertEquals("the newest comes first", 0, newest.position)
        assertEquals("and is the last of them", 1, newest.index)
        assertEquals("next is older", a.viewed, newest.stepped(1).item)
        assertEquals(1, newest.stepped(1).position)
        val grown = newest.taking(ThreadMedia(listOf(a, b, c)), tab)
        assertEquals("what is shown stays as a new one comes before it", b.viewed, grown.item)
        assertEquals(1, grown.position)

        val transcript = Viewing(listOf(b.viewed), 0, "t").taking(ThreadMedia(listOf(a, b, c)), viewer)
        assertEquals(1, transcript.position)
        assertEquals("next is newer", c.viewed, transcript.stepped(1).item)
    }

    @Test
    fun theSummaryCountsImagesAndVideosLeavingOutWhatThereIsNoneOf() {
        assertEquals("165 images · 11 videos", ThreadMedia(listOf(a), older = 175, videos = 11).summary)
        assertEquals("1 image", ThreadMedia(listOf(a)).summary)
        assertEquals("2 videos", ThreadMedia(listOf(a), older = 1, videos = 2).summary)
        assertEquals("0 images · 0 videos", ThreadMedia(emptyList()).summary)
    }

    @Test
    fun twoMoreScreensAreAskedForBeforeFewerThanTwoAreLeft() {
        assertEquals(4, MediaGrid.screen(500f, 133f))
        assertEquals(listOf(36, 60, 60, 84), listOf(0, 1, 8, 9).map { MediaGrid.wanted(it, 4, 3) })
        assertTrue((0 until 100).all { MediaGrid.wanted(it, 4, 3) >= (it + 12) * 3 })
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
