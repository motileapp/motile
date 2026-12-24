package app.motile.transcript

import app.motile.core.CoreError
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

class MediaFailureTest {
    private fun whyNot(message: String) = Result.failure<File>(CoreError(message)).whyNot()

    @Test
    fun `a file that cannot be had says why in one sentence`() {
        val away = "This is still on studio, which can't be reached. Try again when studio is online."
        assertEquals("This is still on studio, which can't be reached.", whyNot(away))
        assertEquals("Only “studio” had this.", whyNot("Only “studio” had this."))
    }
}
