package app.motile.transcript

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.abs

/** Which way out of a bot's page shows over it: only far down the page, the one the user scrolls toward, until they rest. A scroll has to go `turn` the other way before it counts as turned around. */
class PageJumps(private val turn: Float) {
    enum class Way { Top, Bottom }

    var shown by mutableStateOf<Way?>(null)
        private set
    private var heading: Way? = null
    private var above = 0f
    /** The furthest the viewport came the way it is heading, or where it rested. */
    private var furthest = 0f

    /** Follows the viewport to where `above` lies over it and `below` under it. */
    fun follow(above: Float, below: Float, screen: Float) {
        if (screen <= 0f) return
        this.above = above
        head()
        val isFar = above >= screen * FAR
        shown = heading?.takeIf { isFar && (it == Way.Top || below >= screen) }
    }

    /** The user stopped scrolling a while ago. */
    fun rested() {
        shown = null
        heading = null
        furthest = above
    }

    private fun head() {
        val way = if (above > furthest) Way.Bottom else Way.Top
        if (above == furthest || (way != heading && abs(above - furthest) < turn)) return
        heading = way
        furthest = above
    }

    companion object {
        /** How many screens down the page the ways out start to show. */
        private const val FAR = 5
        /** How long after the last scroll they stay, in milliseconds. */
        const val REST = 3000L
        /** How long they take to come and to go, in milliseconds. */
        const val FADE = 200
    }
}
