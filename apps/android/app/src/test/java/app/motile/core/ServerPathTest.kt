package app.motile.core

import org.junit.Assert.assertEquals
import org.junit.Test

class ServerPathTest {
    @Test
    fun splitsTheServersPathsOfBothKinds() {
        assertEquals("proj", ServerPath.name("C:\\Users\\me\\proj\\"))
        assertEquals("proj", ServerPath.name("/home/me/proj"))
        assertEquals("a\\b", ServerPath.name("/home/me/a\\b"))
        assertEquals("C:\\Users", ServerPath.parent("C:\\Users\\me"))
        assertEquals("C:\\", ServerPath.parent("C:\\Users"))
        assertEquals("", ServerPath.parent("C:\\"))
        assertEquals("/", ServerPath.parent("/home"))
        assertEquals("src", ServerPath.parent("src/main.rs"))
        assertEquals("C:\\a\\", ServerPath.folder("C:\\a\\x.rs"))
        assertEquals("src/", ServerPath.folder("src/x.rs"))
    }
}
