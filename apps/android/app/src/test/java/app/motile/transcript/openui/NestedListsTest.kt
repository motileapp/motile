package app.motile.transcript.openui

import androidx.compose.ui.unit.Density
import org.junit.Assert.assertTrue
import org.junit.Test

/** Measuring asks for the density at every step, which counts its work. */
class NestedListsTest : LaidOutPrograms() {
    private var asked = 0

    override fun density(real: Density): Density = object : Density by real {
        override val density: Float get() = real.density.also { asked += 1 }
    }

    private fun nested(depth: Int): String = (depth downTo 1).fold(text("end")) { inner, level ->
        row(
            """{"id":"list $level","component":"List","items":[{"id":"item $level","component":"ListItem","title":${rich("Level $level")},"style":"body",
                "medium":true,"description":null,"marker":{"kind":"dot"},"children":[$inner]}],"marker":"bullet","timeline":false,"wide":false}""",
        )
    }

    private fun work(depth: Int): Int {
        asked = 0
        frames(nested(depth))
        return asked
    }

    @Test
    fun theWorkOfMeasuringGrowsWithTheNodesAndNotWithTheirDepth() {
        work(1)
        val (three, six) = work(3) to work(6)
        assertTrue("$three at three levels, $six at six", six < 3 * three)
    }
}
