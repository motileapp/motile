package app.motile.panel

import app.motile.panel.PanelTab.Actions
import app.motile.panel.PanelTab.Agents
import app.motile.panel.PanelTab.Diff
import app.motile.panel.PanelTab.Files
import app.motile.panel.PanelTab.Linear
import app.motile.panel.PanelTab.Media
import app.motile.panel.PanelTab.Highlights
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
        assertEquals(PanelOrder.launcher.default, PanelOrder.launcher.of(emptyList()))
        assertEquals(
            listOf(Ricrac, Media, Highlights, Screen, Diff, Agents, side, Files, terminal, PullRequest, PullRequests, Actions, Linear),
            PanelOrder.launcher.of(listOf("ricrac", "gone", "diff", "agents", "pull_request", "diff")),
        )
        assertEquals(
            listOf(Agents, side, Ricrac, Media, Highlights, Screen, Linear, Files, terminal, Diff, PullRequest, PullRequests, Actions),
            PanelOrder.launcher.of(listOf("ricrac", "linear", "files", "diff", "pull_request", "pull_requests")),
        )
    }

    @Test
    fun aLauncherRowMovesAmongTheShownOnesAndTheHiddenOnesKeepTheirPlaces() {
        val order = PanelOrder.launcher.default
        val shown = listOf(Agents, Files, Diff, PullRequest, Ricrac)
        // Before the shown row it lands before.
        assertEquals(
            listOf(side, Files, terminal, Diff, Agents, PullRequest, PullRequests, Actions, Linear, Ricrac, Media, Highlights, Screen),
            PanelOrder.moving(order, Agents, 2, shown),
        )
        assertEquals(
            listOf(Agents, side, Files, terminal, Diff, Ricrac, PullRequest, PullRequests, Actions, Linear, Media, Highlights, Screen),
            PanelOrder.moving(order, Ricrac, 3, shown),
        )
        // After the last shown row: past the hidden rows before it, ahead of the ones after it.
        assertEquals(
            listOf(Agents, side, Files, terminal, PullRequest, PullRequests, Actions, Linear, Ricrac, Diff, Media, Highlights, Screen),
            PanelOrder.moving(order, Diff, 4, shown),
        )
        assertEquals(
            listOf(side, Files, terminal, Diff, PullRequest, Agents, PullRequests, Actions, Linear, Ricrac, Media, Highlights, Screen),
            PanelOrder.moving(order, Agents, 3, listOf(Agents, Files, Diff, PullRequest)),
        )
        assertEquals(order, PanelOrder.moving(order, Files, 1, listOf(Agents, Files, terminal, Diff)))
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
    fun aSideChatLeftUnsentIsGoneBackToOnceUnlessItWasSentSince() {
        val tabs = PanelTabs(tabs = listOf(a), active = a).keepingUnsentSideChat("one").keepingUnsentSideChat("two").keepingUnsentSideChat("sent")
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
        val (last, left) = tabs.takingUnsentSideChat { it != "sent" }
        assertEquals("two", last)
        val (first, none) = left.takingUnsentSideChat { true }
        assertEquals("one", first)
        assertEquals(PanelTabs(tabs = listOf(a), active = a) to null, none to none.takingUnsentSideChat { true }.first)
    }

    @Test
    fun everyKindOfTabIsKeptAndComesBackAsItWas() {
        val run = PanelTab.ActionRun(951, "Release #951")
        val tabs = PanelTabs(tabs = listOf(a, PanelTab.SideChat("s1"), Actions, run, Screen, PanelTab.Terminal("t1"), terminal), active = run)
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
    }

    @Test
    fun aChatsFileIsKeptWithItsTabs() {
        val bot = PanelOrder.bot.default - Screen
        val tabs = PanelTabs(tabs = bot, active = Files, detail = PanelDetail(PanelTab.Change("t1", "AGENTS.md"), "b1"))
        assertEquals(tabs, PanelTabs.of(jsonOf(tabs.json) as JsonObject))
        // Tabs kept before a chat could show a file come back without one.
        assertEquals(PanelTabs(tabs = bot, active = Files), PanelTabs.of(jsonOf(mapOf("tabs" to bot.map { it.json }, "active" to Files.json)) as JsonObject))
    }

    @Test
    fun aBotsTabsStartInTheirOrderAndTheScreenKeepsItsPlaceWhereItIsHidden() {
        val order = PanelOrder.bot.of(emptyList())
        assertEquals(listOf(PanelTab.Routines, PanelTab.Pages, Media, Highlights, Agents, Screen, PanelTab.Memory, Files), order)
        val shown = order - Screen
        assertEquals(listOf(Files, PanelTab.Routines, PanelTab.Pages, Media, Highlights, Agents, Screen, PanelTab.Memory), PanelOrder.moving(order, Files, 0, shown))
        assertEquals(listOf(PanelTab.Pages, Media, Highlights, Agents, Screen, PanelTab.Memory, Files, PanelTab.Routines), PanelOrder.moving(order, PanelTab.Routines, 6, shown))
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
