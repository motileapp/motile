package app.motile.gestures

import android.content.Intent
import android.graphics.Point
import android.os.Build
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestWatcher
import org.junit.runner.Description
import org.junit.Test
import org.junit.runner.RunWith
import java.util.regex.Pattern

/**
 * What fingers do, against the dev account (scripts/ui-test.sh starts it): the swipes that show
 * the sidebar and the panel, and the ones that must not. The tests of the iOS app's GestureTests.
 */
@RunWith(AndroidJUnit4::class)
class GestureTests {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val packageName = "app.motile.motile"

    /** What the screen showed when a test failed: a picture and its views, in /data/local/tmp/motile-failures. */
    @get:Rule
    val failures = object : TestWatcher() {
        override fun failed(error: Throwable?, description: Description) {
            val name = "/data/local/tmp/motile-failures/${description.methodName}"
            device.executeShellCommand("mkdir -p /data/local/tmp/motile-failures")
            device.executeShellCommand("screencap -p $name.png")
            device.executeShellCommand("uiautomator dump $name.xml")
        }
    }

    @Before
    fun launch() {
        val arguments = InstrumentationRegistry.getArguments()
        val intent = Intent(Intent.ACTION_MAIN)
            .setClassName(packageName, "app.motile.MainActivity")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
        for (key in listOf("MOTILE_AUTH_URL", "MOTILE_LOCAL", "MOTILE_SERVER_ADDR", "MOTILE_DEMO_SIGN_IN")) {
            arguments.getString(key)?.let { intent.putExtra(key, it) }
        }
        device.executeShellCommand("am force-stop $packageName")
        instrumentation.context.startActivity(intent)
        assertNotNull(device.wait(Until.findObject(By.desc("Threads")), 30_000))
    }

    private val newThread: BySelector get() = By.desc("New thread")

    private fun shown(selector: BySelector, timeout: Long = 3_000): Boolean = within(timeout) { device.hasObject(selector) }

    private fun gone(selector: BySelector, timeout: Long = 3_000): Boolean = within(timeout) { !device.hasObject(selector) }

    /**
     * Whether `holds` comes true within the timeout, the screen read afresh each time. A view that
     * went stale while it was read, as one does while the screen animates, is asked about again.
     */
    private fun within(timeout: Long, holds: () -> Boolean): Boolean {
        val end = SystemClock.uptimeMillis() + timeout
        while (true) {
            readAfresh()
            val held = try {
                holds()
            } catch (stale: StaleObjectException) {
                false
            }
            if (held) return true
            if (SystemClock.uptimeMillis() >= end) return false
            Thread.sleep(200)
        }
    }

    /** The thread's row in the sidebar, which is scrolled down to it, or back up, when the bots' rows put it out of sight. */
    private fun row(title: String): UiObject2? {
        assertTrue(shown(newThread))
        device.wait(Until.findObject(By.descContains(title).clickable(true)), 5_000)?.let { return it }
        device.wait(Until.findObject(By.textContains(title)), 5_000)?.let { return it }
        for (down in List(4) { true } + List(8) { false }) {
            scrollSidebar(down)
            (device.findObject(By.descContains(title).clickable(true)) ?: device.wait(Until.findObject(By.textContains(title)), 1_000))?.let { return it }
        }
        return null
    }

    /** Scrolls the sidebar's rows by `sixteenths` of the screen, slowly enough not to fling. */
    private fun scrollSidebar(down: Boolean, sixteenths: Int = 3) {
        val x = device.displayWidth / 2
        val (from, to) = device.displayHeight / 2 to device.displayHeight / 2 - device.displayHeight * sixteenths / 16
        if (down) device.swipe(x, from, x, to, 40) else device.swipe(x, to, x, from, 40)
        Thread.sleep(300)
        // The accessibility cache keeps the rows from before the scroll.
        if (Build.VERSION.SDK_INT >= 34) instrumentation.uiAutomation.clearCache()
    }

    /** Where the swipes go across: the height of the top bars, where nothing scrolls sideways, as code and tables do and take the swipe first. */
    private val swipeY: Int get() = device.displayHeight * 9 / 100

    private fun swipeRight() = device.swipe(device.displayWidth / 10, swipeY, device.displayWidth * 9 / 10, swipeY, 20)

    private fun swipeLeft() = device.swipe(device.displayWidth * 9 / 10, swipeY, device.displayWidth / 10, swipeY, 20)

    /** Types in the field that has the keyboard, as its keys would. */
    private fun type(text: String) {
        device.executeShellCommand("input text $text")
    }

    private fun keyboardShown(): Boolean = device.executeShellCommand("dumpsys input_method").contains("mInputShown=true")

    private fun waitForKeyboard(shownNow: Boolean): Boolean {
        repeat(15) {
            if (keyboardShown() == shownNow) return true
            Thread.sleep(200)
        }
        return false
    }

    /** Swipes the sidebar in, again if the client was still loading its threads. */
    private fun openSidebar() {
        repeat(3) {
            swipeRight()
            if (shown(newThread)) return
        }
    }

    @Test
    fun aSwipeToTheRightShowsTheSidebarAndOneBackHidesIt() {
        assertFalse(device.hasObject(newThread))
        swipeRight()
        assertTrue(shown(newThread))
        swipeLeft()
        assertTrue(gone(newThread))
    }

    @Test
    fun aThreadOpensFromTheSidebarAndScrolls() {
        openSidebar()
        val thread = row("Add API Rate Limiting") ?: return fail("no row")
        thread.click()
        assertTrue(gone(newThread))
        // Up and down is the transcript's, and leaves the sidebar where it is.
        device.swipe(device.displayWidth / 2, device.displayHeight / 3, device.displayWidth / 2, device.displayHeight * 2 / 3, 20)
        device.swipe(device.displayWidth / 2, device.displayHeight * 2 / 3, device.displayWidth / 2, device.displayHeight / 3, 20)
        assertFalse(device.hasObject(newThread))
    }

    @Test
    fun aSwipeToTheLeftShowsThePanelAndOneBackHidesItWithoutTheSidebar() {
        swipeLeft()
        assertTrue(shown(By.desc("Back")))
        swipeRight()
        assertTrue(gone(By.desc("Back")))
        assertTrue(shown(By.desc("Threads")))
        assertFalse(device.hasObject(newThread))
    }

    @Test
    fun thePanelsBackButtonHidesIt() {
        device.findObject(By.desc("Files and changes")).click()
        assertTrue(shown(By.desc("Back")))
        device.findObject(By.desc("Back")).click()
        assertTrue(gone(By.desc("Back")))
        assertTrue(shown(By.desc("Threads")))
    }

    /** On its side, the Screen tab's full screen opens again after it is left. */
    @Test
    fun theScreenGoesFullScreenAgainAfterLeavingItOnItsSide() {
        openSidebar()
        (row("Add API Rate Limiting") ?: return fail("no row")).click()
        device.wait(Until.findObject(By.desc("Files and changes")), 3_000).click()
        assertTrue(shown(By.desc("Back")))
        if (!shown(By.desc("Full screen"), 1_000)) {
            if (!device.hasObject(By.text("Open"))) device.findObject(By.desc("New tab")).click()
            (device.wait(Until.findObject(By.text("Screen")), 3_000) ?: return fail("no screen tab")).click()
        }
        device.setOrientationLeft()
        try {
            for (time in 1..2) {
                (device.wait(Until.findObject(By.desc("Full screen")), 5_000) ?: return fail("no full screen button $time")).click()
                assertTrue("full screen $time", shown(By.desc("Exit full screen"), 5_000))
                device.findObject(By.desc("Exit full screen")).click()
                assertTrue(gone(By.desc("Exit full screen")))
            }
        } finally {
            device.setOrientationNatural()
        }
    }

    @Test
    fun theSystemBackHidesThePanel() {
        device.findObject(By.desc("Files and changes")).click()
        assertTrue(shown(By.desc("Back")))
        device.pressBack()
        assertTrue(gone(By.desc("Back")))
    }

    @Test
    fun aTapOnALinearIssueOpensIt() {
        openSidebar()
        (row("Add API Rate Limiting") ?: return fail("no row")).click()
        device.wait(Until.findObject(By.desc("Files and changes")), 3_000).click()
        assertTrue(shown(By.desc("Back")))
        val linear = device.wait(Until.findObject(By.desc("Linear")), 5_000) ?: device.wait(Until.findObject(By.text("Linear")), 5_000)
        assertNotNull(linear)
        linear.click()
        val issue = device.wait(Until.findObject(By.descContains("ENG-1 Greet by name")), 10_000)
            ?: device.wait(Until.findObject(By.textContains("Greet by name")), 5_000)
        assertNotNull(issue)
        (device.findObject(By.desc("Search")) ?: device.findObject(By.text("Search"))).click()
        assertTrue(waitForKeyboard(true))
        issue.click()
        assertTrue(waitForKeyboard(false))
        assertTrue(shown(By.text("Work on Issue"), 10_000) || shown(By.desc("Work on Issue")))
        device.findObject(By.desc("Back")).click()
    }

    @Test
    fun aHoldOnAPictureOfTheMediaTabShowsItInTheChat() {
        openSidebar()
        (row("Screenshot of the Landing Page") ?: return fail("no row")).click()
        device.wait(Until.findObject(By.desc("Files and changes")), 3_000).click()
        assertTrue(shown(By.desc("Back")))
        device.wait(Until.findObject(By.desc("New tab")), 2_000)?.click()
        (device.wait(Until.findObject(By.text("Media")), 5_000) ?: return fail("no media")).click()
        val square = device.wait(Until.findObject(By.desc(Pattern.compile(".+\\.(png|jpe?g|webp|gif|svg|mp4|mov)"))), 10_000)
            ?: return fail("no picture")
        square.longClick()
        val show = By.text("Show in Chat")
        assertTrue(shown(show))
        device.findObject(show).click()
        assertTrue(gone(By.desc("Back")))
    }

    @Test
    fun aSwipeToTheRightOnAThreadInTheSidebarMarksItDone() {
        openSidebar()
        val thread = row("Use an F-String in Greet") ?: return fail("no row")
        // Across the whole row, as a finger does, not only its title.
        val y = thread.visibleBounds.centerY()
        device.swipe(device.displayWidth / 10, y, device.displayWidth * 19 / 20, y, 15)
        val undo = By.descContains("Undo")
        assertTrue(shown(undo) || shown(By.textContains("Undo")))
        // The swipe was the row's, so the sidebar is where it was.
        assertTrue(device.hasObject(newThread))
        (device.findObject(undo) ?: device.findObject(By.textContains("Undo"))).click()
        assertTrue(gone(By.textContains("Undo")))
    }

    @Test
    fun aHoldAndAMoveOnAThreadDragsItAboveAnotherAndTheOrderStays() {
        openSidebar()
        assertTrue(shown(newThread))
        val pairs = seeded.flatMapIndexed { index, title -> seeded.drop(index + 1).map { title to it } }
        val (oneTitle, otherTitle) = pairs.firstOrNull { (a, b) -> bothShown(a, b) != null } ?: return fail("no rows")
        val (one, other) = bothShown(oneTitle, otherTitle) ?: return fail("no rows")
        val (upper, lower) = if (one.visibleBounds.top < other.visibleBounds.top) one to other else other to one
        val upperTitle = if (upper === one) oneTitle else otherTitle
        val lowerTitle = if (upper === one) otherTitle else oneTitle
        val from = lower.visibleBounds
        val to = upper.visibleBounds
        lower.drag(Point(to.centerX(), to.top + to.height() / 6), 400)
        assertTrue(ordered(lowerTitle, upperTitle))
        assertTrue(device.hasObject(newThread))
        launch()
        openSidebar()
        assertTrue(ordered(lowerTitle, upperTitle))
        assertTrue(from.height() > 0)
    }

    @Test
    fun aHoldOnAThreadBringsUpItsMenu() {
        openSidebar()
        val thread = row("Screenshot of the Landing Page") ?: return fail("no row")
        thread.longClick()
        val rename = By.text("Rename")
        assertTrue(shown(rename))
        device.findObject(rename).click()
        assertTrue(shown(By.text("Rename thread")))
        device.findObject(By.text("Cancel")).click()
        assertTrue(gone(By.text("Rename thread")))
    }

    /** Whether the sidebar lists the one thread's row over the other's, once both are drawn. */
    private fun ordered(title: String, other: String): Boolean {
        repeat(10) {
            val (one, two) = bothShown(title, other) ?: return@repeat Thread.sleep(1_000)
            if (one.visibleBounds.top < two.visibleBounds.top) return true
            Thread.sleep(1_000)
        }
        return false
    }

    /** The seeded threads, two of which show at once in the sidebar however many bots' rows come between them. */
    private val seeded = listOf("Use an F-String in Greet", "Add API Rate Limiting", "Screenshot of the Landing Page")

    /** The two threads' rows, the sidebar scrolled from its top by small steps till both show at once. */
    private fun bothShown(title: String, other: String): Pair<UiObject2, UiObject2>? {
        repeat(2) { scrollSidebar(down = false, sixteenths = 6) }
        repeat(10) { step ->
            if (step > 0) scrollSidebar(down = true, sixteenths = 2)
            val one = device.wait(Until.findObject(By.text(title)), 1_000)
            val two = device.findObject(By.text(other))
            if (one != null && two != null) return one to two
        }
        return null
    }

    /**
     * A finger slid sideways across the usage chart points at the day under it, which the legend
     * then names, and leaves the page where it is. One slid up the chart scrolls the page. One slid
     * across the cells of when the user works picks the cell it ends on.
     */
    @Test
    fun aFingerSlidAcrossTheUsageChartsPointsAtWhatIsUnderItAndOneSlidUpScrollsThePage() {
        openSidebar()
        device.findObject(By.desc("Account")).click()
        device.wait(Until.findObject(By.text("Usage")), 3_000).click()
        device.wait(Until.findObject(By.text("Activity")), 3_000).click()
        val heading = device.wait(Until.findObject(By.text("Over time")), 10_000) ?: return fail("no chart")
        val below = device.wait(Until.findObject(By.text("When you work")), 10_000) ?: return fail("no heatmap")
        device.wait(Until.findObject(By.text(Pattern.compile("^[0-9].* \\([0-9]+%\\)$"))), 10_000) ?: return fail("no activity")
        val pointedDay = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$"))
        assertFalse(shown(pointedDay, 1_000))
        val top = settled(heading)
        val turns = device.findObject(By.text("Turns")) ?: return fail("no measures")
        val y = (turns.visibleBounds.bottom + below.visibleBounds.top) / 2
        val width = device.displayWidth
        device.swipe(width / 5, y, width * 7 / 10, y, 40)
        assertTrue(shown(pointedDay))
        assertEquals(top, settled(heading))
        dragAndRest(width / 5, y, width / 5, y - device.displayHeight / 4)
        assertTrue(settled(heading) < top - device.displayHeight / 20)
        dragAndRest(width / 2, below.visibleBounds.top, width / 2, device.displayHeight / 5)
        settled(below)
        readAfresh()
        val cellSaid = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*,.*· .* turns?$"))
        val above = device.wait(Until.findObject(By.text("Messages sent")), 3_000) ?: return fail("no hour measures")
        val said = device.wait(Until.findObject(cellSaid), 3_000) ?: return fail("no cell said")
        val latest = said.text
        val cellsY = (above.visibleBounds.bottom + said.visibleBounds.top) / 2
        device.swipe(width / 5, cellsY, width * 3 / 5, cellsY, 40)
        assertTrue(shown(By.text(Pattern.compile("^(?!" + Pattern.quote(latest) + "$).*· .* turns?$"))))
    }

    /**
     * A day tapped on the usage chart stays while a button beside it is pressed, and a tap on the
     * page off the charts lets it go, so that the legend says the whole period again.
     */
    @Test
    fun aTapOffTheUsageChartsLetsGoTheDayTheyPointAt() {
        openSidebar()
        device.findObject(By.desc("Account")).click()
        device.wait(Until.findObject(By.text("Usage")), 3_000).click()
        device.wait(Until.findObject(By.text("Activity")), 3_000).click()
        val heading = device.wait(Until.findObject(By.text("Over time")), 10_000) ?: return fail("no chart")
        val below = device.wait(Until.findObject(By.text("When you work")), 10_000) ?: return fail("no heatmap")
        device.wait(Until.findObject(By.text(Pattern.compile("^[0-9].* \\([0-9]+%\\)$"))), 10_000) ?: return fail("no activity")
        val pointedDay = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$"))
        assertFalse(shown(pointedDay, 1_000))
        val turns = device.findObject(By.text("Turns")) ?: return fail("no measures")
        device.click(device.displayWidth * 3 / 5, (turns.visibleBounds.bottom + below.visibleBounds.top) / 2)
        assertTrue(shown(pointedDay))
        turns.click()
        assertTrue(shown(pointedDay))
        heading.click()
        assertTrue(gone(pointedDay))
    }

    /** Closes the open sheet with the system's back, as Android's sheets have no close button; a first back may only put the keyboard away. */
    private fun closeSheet(title: BySelector) {
        repeat(3) {
            device.pressBack()
            if (gone(title, 1_500)) return
        }
    }

    @Test
    fun settingsOpenInASheetWhoseSectionsPushAndCloseTakesThemAway() {
        openSidebar()
        device.findObject(By.desc("Account")).click()
        device.wait(Until.findObject(By.text("Settings")), 3_000).click()
        assertTrue(shown(By.text("Servers")))
        device.findObject(By.text("Servers")).click()
        assertTrue(shown(By.desc("Back")) || shown(By.desc("Settings")))
        device.pressBack()
        assertTrue(shown(By.text("General")))
        closeSheet(By.text("General"))
        assertTrue(gone(By.text("General")))
        assertTrue(shown(newThread))
    }

    @Test
    fun commandsOpenInASheetWhosePagesPushAndCloseTakesThemAway() {
        openSidebar()
        device.findObject(By.desc("Commands")).click()
        assertTrue(shown(By.text("Commands")))
        device.wait(Until.findObject(By.textStartsWith("Add a project")), 3_000).click()
        assertTrue(shown(By.text("Add a Project")))
        device.wait(Until.findObject(By.textStartsWith("New project")), 3_000).click()
        assertTrue(shown(By.text("New Project")))
        assertTrue(waitForKeyboard(true))
        // The sheet rises over the keyboard first; a tap while it still moves can miss the button.
        Thread.sleep(600)
        device.wait(Until.findObject(By.desc("Back")), 3_000).click()
        if (!shown(By.text("Add a Project"), 1_500)) device.wait(Until.findObject(By.desc("Back")), 1_000)?.click()
        assertTrue(shown(By.text("Add a Project")))
        // The system's back, as iOS's swipe from the edge.
        device.pressBack()
        if (!shown(By.text("Commands"), 1_000)) device.pressBack()
        closeSheet(By.text("Commands"))
        assertTrue(gone(By.text("Commands")))
        assertTrue(shown(newThread))
    }

    /** Commands find only in a thread open on the main screen, which it names, and put the sidebar away to show it. */
    @Test
    fun commandsFindInTheOpenThreadOnly() {
        val find = By.text("Search in thread")
        openSidebar()
        device.findObject(newThread).click()
        openSidebar()
        device.findObject(By.desc("Commands")).click()
        assertTrue(shown(By.text("Commands")))
        assertFalse(device.hasObject(find))
        closeSheet(By.text("Commands"))
        assertTrue(gone(By.text("Commands")))
        val thread = row("Add API Rate Limiting") ?: return fail("no row")
        thread.click()
        assertTrue(gone(newThread))
        openSidebar()
        device.findObject(By.desc("Commands")).click()
        assertTrue(shown(find))
        assertTrue(device.hasObject(By.text("Add API Rate Limiting")))
        device.findObject(find).click()
        assertTrue(shown(By.descStartsWith("Next match")))
        assertTrue(waitForKeyboard(true))
        assertFalse(device.hasObject(newThread))
    }

    /** The thread's title opens its menu, whose Search in thread opens the search bar on it. */
    @Test
    fun theTitleOpensTheThreadsMenu() {
        openSidebar()
        val thread = row("Add API Rate Limiting") ?: return fail("no row")
        thread.click()
        assertTrue(gone(newThread))
        val menu = By.desc("Thread menu")
        assertTrue(shown(menu))
        device.findObject(menu).click()
        assertTrue(shown(By.text("Rename")))
        device.findObject(By.text("Search in thread")).click()
        assertTrue(shown(By.descStartsWith("Next match")))
    }

    @Test
    fun aTapBesideTheSidebarsSearchPutsTheKeyboardAway() {
        openSidebar()
        searchField().click()
        assertTrue(waitForKeyboard(true))
        device.findObject(By.desc("Motile")).click()
        assertTrue(waitForKeyboard(false))
        assertTrue(device.hasObject(newThread))
    }

    @Test
    fun theSidebarsSearchTakesItsLineUntilItIsClosed() {
        openSidebar()
        searchField().click()
        type("api")
        val close = By.desc("Close search")
        assertTrue(shown(close))
        assertFalse(device.hasObject(newThread))
        device.findObject(close).click()
        assertTrue(waitForKeyboard(false))
        assertTrue(shown(newThread))
    }

    @Test
    fun theSidebarsSearchFindsAThreadByItsMessagesAndOpensIt() {
        openSidebar()
        searchField().click()
        type("handlers")
        val found = device.wait(Until.findObject(By.textContains("reach the handlers")), 5_000) ?: return fail("nothing found")
        found.click()
        assertTrue(gone(newThread))
        openSidebar()
        assertTrue(shown(newThread))
    }

    @Test
    fun aTapBesideTheComposersTextBringsTheKeyboard() {
        val composer = device.wait(Until.findObject(By.desc("Message")), 10_000) ?: device.wait(Until.findObject(By.clazz("android.widget.EditText")), 5_000)
        assertNotNull(composer)
        val bounds = composer.visibleBounds
        device.click(bounds.centerX(), bounds.top - 5)
        assertTrue(waitForKeyboard(true))
    }

    /** A hold on Send while the agent works sends the message the other way: queued, as the settings steer. */
    @Test
    fun aHoldOnSendWhileTheAgentWorksQueuesTheMessage() {
        try {
            openSidebar()
            device.findObject(newThread).click()
            assertTrue(gone(newThread))
            val composer = device.wait(Until.findObject(By.clazz("android.widget.EditText")), 10_000) ?: return fail("no composer")
            composer.click()
            type("look%sover%sgreet.py%sslowly")
            device.findObject(By.desc("Send")).click()
            assertTrue(shown(By.desc("Stop"), 5_000))
            type("then%sthe%sREADME")
            device.wait(Until.findObject(By.desc("Send")), 3_000)?.longClick() ?: return fail("no send")
            device.wait(Until.findObject(By.text("Queue")), 3_000)?.click() ?: return fail("no menu")
            assertTrue(shown(By.text("Queued"), 5_000))
            device.findObject(By.desc("Stop"))?.click()
            assertTrue(gone(By.desc("Stop"), 10_000))
        } finally {
            device.pressBack()
            deleteThread("Look Over greet.py")
        }
    }

    /** A finger dragged on a map pans it: the transcript stays where it is and the sidebar doesn't come in. */
    @Test
    fun aFingerDraggedOnAMapPansItAndLeavesTheTranscript() {
        try {
            openSidebar()
            device.findObject(newThread).click()
            assertTrue(gone(newThread))
            send("show the ui map")
            send("show the ui map")
            val map = lastShown(By.desc("Map")) ?: return fail("no map")
            val title = lastShown(By.text("San Francisco, your way")) ?: return fail("no title")
            val top = title.visibleBounds.top
            val before = lastShown(By.desc("Coit Tower"))?.visibleBounds?.centerY() ?: return fail("no pin")
            val bounds = map.visibleBounds
            val x = bounds.centerX()
            val y = bounds.top + bounds.height() * 2 / 5
            device.swipe(x, y, x, y + bounds.height() / 4, 40)
            val pan = bounds.height() / 8
            assertTrue(
                within(5_000) {
                    val pin = device.findObjects(By.desc("Coit Tower")).lastOrNull { it.visibleBounds.height() > 0 }
                    (pin?.visibleBounds?.centerY() ?: before) > before + pan
                },
            )
            // Once the map has stopped, the transcript is where it was and the pin stayed moved.
            assertEquals(top, settled(title))
            val pin = device.findObjects(By.desc("Coit Tower")).lastOrNull { it.visibleBounds.height() > 0 }
            assertTrue((pin?.visibleBounds?.centerY() ?: before) > before + pan)
            device.swipe(bounds.left + bounds.width() / 10, y, bounds.right - bounds.width() / 10, y, 40)
            assertFalse(shown(newThread, 1_000))
        } finally {
            deleteThread("San Francisco, Your Way")
        }
    }

    /**
     * A finger that lands on a program's canvas while the transcript still flings is the
     * transcript's: it stops the transcript there and drags it, and the page never sees it.
     */
    @Test
    fun aDragOnAProgramsCanvasWhileTheTranscriptFlingsScrollsTheTranscript() {
        try {
            openSidebar()
            device.findObject(newThread).click()
            assertTrue(gone(newThread))
            send("show the ui html")
            send("show the ui html")
            val page = lastShown(By.clazz("android.webkit.WebView"))?.visibleBounds ?: return fail("no page")
            val title = lastShown(By.text("Take a little break")) ?: return fail("no title")
            val dp = instrumentation.context.resources.displayMetrics.density
            val top = settled(title)
            val x = page.centerX()
            val start = title.visibleBounds.centerY()
            val fling = (0..10).map { Touch(x, start + (it * 6 * dp).toInt(), it * 15L) }
            drag(fling)
            assertTrue(settled(title) > top + 60 * dp)
            val besideX = page.left - (8 * dp).toInt()
            val besideY = page.bottom + (40 * dp).toInt()
            drag((0..50).map { Touch(besideX, besideY - (it * 10 * dp).toInt(), it * 20L) } + Touch(besideX, besideY - (500 * dp).toInt(), 1_200))
            assertEquals(top, settled(title))
            val canvasY = page.top + (250 * dp).toInt()
            drag(fling)
            drag(listOf(Touch(x, canvasY, 50)) + (1..30).map { Touch(x, canvasY - (it * 13 * dp).toInt(), 50 + it * 20L) } + Touch(x, canvasY - (390 * dp).toInt(), 850))
            assertEquals(top, settled(title))
        } finally {
            deleteThread("Catch the Dot")
        }
    }

    private data class Touch(val x: Int, val y: Int, val at: Long)

    /**
     * Moves a finger along the touches, each where it is and when in milliseconds, lifting it at the
     * last, as the screen reports a finger: UiDevice waits for the client to settle between gestures,
     * so a finger couldn't land while the transcript still flings.
     */
    private fun drag(touches: List<Touch>) {
        val down = SystemClock.uptimeMillis()
        touches.forEachIndexed { index, touch ->
            val action = when (index) {
                0 -> MotionEvent.ACTION_DOWN
                touches.lastIndex -> MotionEvent.ACTION_UP
                else -> MotionEvent.ACTION_MOVE
            }
            SystemClock.sleep((down + touch.at - SystemClock.uptimeMillis()).coerceAtLeast(0))
            val event = MotionEvent.obtain(down + touches.first().at, down + touch.at, action, touch.x.toFloat(), touch.y.toFloat(), 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            instrumentation.uiAutomation.injectInputEvent(event, false)
            event.recycle()
        }
    }

    /** Drops what UiAutomator kept of the screen, which still holds what a scroll took away and misses what it brought. */
    private fun readAfresh() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) InstrumentationRegistry.getInstrumentation().uiAutomation.clearCache()
    }

    /** A finger dragged from one place to another that rests there before it lifts, so that the page doesn't fling on. */
    private fun dragAndRest(fromX: Int, fromY: Int, toX: Int, toY: Int) {
        val to = Point(toX, toY)
        device.swipe(arrayOf(Point(fromX, fromY), to, to), 40)
    }

    /** Where the view's top is once the rows around it stop moving. */
    private fun settled(view: UiObject2): Int {
        var top = view.visibleBounds.top
        repeat(10) {
            Thread.sleep(1_000)
            val now = view.visibleBounds.top
            if (now == top) return top
            top = now
        }
        return top
    }

    /** Sends a message and waits for its reply. */
    private fun send(message: String) {
        val composer = device.wait(Until.findObject(By.clazz("android.widget.EditText")), 10_000) ?: return fail("no composer")
        composer.click()
        type(message.replace(" ", "%s"))
        device.findObject(By.desc("Send")).click()
        shown(By.desc("Stop"), 5_000)
        assertTrue(gone(By.desc("Stop"), 30_000))
        device.pressBack()
        waitForKeyboard(false)
        Thread.sleep(2_000)
    }

    /** The last of the views on the screen, once one is. */
    private fun lastShown(selector: BySelector): UiObject2? {
        repeat(30) {
            device.findObjects(selector).lastOrNull { it.visibleBounds.height() > 0 }?.let { return it }
            Thread.sleep(1_000)
        }
        return null
    }

    /** Deletes every thread of the title, those a run before left too. */
    private fun deleteThread(title: String) {
        openSidebar()
        repeat(5) {
            val thread = row(title) ?: return
            thread.longClick()
            repeat(2) {
                val delete = device.wait(Until.findObject(By.text("Delete")), 3_000) ?: return
                delete.click()
            }
            if (!gone(By.textContains(title), 5_000)) return@repeat
            // Its server only deletes it once the offer to undo it goes, before the next test stops the client.
            SystemClock.sleep(11_000)
            return
        }
        fail("$title stays")
    }

    private fun searchField(): UiObject2 =
        device.wait(Until.findObject(By.desc("Search")), 3_000) ?: device.wait(Until.findObject(By.text("Search")), 3_000)

    /** A hold on a reply's word selects it, and the selection stays once the finger lifts. */
    @Test
    fun aHoldOnAReplySelectsAWordThatStaysOnceTheFingerLifts() {
        openSidebar()
        val thread = row("Add API Rate Limiting") ?: return fail("no row")
        thread.click()
        assertTrue(gone(newThread))
        val reply = device.wait(Until.findObject(By.textContains("bucket lives in memory")), 10_000) ?: return fail("no reply")
        val bounds = reply.visibleBounds
        val (x, y) = bounds.left + bounds.width() / 4 to bounds.top + 20
        device.swipe(x, y, x, y, 160)
        val copy = By.text("Copy")
        assertTrue(shown(copy))
        Thread.sleep(1_000)
        assertTrue(device.hasObject(copy))
    }

    /**
     * A hold on a program's text selects a word of it to copy, and with the word selected a drag on
     * the program's text still scrolls the transcript, as on a reply's.
     */
    @Test
    fun aHoldOnAProgramsTextSelectsAWordAndADragOnItStillScrolls() {
        try {
            openSidebar()
            device.findObject(newThread).click()
            assertTrue(gone(newThread))
            send("show the ui drones")
            val caption = lastShown(By.textStartsWith("Illustrative. Fixed costs cover")) ?: return fail("no program")
            settled(caption)
            val bounds = caption.visibleBounds
            val (x, y) = bounds.left + bounds.width() / 10 to bounds.centerY()
            device.swipe(x, y, x, y, 160)
            assertTrue(shown(By.text("Copy")))
            val dp = instrumentation.context.resources.displayMetrics.density
            val top = settled(caption)
            val dragX = bounds.left + bounds.width() * 7 / 10
            dragAndRest(dragX, y, dragX, y + (160 * dp).toInt())
            assertTrue(settled(caption) > top + 100 * dp)
        } finally {
            deleteThread("The Drone Photography Market")
        }
    }

    private fun fail(message: String) {
        assertEquals("", message)
    }
}
