package app.motile.core

import android.app.Application
import android.os.Looper
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** What the settings' search opened stays lit as long as find's marks do, and a newer light outlasts the older one's timer. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class SettingsLightTest {
    private fun pass(millis: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))

    @Test
    fun aFoundGroupGoesOutAfterAWhile() {
        val light = SettingsLight()
        light.light("toasts")
        pass(LIT_FOR - 1)
        assertEquals("toasts", light.id)
        pass(1)
        assertNull(light.id)
    }

    @Test
    fun aNewerLightIsNotPutOutByTheOlderTimer() {
        val light = SettingsLight()
        light.light("toasts")
        pass(LIT_FOR - 1_000)
        light.light("appearance")
        pass(1_000)
        assertEquals("appearance", light.id)
        pass(LIT_FOR - 1_000)
        assertNull(light.id)
    }

    @Test
    fun closingTheSettingsPutsItOut() {
        val light = SettingsLight()
        light.light("toasts")
        light.clear()
        assertNull(light.id)
        light.light("appearance")
        pass(LIT_FOR - 1)
        assertEquals("appearance", light.id)
    }
}
