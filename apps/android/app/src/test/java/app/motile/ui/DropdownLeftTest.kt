package app.motile.ui

import androidx.compose.ui.unit.IntRect
import org.junit.Assert.assertEquals
import org.junit.Test

class DropdownLeftTest {
    private fun left(chip: Int, width: Int = 300, column: IntRange? = 100..800) = dropdownLeft(IntRect(chip, 0, chip + 50, 20), width, column)

    @Test
    fun aCardThatFitsStartsAtItsChip() {
        assertEquals(100, left(chip = 100))
        assertEquals(500, left(chip = 500))
    }

    @Test
    fun aCardThatWouldLeaveTheColumnEndsAtItsChip() = assertEquals(490, left(chip = 740))

    @Test
    fun aCardThatLeavesItEitherWaySlidesInside() {
        assertEquals(200, left(chip = 300, width = 600))
        assertEquals(100, left(chip = 550, width = 600))
    }

    @Test
    fun aCardWiderThanTheColumnKeepsTheMoreInside() {
        assertEquals(110, left(chip = 110, width = 720))
        assertEquals(70, left(chip = 740, width = 720))
    }

    @Test
    fun aCardOutsideATranscriptStartsAtItsButton() = assertEquals(740, left(chip = 740, column = null))
}
