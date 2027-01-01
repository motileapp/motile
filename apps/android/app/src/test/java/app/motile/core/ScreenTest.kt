package app.motile.core

import android.view.KeyEvent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Test

class ScreenTest {
    @Test
    fun aKeyIsNamedByWhereItIsOnTheKeyboardAndByItsCodeWithoutAScanCode() {
        // On an AZERTY keyboard the key right of Tab types "a" but is where Q is.
        assertEquals("KeyQ", ScreenKeys.code(16, KeyEvent.KEYCODE_A))
        assertEquals("KeyA", ScreenKeys.code(30, KeyEvent.KEYCODE_Q))
        assertEquals("Digit0", ScreenKeys.code(11, KeyEvent.KEYCODE_0))
        assertEquals("F12", ScreenKeys.code(88, KeyEvent.KEYCODE_F12))
        assertEquals("MetaLeft", ScreenKeys.code(125, KeyEvent.KEYCODE_META_LEFT))
        assertEquals("ArrowUp", ScreenKeys.code(103, KeyEvent.KEYCODE_DPAD_UP))
        assertEquals("Numpad7", ScreenKeys.code(71, KeyEvent.KEYCODE_NUMPAD_7))
        assertEquals("KeyZ", ScreenKeys.code(0, KeyEvent.KEYCODE_Z))
        assertEquals("Backspace", ScreenKeys.code(0, KeyEvent.KEYCODE_DEL))
        assertEquals("Delete", ScreenKeys.code(0, KeyEvent.KEYCODE_FORWARD_DEL))
        assertEquals("Enter", ScreenKeys.code(0, KeyEvent.KEYCODE_ENTER))
        assertEquals("F1", ScreenKeys.code(0, KeyEvent.KEYCODE_F1))
        assertEquals("NumpadEnter", ScreenKeys.code(0, KeyEvent.KEYCODE_NUMPAD_ENTER))
        // Back and the volume keys stay the phone's.
        assertEquals(null, ScreenKeys.code(158, KeyEvent.KEYCODE_BACK))
        assertEquals(null, ScreenKeys.code(115, KeyEvent.KEYCODE_VOLUME_UP))
    }

    @Test
    fun aPointerPushedAgainstTheScreensEdgesStaysThere() {
        val whole = Rect(0f, 0f, 1f, 1f)
        val reach = Offset(0.1f, 0.2f)
        val corner = ScreenPointer.moved(Offset(0.9f, 0.9f), Offset(0.3f, 0.3f), whole, reach)
        assertEquals(Offset(1f, 1f), corner)
        assertEquals(corner, ScreenPointer.moved(corner, Offset(0.01f, 0.01f), whole, reach))
        assertEquals(Offset(0.5f, 1f), ScreenPointer.moved(corner, Offset(-0.5f, 0f), whole, reach))
        assertEquals(corner, ScreenPointer.moved(corner, Offset.Zero, Rect(0.5f, 0.5f, 0.9999999f, 0.9999999f), reach))
    }

    @Test
    fun aPointerOutOfSightMovesFromInsideThePartShown() {
        val moved = ScreenPointer.moved(Offset(0.5f, 1f), Offset.Zero, Rect(0.25f, 0.25f, 0.75f, 0.75f), Offset(0.125f, 0.125f))
        assertEquals(Offset(0.5f, 0.625f), moved)
    }

    @Test
    fun anSpsSaysTheSizeOfThePicturesCropped() {
        val baseline = bytes(
            0x67, 0x42, 0xC0, 0x20, 0xD9, 0x00, 0x56, 0x06, 0x1E, 0x6F, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00, 0x03, 0x00, 0x20,
            0xF1, 0x83, 0x24, 0x80,
        )
        val high = bytes(
            0x67, 0x64, 0x00, 0x28, 0xAC, 0xD9, 0x40, 0x78, 0x02, 0x27, 0xE5, 0xC0, 0x44, 0x00, 0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00,
            0x08, 0x3C, 0x60, 0xC6, 0x58,
        )
        val high444 = bytes(
            0x67, 0xF4, 0x00, 0x28, 0x91, 0x9B, 0x28, 0x0F, 0x00, 0x44, 0xF7, 0x17, 0x80, 0x88, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03,
            0x00, 0x10, 0x78, 0xC1, 0x8C, 0xB0,
        )
        assertEquals(1366 to 768, ScreenNAL.size(baseline))
        assertEquals(1920 to 1080, ScreenNAL.size(high))
        assertEquals(1918 to 1078, ScreenNAL.size(high444))
        assertEquals(null, ScreenNAL.size(bytes(0x67, 0x42)))
    }

    @Test
    fun anAccessUnitSplitsIntoItsUnitsWithoutTheirStartCodes() {
        val unit = bytes(0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4, 5)
        val units = ScreenNAL.units(unit)
        assertEquals(listOf(7, 8, 5), units.map { ScreenNAL.type(unit, it) })
        assertEquals(listOf(3, 2, 3), units.map { it.count() })
        assertEquals(listOf(0x65), ScreenNAL.units(unit, from = 12).map { unit[it.first].toInt() })
    }

    private fun bytes(vararg values: Int) = ByteArray(values.size) { values[it].toByte() }
}
