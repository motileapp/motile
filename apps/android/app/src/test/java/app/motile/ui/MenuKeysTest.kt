package app.motile.ui

import android.app.Application
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** A dropdown takes the keys when it opens: the arrows move its light, Enter picks, Esc closes. */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class MenuKeysTest {
    @get:Rule val compose = createComposeRule()

    @Before
    fun start() = Platform.start(RuntimeEnvironment.getApplication())

    private fun popup() = compose.onAllNodes(isRoot())[1]

    @Test
    fun theKeysPickARowOfASelect() {
        var picked: Int? = null
        compose.setContent { Select(listOf("Apple", "Banana", "Cherry"), selected = 0, onSelect = { picked = it }) }
        compose.onNodeWithText("Apple").performClick()
        compose.waitForIdle()
        popup().performKeyInput {
            pressKey(Key.DirectionDown)
            pressKey(Key.DirectionDown)
            pressKey(Key.Enter)
        }
        compose.waitForIdle()
        assertEquals(2, picked)
        assertEquals(1, compose.onAllNodes(isRoot()).fetchSemanticsNodes().size)
    }

    @Test
    fun lettersTypedFindARowAndEscapeCloses() {
        var picked: Int? = null
        compose.setContent { Select(listOf("Apple", "Banana", "Cherry"), selected = null, onSelect = { picked = it }) }
        compose.onNodeWithText("Choose").performClick()
        compose.waitForIdle()
        popup().performKeyInput { pressKey(Key.C) }
        popup().performKeyInput { pressKey(Key.Enter) }
        compose.waitForIdle()
        assertEquals(2, picked)
        compose.onNodeWithText("Choose").performClick()
        compose.waitForIdle()
        popup().performKeyInput { pressKey(Key.Escape) }
        compose.waitForIdle()
        assertEquals(1, compose.onAllNodes(isRoot()).fetchSemanticsNodes().size)
    }
}
