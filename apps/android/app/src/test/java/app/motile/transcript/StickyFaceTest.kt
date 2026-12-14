package app.motile.transcript

import org.junit.Assert.assertEquals
import org.junit.Test

class StickyFaceTest {
    private val rise = 24f

    @Test
    fun aFaceRestsOnItsBubblesBottomAboveTheLine() {
        assertEquals(176f, ChatBubbleView.faceTop(top = 100f, bottom = 200f, line = 500f, rise = rise))
    }

    @Test
    fun aFaceRidesTheLineWhileItsBubbleGoesOnUnderIt() {
        assertEquals(276f, ChatBubbleView.faceTop(top = 100f, bottom = 800f, line = 300f, rise = rise))
        assertEquals(276f, ChatBubbleView.faceTop(top = Float.NEGATIVE_INFINITY, bottom = Float.POSITIVE_INFINITY, line = 300f, rise = rise))
    }

    @Test
    fun aFaceNeverGoesAboveItsBubblesTop() {
        assertEquals(290f, ChatBubbleView.faceTop(top = 290f, bottom = 800f, line = 300f, rise = rise))
    }

    @Test
    fun aBubbleShorterThanItsFaceKeepsItOnItsBottom() {
        assertEquals(196f, ChatBubbleView.faceTop(top = 200f, bottom = 220f, line = 500f, rise = rise))
    }
}
