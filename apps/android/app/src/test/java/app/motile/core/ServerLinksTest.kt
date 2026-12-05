package app.motile.core

import app.motile.transcript.AgentContent
import app.motile.transcript.MessageSender
import app.motile.transcript.RowModel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerLinksTest {
    @Test
    fun theLinksReadAsTheCoreSendsThem() {
        val links = ServerLinks.of(
            parseJSON(
                """{"links": [{"from": "a", "to": "b"}, {"from": "b", "to": "a"}, {"from": "a", "to": "c"}],
                    "map": {"positions": {"a": [120.0, -40.0]}, "changed_at": 5.0},
                    "activity": [{"from": "a", "to": "b", "agents": 2, "calls": 1, "last_used_at": null}],
                    "capable": ["a", "b"]}""",
            )!!,
        )
        assertTrue(links.links("a", "c"))
        assertFalse(links.links("c", "a"))
        assertEquals(setOf("a", "b"), links.capable)
        assertEquals(LinkUse("a", "b", 2, 1, null), links.activity.single())
        assertEquals(5.0, links.map.optionalDouble("changed_at"))
        assertEquals(ServerLinks.EmptyMap, ServerLinks.of(EmptyJSON).map)
    }

    @Test
    fun eachCardIsGivenItsServersMachine() {
        val links = ServerLinks.of(
            parseJSON(
                """{"links": [], "capable": ["a", "b"], "machines": {
                    "a": {"os": "macOS 27.2", "cores": 10, "memory_total": 34359738368},
                    "b": {"os": "Ubuntu 24.04", "cores": 8, "memory_total": 17179869184}}}""",
            )!!,
        )
        assertEquals(ServerLinks.Machine("Ubuntu 24.04", 8, 17179869184), links.machines["b"])
        val server = Server(json("id" to "a", "name" to "studio", "short_name" to "studio", "platform" to "macos", "state" to "connected"))
        val card = CanvasServer.of(listOf(server), links, emptyList()).single().json
        assertEquals(listOf("macOS 27.2", 10, 34359738368L), listOf(card["os"], card["cores"], card["memory"]))
        assertFalse("cpu" in card)
        val unsampled = CanvasServer.of(listOf(server), ServerLinks(), emptyList()).single().json
        assertFalse("os" in unsampled)
    }

    @Test
    fun linkingBothWaysAddsOnlyTheWayMissing() {
        val links = ServerLinks(links = listOf(ServerLink("a", "b")))
        assertEquals(listOf(ServerLink("a", "b"), ServerLink("b", "a")), links.linkingBothWays("a", "b"))
        assertEquals(listOf(ServerLink("a", "b"), ServerLink("a", "c"), ServerLink("c", "a")), links.linkingBothWays("a", "c"))
    }

    @Test
    fun theCanvasIsGivenTheListedServersWithTheAgentsWorkingInEach() {
        fun server(id: String, state: String, removed: Boolean = false, offlineSince: Double? = null) = Server(
            json("id" to id, "name" to id, "short_name" to id, "platform" to "linux", "state" to state, "removed" to removed, "offline_since" to offlineSince),
        )
        fun thread(id: String, server: String, running: Boolean) = ThreadInfo(
            json(
                "id" to id, "server_id" to server, "title" to id, "project_id" to "p", "cwd" to "/", "agent" to "claude", "access" to "full",
                "created_at" to 1.0, "updated_at" to 1.0, "running" to running,
            ),
        )
        val servers = listOf(server("studio", "connected"), server("workshop", "disconnected", offlineSince = 1764800000.0), server("old", "connected", removed = true))
        val threads = listOf(thread("t1", "studio", true), thread("t2", "studio", true), thread("t3", "studio", false), thread("t4", "workshop", false))
        val shown = CanvasServer.of(servers, ServerLinks(capable = setOf("studio")), threads)
        assertEquals(
            listOf(
                CanvasServer("studio", "studio", "linux", online = true, capable = true, agents = 2),
                CanvasServer("workshop", "workshop", "linux", online = false, capable = false, agents = 0, offlineSince = 1764800000.0),
            ),
            shown,
        )
    }

    @Test
    fun theCanvasTakesOnlyTheKeysItUses() {
        val plain = LinksCanvas.Modifiers()
        val command = LinksCanvas.Modifiers(cmd = true)
        assertTrue(LinksCanvas.takes("z", command, null))
        assertFalse(LinksCanvas.takes("z", plain, null))
        assertTrue(LinksCanvas.takes("f", plain, null))
        assertFalse(LinksCanvas.takes("f", command, null))
        assertTrue(LinksCanvas.takes("backspace", plain, null))
        assertFalse(LinksCanvas.takes("q", command, null))
        fun frame(selection: String) = LinksFrame.of(parseJSON("""{"id": 1, "scene": {"width": 1, "height": 1, "items": []}, "tool": "pointer", "selection": $selection}""")!!)
        assertFalse(LinksCanvas.takes("escape", plain, frame("""{"cards": []}""")))
        assertTrue(LinksCanvas.takes("escape", plain, frame("""{"cards": ["a"]}""")))
    }

    @Test
    fun aFrameReadsWhatTheClientShowsBesideTheScene() {
        val frame = LinksFrame.of(
            parseJSON(
                """{"id": 3, "scene": {"width": 800, "height": 600, "items": []}, "animating": true, "cursor": "grab", "haptic": "link",
                    "toolbar": {"items": [
                        {"command": {"name": "link_all"}, "title": "Connect all", "symbol": "link", "enabled": true, "selected": null, "group": 0},
                        {"command": {"name": "tool", "tool": "cut"}, "title": "Cut connections", "symbol": "scissors", "enabled": true, "selected": false, "group": 2}],
                      "link": {"a": "a", "b": "b", "a_name": "studio", "b_name": "workshop", "x": 400, "y": 300, "direction": "both", "remove": {"name": "remove_link", "a": "a", "b": "b"},
                        "choices": [{"direction": "a_to_b", "title": "studio → workshop", "command": {"name": "set_direction", "a": "a", "b": "b", "direction": "a_to_b"}}]}},
                    "menu": {"x": 10, "y": 20, "items": [{"title": "Connect to", "children": [{"title": "workshop", "command": {"name": "link_to", "from": "a", "to": "b"}}]},
                        {"separator": true}, {"title": "Disconnect all", "symbol": "unlink", "command": {"name": "unlink_server", "server": "a"}, "destructive": true}]},
                    "tip": null, "toast": {"id": 7, "text": "Linked studio ⇄ workshop", "undo": true, "seconds": 5},
                    "changes": {"links": [{"from": "a", "to": "b"}]},
                    "accessibility": [{"id": "server:a", "label": "studio", "value": "Idle", "frame": [1, 2, 184, 56],
                        "actions": [{"title": "Link to workshop", "command": {"name": "link_to", "from": "a", "to": "b"}}]}],
                    "pairs": [{"a": "a", "b": "b", "a_name": "studio", "b_name": "workshop", "direction": "a_to_b", "in_use": true}],
                    "hint": {"text": "Drag from one server to another", "empty": false},
                    "open_server": null, "handled": false, "zoom": 1.25, "tool": "cut", "selection": {"cards": ["a"], "link": ["a", "b"]}}""",
            )!!,
        )!!
        assertTrue(frame.animating)
        assertEquals("link", frame.haptic)
        assertEquals(listOf(null, false), frame.toolbar.map { it.selected })
        assertEquals("cut", frame.toolbar[1].command.string("tool"))
        assertEquals(400f, frame.linkBar?.x)
        assertEquals("studio" to "workshop", frame.linkBar?.let { it.aName to it.bName })
        assertEquals("a_to_b", frame.linkBar?.choices?.single()?.command?.string("direction"))
        val menu = frame.menu!!
        assertEquals("workshop", menu.items[0].children.single().title)
        assertTrue(menu.items[1].separator)
        assertTrue(menu.items[2].destructive)
        assertEquals("unlink", menu.items[2].symbol)
        assertNull(menu.items[0].symbol)
        assertEquals(LinksFrame.Toast(7, "Linked studio ⇄ workshop", true, 5.0), frame.toast)
        assertEquals(listOf(ServerLink("a", "b")), frame.changes?.links)
        assertNull(frame.changes?.map)
        assertEquals(listOf(1f, 2f, 184f, 56f), frame.accessibility.single().frame.toList())
        assertTrue(frame.pairs.single().inUse)
        assertEquals(LinksFrame.Hint("Drag from one server to another", false), frame.hint)
        assertEquals("a" to "b", frame.selectedLink)
        assertEquals(listOf("a"), frame.selectedCards)
        assertNull(LinksFrame.of(json("id" to 1)))
    }

    @Test
    fun aFrameThatChangesNoLinksLeavesThemAlone() {
        val frame = LinksFrame.of(parseJSON("""{"id": 1, "scene": {"width": 1, "height": 1, "items": []}, "changes": {"map": {"positions": {}, "changed_at": 0}}}""")!!)!!
        assertNull(frame.changes?.links)
        assertEquals(0.0, frame.changes?.map?.optionalDouble("changed_at"))
        assertNull(frame.selectedLink)
    }

    @Test
    fun aPairOffersItsFourWaysNamedForItsServers() {
        val pair = LinksFrame.PairRow("a", "b", "studio", "workshop", "both", inUse = false)
        assertEquals(
            listOf("Only studio commands workshop" to "a_to_b", "Both ways" to "both", "Only workshop commands studio" to "b_to_a", "Not connected" to "off"),
            pair.ways,
        )
        assertEquals(
            json("name" to "set_direction", "a" to "a", "b" to "b", "direction" to "off"),
            LinksFrame.setDirection("a", "b", "off"),
        )
    }

    @Test
    fun theServersAsksComeWithTheirCards() {
        val link = Approval(
            parseJSON(
                """{"id": "r1", "ask": "approval", "title": "Link studio to workshop", "allow": "Link", "refuse": "Refuse",
                    "card": {"kind": "link", "from": "a", "from_name": "studio", "to": "b", "to_name": "workshop", "reason": "Run the tests on the GPU",
                      "choices": [{"direction": "both", "label": "Both ways", "detail": "Each commands the other"},
                                  {"direction": "one_way", "label": "One way", "detail": "Only studio commands workshop"}]}}""",
            )!!,
        )
        val card = link.card as AskCard.Link
        assertEquals("Run the tests on the GPU", card.reason)
        assertEquals(listOf("both" to "Both ways", "one_way" to "One way"), card.choices.map { it.direction to it.label })
        val move = Approval(
            parseJSON(
                """{"id": "r2", "ask": "approval", "title": "Move to workshop", "allow": "Move", "refuse": "Keep here",
                    "card": {"kind": "move", "from": "a", "from_name": "studio", "to": "b", "to_name": "workshop", "reason": " ",
                      "links_first": "Links studio ⇄ workshop first"}}""",
            )!!,
        )
        val moving = move.card as AskCard.Move
        assertNull(moving.reason)
        assertEquals("Links studio ⇄ workshop first", moving.linksFirst)
        assertNull(Approval(json("id" to "r3", "title" to "Bash")).card)
    }

    @Test
    fun aMovedThreadIsReadOnlyAndItsRowsOpenTheOtherServer() {
        val thread = ThreadInfo(
            json(
                "id" to "t", "server_id" to "a", "title" to "t", "project_id" to "p", "cwd" to "/", "agent" to "claude", "access" to "full",
                "created_at" to 1.0, "updated_at" to 1.0, "read_only" to true,
                "moved" to mapOf("label" to "Moved to workshop", "to" to true, "server_id" to "b", "server" to "workshop", "thread_id" to "t2"),
            ),
        )
        assertTrue(thread.readOnly)
        assertEquals(MovedThread("Moved to workshop", true, "b", "workshop", "t2"), thread.moved)
        val row = RowModel.parse(
            json("id" to "moved/from", "item" to "i", "kind" to "moved", "label" to "Moved from studio", "to" to false, "server_id" to "a", "server" to "studio", "thread_id" to "t1"),
        )!!
        assertEquals(MovedThread("Moved from studio", false, "a", "studio", "t1"), (row.kind as RowModel.Kind.Moved).moved)
    }

    @Test
    fun anotherServersAgentIsNamedWithItsServer() {
        val sender = MessageSender(json("thread_id" to "lead", "account" to "claude", "note" to "Started this thread", "server_id" to "a", "server" to "studio"))
        assertEquals("a" to "studio", sender.serverID to sender.server)
        assertEquals("" to "", MessageSender(json("thread_id" to "lead")).let { it.serverID to it.server })
        fun agent(server: String?) = AgentContent(
            json("title" to "Look over", "state" to "working", "label" to "Working", "detail" to "Reading greet.py", "runs_on" to "Opus 5.5", "started_at" to 1.0, "server" to server),
        )
        assertEquals("Opus 5.5 · on workshop · Reading greet.py", agent("workshop").line.text)
        assertEquals("Opus 5.5 · Reading greet.py", agent(null).line.text)
        val info = AgentInfo(json("id" to "c", "title" to "Look over", "status" to "running", "state" to "working", "started_at" to 1.0, "server_id" to "b", "server" to "workshop"))
        assertEquals("b" to "workshop", info.serverID to info.server)
    }
}
