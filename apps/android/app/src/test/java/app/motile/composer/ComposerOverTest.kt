package app.motile.composer

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What lies under the composer leaves room for it as tall as it is in the very frame it changes, and stays the same content. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class ComposerOverTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun theRoomUnderTheContentFollowsTheComposerInTheSameFrame() {
        var tall by mutableStateOf(true)
        var composerHeight = 0
        var room = 0
        val made = mutableSetOf<Any>()
        val total = with(compose.density) { 300.dp.roundToPx() }
        compose.mainClock.autoAdvance = false
        compose.setContent {
            ComposerOver(
                composer = { Box(Modifier.fillMaxWidth().height(if (tall) 120.dp else 48.dp).measured { composerHeight = it }) },
                Modifier.size(200.dp, 300.dp),
            ) { height ->
                made += remember { Any() }
                Box(Modifier.fillMaxSize().padding(bottom = height).measured { room = total - it })
            }
        }
        fun eachFrameUntil(height: Int) {
            Snapshot.sendApplyNotifications()
            repeat(5) {
                compose.mainClock.advanceTimeByFrame()
                assertEquals(composerHeight, room)
            }
            assertEquals(height, composerHeight)
        }
        eachFrameUntil(with(compose.density) { 120.dp.roundToPx() })
        tall = false
        eachFrameUntil(with(compose.density) { 48.dp.roundToPx() })
        tall = true
        eachFrameUntil(with(compose.density) { 120.dp.roundToPx() })
        assertEquals(1, made.size)
    }
}

/** Tells the height it is measured at, in that measure. */
private fun Modifier.measured(height: (Int) -> Unit) = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints)
    height(placeable.height)
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}
