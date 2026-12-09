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
    fun aFrameThatChangesNoLinksLeavesThemAlone() {
        val frame = LinksFrame.of(parseJSON("""{"id": 1, "scene": {"width": 1, "height": 1, "items": []}, "changes": {"map": {"positions": {}, "changed_at": 0}}}""")!!)!!
        assertNull(frame.changes?.links)
        assertEquals(0.0, frame.changes?.map?.optionalDouble("changed_at"))
        assertNull(frame.selectedLink)
    }

    @Test
    fun theServersAsksComeWithTheirCards() {
        val link = Approval(
            parseJSON(
                """{"id": "r1", "ask": "approval", "title": "Link studio to workshop", "allow": "Link", "refuse": "Refuse",
                    "card": {"kind": "link", "from": "a", "from_name": "studio", "to": "b", "to_name": "workshop", "reason": "Run the tests on the GPU",
                      "choices": [{"direction": "both", "label": "Both ways", "detail": "Each controls the other"},
                                  {"direction": "one_way", "label": "One way", "detail": "Only studio controls workshop"}]}}""",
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
