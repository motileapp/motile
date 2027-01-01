package app.motile.gestures

import android.content.Intent
import android.graphics.Point
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import org.junit.After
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

    private val cleanups = mutableListOf<() -> Unit>()

    /** Cleans up once the test ends, however it ends. JUnit then tells of both when the test and its cleanup fail. */
    private fun afterwards(cleanup: () -> Unit) {
        cleanups += cleanup
    }

    @After
    fun cleanUp() = cleanups.forEach { it() }

    /** The client's, as the keyboard has a button of the same name. */
    private val back = By.desc("Back").pkg(packageName)
    private val newThread: BySelector get() = By.desc("New thread")

    private fun shown(selector: BySelector, timeout: Long = 3_000): Boolean = within(timeout) { device.hasObject(selector) }

    private fun gone(selector: BySelector, timeout: Long = 3_000): Boolean = within(timeout) { !device.hasObject(selector) }

    /** Presses the view once it is there and has stopped moving, as a tap on a sheet that still slides in misses. */
    private fun press(selector: BySelector) = press("$selector") { device.findObject(selector) }

    private fun press(what: String, find: () -> UiObject2?) {
        val pressed = within(10_000) {
            val view = find() ?: return@within false
            val place = view.visibleBounds
            Thread.sleep(100)
            if (view.visibleBounds != place) return@within false
            view.click()
            true
        }
        assertTrue("$what can be pressed", pressed)
    }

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

    /** Opens the thread from the sidebar, at its end, wherever an earlier test left it. */
    private fun openThread(title: String) {
        openSidebar()
        assertNotNull("no row", row(title))
        press(title) { device.findObject(By.descContains(title).clickable(true)) ?: device.findObject(By.textContains(title)) }
        assertTrue(gone(newThread))
        if (shown(By.desc("Scroll to end"), 1_000)) press(By.desc("Scroll to end"))
    }

    /** Opens the page in a new tab of the open thread's panel, which keeps the tabs of earlier tests. */
    private fun openPanel(page: String) {
        press(By.desc("Files and changes"))
        assertTrue(shown(back))
        if (shown(By.desc("New tab"), 2_000)) press(By.desc("New tab"))
        press(page) { device.findObjects(By.text(page)).lastOrNull() }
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

    /**
     * Types in the field that has the keyboard, as its keys would, again if it lost some while the keyboard came in.
     * The field then ends with what is [shown]: all of it but a skill's name, which is a chip.
     */
    private fun type(text: String, shown: String = text) {
        val field = By.clazz("android.widget.EditText").focused(true)
        assertTrue(waitForKeyboard(true))
        repeat(3) {
            device.executeShellCommand("input text ${text.replace(" ", "%s")}")
            if (within(5_000) { device.findObject(field)?.text?.endsWith(shown, ignoreCase = true) == true }) return
            device.findObject(field)?.clear()
        }
        fail("$text isn't typed")
    }

    private fun keyboardShown(): Boolean = device.executeShellCommand("dumpsys input_method").contains("mInputShown=true")

    private fun waitForKeyboard(shownNow: Boolean): Boolean = within(10_000) { keyboardShown() == shownNow }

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
        openThread("Add API Rate Limiting")
        // Up and down is the transcript's, and leaves the sidebar where it is.
        device.swipe(device.displayWidth / 2, device.displayHeight / 3, device.displayWidth / 2, device.displayHeight * 2 / 3, 20)
        device.swipe(device.displayWidth / 2, device.displayHeight * 2 / 3, device.displayWidth / 2, device.displayHeight / 3, 20)
        assertFalse(device.hasObject(newThread))
    }

    @Test
    fun aSwipeToTheLeftShowsThePanelAndOneBackHidesItWithoutTheSidebar() {
        swipeLeft()
        assertTrue(shown(back))
        swipeRight()
        assertTrue(gone(back))
        assertTrue(shown(By.desc("Threads")))
        assertFalse(device.hasObject(newThread))
    }

    /** The panel's tabs keep a swipe that starts on them, with nothing more to scroll to either. */
    @Test
    fun aSwipeToTheRightOnThePanelsTabsLeavesThePanel() {
        openThread("Use an F-String in Greet")
        openPanel("Agents")
        assertTrue(shown(By.desc("New tab")))
        repeat(2) {
            device.swipe(device.displayWidth * 3 / 10, swipeY, device.displayWidth * 9 / 10, swipeY, 20)
            assertFalse(gone(back, 1_000))
        }
        press(back)
        assertTrue(gone(back))
    }

    @Test
    fun thePanelsBackButtonHidesIt() {
        openThread("Use an F-String in Greet")
        press(By.desc("Files and changes"))
        assertTrue(shown(back))
        press(back)
        assertTrue(gone(back))
        assertTrue(shown(By.desc("Threads")))
    }

    /** On its side, the Screen tab's full screen opens again after it is left. */
    @Test
    fun theScreenGoesFullScreenAgainAfterLeavingItOnItsSide() {
        openThread("Add API Rate Limiting")
        openPanel("Screen")
        device.setOrientationLeft()
        try {
            for (time in 1..2) {
                press(By.desc("Full screen"))
                assertTrue("full screen $time", shown(By.desc("Exit full screen"), 5_000))
                press(By.desc("Exit full screen"))
                assertTrue(gone(By.desc("Exit full screen")))
            }
        } finally {
            device.setOrientationNatural()
        }
    }

    @Test
    fun theSystemBackHidesThePanel() {
        openThread("Use an F-String in Greet")
        press(By.desc("Files and changes"))
        assertTrue(shown(back))
        device.pressBack()
        assertTrue(gone(back))
    }

    @Test
    fun aTapOnALinearIssueOpensIt() {
        openThread("Add API Rate Limiting")
        openPanel("Linear")
        val issue = { device.findObject(By.descContains("ENG-1 Greet by name")) ?: device.findObject(By.textContains("Greet by name")) }
        assertTrue(within(15_000) { issue() != null })
        press("Search") { searchField() }
        assertTrue(waitForKeyboard(true))
        press("the issue", issue)
        assertTrue(waitForKeyboard(false))
        assertTrue(shown(By.text("Work on Issue"), 10_000) || shown(By.desc("Work on Issue")))
        press(back)
    }

    @Test
    fun aHoldOnAPictureOfTheMediaTabShowsItInTheChat() {
        openThread("Screenshot of the Landing Page")
        openPanel("Media")
        val square = device.wait(Until.findObject(By.desc(Pattern.compile(".+\\.(png|jpe?g|webp|gif|svg|mp4|mov)"))), 10_000)
            ?: return fail("no picture")
        square.longClick()
        val show = By.text("Show in Chat")
        assertTrue(shown(show))
        press(show)
        assertTrue(gone(back))
    }

    @Test
    fun aTapOnTheThreadLandsWhileTheSidebarStillSlidesAway() {
        openThread("Use an F-String in Greet")
        val panel = device.findObject(By.desc("Files and changes")).visibleCenter
        openSidebar()
        val thread = row("Use an F-String in Greet")?.visibleCenter ?: return fail("no row")
        try {
            // Ten times as slow, the thread is all but in place well before it is still.
            device.executeShellCommand("settings put global animator_duration_scale 10")
            Thread.sleep(500)
            device.click(thread.x, thread.y)
            Thread.sleep(2_600)
            device.click(panel.x, panel.y)
        } finally {
            device.executeShellCommand("settings put global animator_duration_scale 1")
        }
        assertTrue(shown(back, 10_000))
        press(back)
    }

    @Test
    fun swipesInTheViewerGoThroughTheMediaTabsPicturesInItsOrder() {
        afterwards { deleteThread("Effort Level Icons") }
        openSidebar()
        press(newThread)
        assertTrue(gone(newThread))
        send("show the icons")
        openPanel("Media")
        val newest = By.desc("mark-white.svg")
        assertTrue(shown(newest, 10_000))
        press(newest)
        assertTrue(viewerOpen("5 of 5"))
        val (left, right, y) = Triple(device.displayWidth / 10, device.displayWidth * 9 / 10, device.displayHeight / 2)
        device.swipe(right, y, left, y, 20)
        assertTrue(shown(By.text("4 of 5")))
        assertTrue(shown(By.text("mark-black.svg")))
        device.swipe(left, y, right, y, 20)
        assertTrue(shown(By.text("5 of 5")))
        assertTrue(shown(By.text("mark-white.svg")))
        device.pressBack()
        press(back)
    }

    @Test
    fun swipesFromAPictureTheAgentSentGoThroughAllOfTheThreadsPictures() {
        afterwards { deleteThread("Effort Level Icons") }
        openSidebar()
        press(newThread)
        assertTrue(gone(newThread))
        send("show the icons")
        send("send the screenshot along the way")
        val sent = By.desc("The landing page")
        assertTrue(shown(sent, 10_000))
        press(sent)
        assertTrue(viewerOpen("6 of 6"))
        val (left, right, y) = Triple(device.displayWidth / 10, device.displayWidth * 9 / 10, device.displayHeight / 2)
        device.swipe(left, y, right, y, 20)
        assertTrue(shown(By.text("5 of 6")))
        assertTrue(shown(By.text("mark-white.svg")))
        device.swipe(right, y, left, y, 20)
        assertTrue(shown(By.text("6 of 6")))
        assertTrue(shown(By.text("screenshot.png")))
        device.pressBack()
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
        press("Undo") { device.findObject(undo) ?: device.findObject(By.textContains("Undo")) }
        assertTrue(gone(By.textContains("Undo")))
    }

    @Test
    fun aHoldAndAMoveOnAThreadDragsItAboveAnotherAndTheOrderStays() {
        openSidebar()
        assertTrue(shown(newThread))
        val (oneTitle, otherTitle) = "Add API Rate Limiting" to "Screenshot of the Landing Page"
        val (one, other) = bothShown(oneTitle, otherTitle) ?: return fail("no rows")
        settled(one)
        val (upper, lower) = if (one.visibleBounds.top < other.visibleBounds.top) one to other else other to one
        val upperTitle = if (upper === one) oneTitle else otherTitle
        val lowerTitle = if (upper === one) otherTitle else oneTitle
        val from = lower.visibleBounds
        val to = upper.visibleBounds
        carry(from, Point(to.centerX(), to.top + to.height() / 6))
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
        press(rename)
        assertTrue(shown(By.text("Rename Thread")))
        press(By.text("Cancel"))
        assertTrue(gone(By.text("Rename Thread")))
    }

    @Test
    fun aBotsDetailsOpenItsChatOverTheSidebar() {
        openSidebar()
        val bot = row("Nap") ?: return fail("no row")
        bot.longClick()
        press(By.text("Details"))
        press(By.text("Open Chat"))
        assertTrue(gone(By.text("Open Chat")))
        assertTrue(gone(newThread))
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

    /**
     * The two threads' rows, the sidebar scrolled from its top by small steps till both are clear of
     * its end, past which a lifted row scrolls it.
     */
    private fun bothShown(title: String, other: String): Pair<UiObject2, UiObject2>? {
        repeat(2) { scrollSidebar(down = false, sixteenths = 6) }
        var both: Pair<UiObject2, UiObject2>? = null
        repeat(10) { step ->
            if (step > 0) scrollSidebar(down = true, sixteenths = 2)
            readAfresh()
            val one = device.wait(Until.findObject(By.text(title)), 1_000)
            val two = device.findObject(By.text(other))
            if (one == null || two == null) return@repeat
            both = one to two
            val end = generateSequence(one) { it.parent }.firstOrNull { it.isScrollable }?.visibleBounds?.bottom ?: return both
            if (maxOf(one.visibleBounds.bottom, two.visibleBounds.bottom) + device.displayHeight / 10 < end) return both
        }
        return both
    }

    /**
     * A finger slid sideways across the usage chart points at the day under it, which the legend
     * then names, and leaves the page where it is. One slid up the chart scrolls the page. One slid
     * across the cells of when the user works picks the cell it ends on.
     */
    @Test
    fun aFingerSlidAcrossTheUsageChartsPointsAtWhatIsUnderItAndOneSlidUpScrollsThePage() {
        openSidebar()
        press(By.desc("Account"))
        press(By.text("Usage"))
        press(By.text("Activity"))
        val heading = device.wait(Until.findObject(By.text("Over Time")), 10_000) ?: return fail("no chart")
        device.wait(Until.findObject(By.text(Pattern.compile("^[0-9].* \\([0-9]+%\\)$"))), 10_000) ?: return fail("no activity")
        val pointedDay = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$"))
        assertFalse(shown(pointedDay, 1_000))
        val top = settled(heading)
        val turns = device.findObject(By.text("Turns")) ?: return fail("no measures")
        val total = device.findObject(By.text("Total")) ?: return fail("no legend")
        val y = (turns.visibleBounds.bottom + total.visibleBounds.top) / 2
        val width = device.displayWidth
        device.swipe(width / 5, y, width * 7 / 10, y, 40)
        assertTrue(shown(pointedDay))
        assertEquals(top, settled(heading))
        dragAndRest(width / 5, y, width / 5, y - device.displayHeight / 4)
        assertTrue(settled(heading) < top - device.displayHeight / 20)
        readAfresh()
        val below = device.wait(Until.findObject(By.text("When You Work")), 3_000) ?: return fail("no heatmap")
        dragAndRest(width / 2, below.visibleBounds.top, width / 2, device.displayHeight / 5)
        settled(below)
        readAfresh()
        val cellSaid = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*,.*· .* turns?$"))
        val above = device.wait(Until.findObject(By.text("Messages Sent")), 3_000) ?: return fail("no hour measures")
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
        press(By.desc("Account"))
        press(By.text("Usage"))
        press(By.text("Activity"))
        val heading = device.wait(Until.findObject(By.text("Over Time")), 10_000) ?: return fail("no chart")
        device.wait(Until.findObject(By.text(Pattern.compile("^[0-9].* \\([0-9]+%\\)$"))), 10_000) ?: return fail("no activity")
        val pointedDay = By.text(Pattern.compile("^(Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*[ ,][^·]+$"))
        assertFalse(shown(pointedDay, 1_000))
        val turns = device.findObject(By.text("Turns")) ?: return fail("no measures")
        val total = device.findObject(By.text("Total")) ?: return fail("no legend")
        device.click(device.displayWidth * 3 / 5, (turns.visibleBounds.bottom + total.visibleBounds.top) / 2)
        assertTrue(shown(pointedDay))
        press(By.text("Turns"))
        assertTrue(shown(pointedDay))
        press(By.text("Over Time"))
        assertTrue(gone(pointedDay))
    }

    /** Closes the open sheet with the system's back, as Android's sheets have no close button; a first back may only put the keyboard away. */
    private fun closeSheet(title: BySelector) {
        repeat(3) {
            if (gone(title, 0)) return
            device.pressBack()
            if (gone(title, 1_500)) return
        }
    }

    @Test
    fun settingsOpenInASheetWhoseSectionsPushAndCloseTakesThemAway() {
        openSidebar()
        press(By.desc("Account"))
        press(By.text("Settings"))
        assertTrue(shown(By.text("Servers")))
        press(By.text("Servers"))
        assertTrue(shown(back) || shown(By.desc("Settings")))
        device.pressBack()
        assertTrue(shown(By.text("General")))
        closeSheet(By.text("General"))
        assertTrue(gone(By.text("General")))
        assertTrue(shown(newThread))
    }

    @Test
    fun commandsOpenInASheetWhosePagesPushAndCloseTakesThemAway() {
        openSidebar()
        // An open thread's own commands would put Add Project out of sight.
        press(newThread)
        openSidebar()
        press(By.desc("Commands"))
        assertTrue(shown(By.text("Commands")))
        press(By.textStartsWith("Add Project"))
        assertTrue(shown(By.text("Add Project")))
        press(By.textStartsWith("New Project"))
        assertTrue(shown(By.text("New Project")))
        assertTrue(waitForKeyboard(true))
        press(back)
        assertTrue(shown(By.text("Add Project")))
        // The system's back, as iOS's swipe from the edge. The first may only put the keyboard away.
        device.pressBack()
        if (!shown(By.text("Commands"))) device.pressBack()
        assertTrue(shown(By.text("Commands")))
        closeSheet(By.text("Commands"))
        assertTrue(gone(By.text("Commands")))
        assertTrue(shown(newThread))
    }

    /** Commands find only in a thread open on the main screen, which it names, and put the sidebar away to show it. */
    @Test
    fun commandsFindInTheOpenThreadOnly() {
        val find = By.text("Search in Thread")
        openSidebar()
        press(newThread)
        openSidebar()
        press(By.desc("Commands"))
        assertTrue(shown(By.text("Commands")))
        assertFalse(device.hasObject(find))
        closeSheet(By.text("Commands"))
        assertTrue(gone(By.text("Commands")))
        openThread("Add API Rate Limiting")
        openSidebar()
        press(By.desc("Commands"))
        assertTrue(shown(find))
        assertTrue(device.hasObject(By.text("Add API Rate Limiting")))
        press(find)
        assertTrue(shown(By.descStartsWith("Next match")))
        assertTrue(waitForKeyboard(true))
        assertFalse(device.hasObject(newThread))
    }

    /** The thread's title opens its menu, whose Search in thread opens the search bar on it. */
    @Test
    fun theTitleOpensTheThreadsMenu() {
        openThread("Add API Rate Limiting")
        val menu = By.desc("Thread menu")
        assertTrue(shown(menu))
        press(menu)
        assertTrue(shown(By.text("Rename")))
        press(By.text("Search in Thread"))
        assertTrue(shown(By.descStartsWith("Next match")))
    }

    @Test
    fun aTapBesideTheSidebarsSearchPutsTheKeyboardAway() {
        openSidebar()
        press("Search") { searchField() }
        assertTrue(waitForKeyboard(true))
        press(By.desc("Motile"))
        assertTrue(waitForKeyboard(false))
        assertTrue(device.hasObject(newThread))
    }

    @Test
    fun theSidebarsSearchTakesItsLineUntilItIsClosed() {
        openSidebar()
        press("Search") { searchField() }
        type("api")
        val close = By.desc("Close search")
        assertTrue(shown(close))
        assertFalse(device.hasObject(newThread))
        press(close)
        assertTrue(waitForKeyboard(false))
        assertTrue(shown(newThread))
    }

    @Test
    fun theSidebarsSearchFindsAThreadByItsMessagesAndOpensIt() {
        openSidebar()
        press("Search") { searchField() }
        type("handlers")
        val found = device.wait(Until.findObject(By.textContains("reach the handlers")), 5_000) ?: return fail("nothing found")
        press(By.textContains("reach the handlers"))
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

    /**
     * A hold on Send while the agent works sends the message the other way: queued, as the settings steer. Edit takes
     * it back into the composer, with the keyboard.
     */
    @Test
    fun aHoldOnSendWhileTheAgentWorksQueuesTheMessageAndEditTakesItBack() {
        afterwards {
            device.pressBack()
            deleteThread("Look Over greet.py")
        }
        openSidebar()
        press(newThread)
        assertTrue(gone(newThread))
        press(By.clazz("android.widget.EditText"))
        type("look over greet.py slowly")
        press(By.desc("Send"))
        assertTrue(shown(By.desc("Stop"), 5_000))
        type("then the README")
        device.wait(Until.findObject(By.desc("Send")), 3_000)?.longClick() ?: return fail("no send")
        press(By.text("Queue"))
        assertTrue(shown(By.text("Queued"), 5_000))
        device.pressBack()
        assertTrue(waitForKeyboard(false))
        press(By.text("Edit"))
        assertTrue(waitForKeyboard(true))
        assertTrue(within(3_000) { device.findObject(By.clazz("android.widget.EditText"))?.text.equals("then the README", ignoreCase = true) })
        if (device.hasObject(By.desc("Stop"))) press(By.desc("Stop"))
        assertTrue(gone(By.desc("Stop"), 10_000))
    }

    /** Reply under a side chat's reply answers it in the side chat's own composer, and the panel stays. */
    @Test
    fun aReplyInASideChatIsAnsweredInItsOwnComposer() {
        openThread("Add API Rate Limiting")
        press(By.clazz("android.widget.EditText"))
        type("Why a token bucket?")
        device.wait(Until.findObject(By.desc("Send")), 3_000)?.longClick() ?: return fail("no send")
        press(By.text("Send as Side Chat"))
        val asThread = By.desc("Open as a thread")
        assertTrue(shown(asThread, 5_000))
        shown(By.desc("Stop"), 5_000)
        assertTrue(gone(By.desc("Stop"), 30_000))
        press("Reply") { lastShown(By.desc("Reply")) }
        assertTrue(within(5_000) { device.findObject(By.clazz("android.widget.EditText"))?.text?.isNotBlank() == true })
        assertTrue(device.hasObject(asThread))
        press(By.desc("Delete the side chat"))
        assertTrue(gone(asThread, 5_000))
    }

    @Test
    fun aTapOnTheGoalOpensAllOfItAndClearStopsTheAgent() {
        val goal = By.descStartsWith("Pursuing goal")
        val reason = By.textContains("test_greet still fails")
        afterwards { deleteThread("Look Over greet.py") }
        openSidebar()
        press(newThread)
        assertTrue(gone(newThread))
        press(By.clazz("android.widget.EditText"))
        type("\$goal look over greet.py slowly until I stop you", shown = " look over greet.py slowly until I stop you")
        press(By.desc("Send"))
        assertTrue(shown(By.desc("Stop"), 5_000))
        device.pressBack()
        assertTrue(waitForKeyboard(false))
        assertTrue(shown(By.desc(Pattern.compile("Pursuing goal.*test_greet still fails.*", Pattern.DOTALL)), 10_000))
        assertFalse(device.hasObject(reason))
        press(goal)
        assertTrue(shown(reason))
        val question = By.text("Clear the Goal?")
        press(By.text("Clear"))
        assertTrue(shown(question))
        press(By.text("Cancel"))
        assertTrue(gone(question))
        assertTrue(device.hasObject(goal))
        press(By.text("Clear"))
        assertTrue(shown(question))
        press(By.text("Clear"))
        assertTrue(gone(goal, 10_000))
        assertTrue(gone(By.desc("Stop"), 10_000))
    }

    /** A finger dragged on a map pans it: the transcript stays where it is and the sidebar doesn't come in. */
    @Test
    fun aFingerDraggedOnAMapPansItAndLeavesTheTranscript() {
        afterwards { deleteThread("San Francisco, Your Way") }
        openSidebar()
        press(newThread)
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
    }

    /**
     * A finger that lands on a program's canvas while the transcript still flings is the
     * transcript's: it stops the transcript there and drags it, and the page never sees it.
     */
    @Test
    fun aDragOnAProgramsCanvasWhileTheTranscriptFlingsScrollsTheTranscript() {
        afterwards { deleteThread("Catch the Dot") }
        openSidebar()
        press(newThread)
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
            touch(down + touches.first().at, action, touch.x, touch.y, down + touch.at)
        }
    }

    /** Holds a row until its menu says that it is lifted, moves it to the place and lets it go there. */
    private fun carry(row: Rect, to: Point) {
        val (x, from) = row.centerX() to row.centerY()
        val down = SystemClock.uptimeMillis()
        touch(down, MotionEvent.ACTION_DOWN, x, from)
        val lifted = shown(By.text("Rename"))
        for (step in 1..20) {
            touch(down, MotionEvent.ACTION_MOVE, x + (to.x - x) * step / 20, from + (to.y - from) * step / 20)
            SystemClock.sleep(20)
        }
        SystemClock.sleep(500)
        touch(down, MotionEvent.ACTION_UP, to.x, to.y)
        assertTrue("the row is lifted", lifted)
    }

    private fun touch(down: Long, action: Int, x: Int, y: Int, at: Long = SystemClock.uptimeMillis()) {
        val event = MotionEvent.obtain(down, at, action, x.toFloat(), y.toFloat(), 0)
        event.source = InputDevice.SOURCE_TOUCHSCREEN
        instrumentation.uiAutomation.injectInputEvent(event, false)
        event.recycle()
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
        press(By.clazz("android.widget.EditText"))
        type(message)
        press(By.desc("Send"))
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
                if (!shown(By.text("Delete"))) return
                press(By.text("Delete"))
            }
            if (!gone(By.textContains(title), 5_000)) return@repeat
            // Its server only deletes it once the offer to undo it goes, before the next test stops the client.
            SystemClock.sleep(11_000)
            return
        }
        fail("$title stays")
    }

    /** Whether the viewer opens at the `place` with its pages there to swipe, which it only makes once the picture has flown in. */
    private fun viewerOpen(place: String): Boolean = within(10_000) {
        val label = device.findObject(By.text(place)) ?: return@within false
        generateSequence(label) { it.parent }.last().hasObject(By.scrollable(true))
    }

    private fun searchField(): UiObject2 =
        device.wait(Until.findObject(By.desc("Search")), 3_000) ?: device.wait(Until.findObject(By.text("Search")), 3_000)

    /** A hold on a reply's word selects it, and the selection stays once the finger lifts. */
    @Test
    fun aHoldOnAReplySelectsAWordThatStaysOnceTheFingerLifts() {
        openThread("Add API Rate Limiting")
        val reply = device.wait(Until.findObject(By.textContains("bucket lives in memory")), 10_000) ?: return fail("no reply")
        settled(reply)
        val bounds = reply.visibleBounds
        val (x, y) = bounds.left + bounds.width() / 4 to bounds.top + 20
        device.swipe(x, y, x, y, 160)
        val copy = By.text("Copy")
        assertTrue(shown(copy))
        Thread.sleep(1_000)
        assertTrue(device.hasObject(copy))
        val starts = listOf("Copy", "Quote", "Side Chat").map { device.findObject(By.text(it))?.visibleBounds?.left ?: return fail("no $it") }
        assertEquals("they come in this order", starts.sorted(), starts)
    }

    /**
     * A hold on a word of a table's cell selects it under the table's menu, a finger slid on from it selects over the cells, and
     * once the menu is put away the selection is there to copy.
     */
    @Test
    fun aHoldOnACellSelectsItsWordsUnderTheTablesMenu() {
        openThread("Add API Rate Limiting")
        val from = lastShown(By.text("60 at once, then nothing for 3 s")) ?: return fail("no table")
        settled(from)
        val to = device.findObject(By.text("All pass, bucket refills")).visibleBounds
        val (x, y) = from.visibleBounds.left + 10 to from.visibleBounds.top + to.height() / 2
        val held = listOf(Touch(x, y, 0), Touch(x, y, 900))
        drag(held + (1..20).map { Touch(x + (to.right - 5 - x) * it / 20, y, 900 + it * 20L) } + Touch(to.right - 5, y, 1_500))
        val copyTable = By.text("Copy Table")
        assertTrue(shown(copyTable))
        device.pressBack()
        assertTrue(gone(copyTable))
        press(By.text("Copy"))
        // Android's preview of what was copied lies over the message field for a while.
        val preview = By.res("com.android.systemui", "clipboard_ui")
        assertTrue(shown(preview))
        assertTrue(gone(preview, 20_000))
        press(By.clazz("android.widget.EditText"))
        assertTrue(waitForKeyboard(true))
        val field = By.clazz("android.widget.EditText").focused(true)
        device.pressKeyCode(KeyEvent.KEYCODE_PASTE)
        try {
            assertTrue(within(5_000) { device.findObject(field)?.text == "60 at once, then nothing for 3 s\nAll pass, bucket refills" })
        } finally {
            device.findObject(field)?.clear()
        }
    }

    /**
     * A hold on a program's text selects a word of it to copy, and with the word selected a drag on
     * the program's text still scrolls the transcript, as on a reply's.
     */
    @Test
    fun aHoldOnAProgramsTextSelectsAWordAndADragOnItStillScrolls() {
        afterwards { deleteThread("The Drone Photography Market") }
        openSidebar()
        press(newThread)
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
    }

    private fun fail(message: String) {
        assertEquals("", message)
    }
}
