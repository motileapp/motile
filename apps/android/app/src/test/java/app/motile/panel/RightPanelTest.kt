package app.motile.panel

import app.motile.panel.PanelTab.Actions
import app.motile.panel.PanelTab.Agents
import app.motile.panel.PanelTab.Diff
import app.motile.panel.PanelTab.Files
import app.motile.panel.PanelTab.Linear
import app.motile.panel.PanelTab.Media
import app.motile.panel.PanelTab.PullRequest
import app.motile.panel.PanelTab.PullRequests
import app.motile.panel.PanelTab.Ricrac
import app.motile.panel.PanelTab.Screen
import app.motile.core.jsonOf
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class RightPanelTest {
    private val a = PanelTab.File("a.txt")
    private val b = PanelTab.File("b.txt")
    private val c = PanelTab.File("c.txt")
    private val side = PanelTab.SideChat.launcher
    private val terminal = PanelTab.Terminal.launcher

    @Test
    fun aMovedTabTakesItsPlaceAmongTheOthersAndTheActiveOneStays() {
        val tabs = PanelTabs(tabs = listOf(a, b, c), active = b)
        assertEquals(PanelTabs(tabs = listOf(b, c, a), active = b), tabs.moving(a, 2))
        assertEquals(PanelTabs(tabs = listOf(c, a, b), active = b), tabs.moving(c, 0))
        assertEquals(listOf(a, c, b), tabs.moving(c, 1).tabs)
        assertEquals(listOf(b, c, a), tabs.moving(a, 9).tabs)
        assertEquals(tabs, tabs.moving(PanelTab.Diff, 0))
    }

    @Test
    fun theLauncherOrderDropsUnknownIdsAndPutsMissingOnesAfterTheOnesTheyFollow() {
        assertEquals(LauncherOrder.default, LauncherOrder.of(emptyList()))
        assertEquals(
            listOf(Ricrac, Media, Screen, Diff, Agents, side, Files, terminal, PullRequest, PullRequests, Actions, Linear),
            LauncherOrder.of(listOf("ricrac", "gone", "diff", "agents", "pull_request", "diff")),
        )
        assertEquals(
            listOf(Agents, side, Ricrac, Media, Screen, Linear, Files, terminal, Diff, PullRequest, PullRequests, Actions),
            LauncherOrder.of(listOf("ricrac", "linear", "files", "diff", "pull_request", "pull_requests")),
        )
    }

    @Test
    fun eachLauncherRowHasItsOwnLetterAndOtherTabsHaveNone() {
        assertEquals("asftdplwirmc", LauncherOrder.default.mapNotNull { it.launcherKey }.joinToString(""))
        assertEquals(null, PanelTab.SideChat("thread").launcherKey)
        assertEquals(null, PanelTab.Terminal("t1").launcherKey)
        assertEquals(null, PanelTab.Blank(0).launcherKey)
    }

    @Test
    fun aLauncherRowMovesAmongTheShownOnesAndTheHiddenOnesKeepTheirPlaces() {
        val order = LauncherOrder.default
        val shown = listOf(Agents, Files, Diff, PullRequest, Ricrac)
        // Before the shown row it lands before.
        assertEquals(
            listOf(side, Files, terminal, Diff, Agents, PullRequest, PullRequests, Actions, Linear, Ricrac, Media, Screen),
            LauncherOrder.moving(order, Agents, 2, shown),
        )
        assertEquals(
            listOf(Agents, side, Files, terminal, Diff, Ricrac, PullRequest, PullRequests, Actions, Linear, Media, Screen),
            LauncherOrder.moving(order, Ricrac, 3, shown),
        )
        // After the last shown row: past the hidden rows before it, ahead of the ones after it.
        assertEquals(
            listOf(Agents, side, Files, terminal, PullRequest, PullRequests, Actions, Linear, Ricrac, Diff, Media, Screen),
            LauncherOrder.moving(order, Diff, 4, shown),
        )
        assertEquals(
            listOf(side, Files, terminal, Diff, PullRequest, Agents, PullRequests, Actions, Linear, Ricrac, Media, Screen),
            LauncherOrder.moving(order, Agents, 3, listOf(Agents, Files, Diff, PullRequest)),
        )
        assertEquals(order, LauncherOrder.moving(order, Files, 1, listOf(Agents, Files, terminal, Diff)))
    }

    @Test
    fun aReplacedTabTakesTheOldOnesPlaceOrOnlyShowsWhereItAlreadyIs() {
        val draft = PanelTab.SideChat("draft")
        val earlier = PanelTab.SideChat("s1")
        val tabs = PanelTabs(tabs = listOf(a, draft, b), active = draft)
        assertEquals(PanelTabs(tabs = listOf(a, earlier, b), active = earlier), tabs.replacing(draft, earlier))
        assertEquals(PanelTabs(tabs = listOf(draft, b), active = b), tabs.replacing(a, b))
        assertEquals(tabs, tabs.replacing(c, earlier))
    }

    @Test
    fun aSideChatTabIsKeptByItsThreadAndComesBackAsItWas() {
        val tab = PanelTab.SideChat("s1")
        val tabs = PanelTabs(tabs = listOf(a, tab), active = tab)
        val kept = jsonOf(tabs.json) as JsonObject
        assertEquals(tabs, PanelTabs.of(kept))
        assertEquals("side_chat:s1", tab.id)
    }

    @Test
    fun anActionRunTabIsKeptByItsRunAndComesBackWithItsTitle() {
        val run = PanelTab.ActionRun(951, "Release #951")
        val tabs = PanelTabs(tabs = listOf(Actions, run), active = run)
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
        assertEquals("action_run:951", run.id)
        assertEquals("Release #951", run.title)
    }

    @Test
    fun theScreenTabIsKeptAndComesBackAsItWas() {
        val tabs = PanelTabs(tabs = listOf(a, Screen), active = Screen)
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
        assertEquals("screen", Screen.id)
        assertEquals("Screen", Screen.title)
    }

    @Test
    fun aTerminalTabIsKeptByItsTerminalAndComesBackAsItWas() {
        val tab = PanelTab.Terminal("t1")
        val tabs = PanelTabs(tabs = listOf(a, tab), active = tab)
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
        assertEquals("terminal:t1", tab.id)
        assertEquals("terminal", terminal.id)
    }

    @Test
    fun terminalTabsFollowTheTerminalsTheThreadLists() {
        val one = PanelTab.Terminal("one")
        val two = PanelTab.Terminal("two")
        val fresh = PanelTab.Terminal("fresh")
        val tabs = PanelTabs(tabs = listOf(a, one, fresh), active = one)
        // A listed one that isn't open is added at the end, and the active tab stays.
        assertEquals(PanelTabs(tabs = listOf(a, one, fresh, two), active = one), tabs.syncingTerminals(listOf("one", "two"), seen = setOf("one", "two")))
        // One that was listed and no longer is was closed elsewhere; one never listed is still starting.
        assertEquals(PanelTabs(tabs = listOf(a, fresh), active = null), tabs.syncingTerminals(emptyList(), seen = setOf("one")))
        assertEquals(tabs, tabs.syncingTerminals(listOf("one"), seen = setOf("one")))
    }
}
