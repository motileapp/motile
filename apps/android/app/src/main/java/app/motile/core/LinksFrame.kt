package app.motile.core

import app.motile.transcript.canvas.Scene

/**
 * What the links canvas answers every op with (crates/core/src/server_map/frame.rs): the scene to
 * paint and what the client shows natively beside it. A `command` is sent back as it came.
 */
class LinksFrame(
    val id: Long,
    val scene: Scene,
    /** Ticks go on while it is. */
    val animating: Boolean,
    val cursor: String,
    /** "snap", "link" or "cut", once, on the frame it happens. */
    val haptic: String?,
    val toolbar: List<ToolbarItem>,
    /** The bar over the selected link. */
    val linkBar: LinkBar?,
    /** A context menu to show now, once. */
    val menu: Menu?,
    val tip: Tip?,
    val toast: Toast?,
    /** What the user committed, for the core, once. */
    val changes: Changes?,
    val accessibility: List<Element>,
    val pairs: List<PairRow>,
    val hint: Hint?,
    /** The server whose settings to open, once. */
    val openServer: String?,
    /** The group to ask a name and an icon for, once. */
    val editGroup: EditGroup?,
    /** The key was the canvas's. */
    val handled: Boolean,
    val zoom: Double,
    /** "pointer", "cut" or "select". */
    val tool: String,
    val selectedCards: List<String>,
    val selectedLink: Pair<String, String>?,
) {
    class ToolbarItem(val command: JSON, val title: String, val symbol: String, val enabled: Boolean, val selected: Boolean?, val group: Int)

    /** The servers' names, at its ends, once the canvas gives them. */
    class LinkBar(
        val a: String, val b: String, val aName: String?, val bName: String?, val x: Float, val y: Float, val direction: String,
        val choices: List<Choice>, val remove: JSON,
    ) {
        class Choice(val direction: String, val title: String, val command: JSON)
    }

    class Menu(val x: Float, val y: Float, val items: List<MenuItem>)

    class MenuItem(
        val title: String,
        /** A Lucide name, shown beside the title. */
        val symbol: String?,
        val command: JSON?,
        val disabled: Boolean,
        val checked: Boolean,
        val destructive: Boolean,
        val separator: Boolean,
        val children: List<MenuItem>,
    ) {
        companion object {
            fun of(json: JSON): MenuItem = MenuItem(
                json.string("title"), json.optionalString("symbol"), json.obj("command"), json.bool("disabled"), json.bool("checked"), json.bool("destructive"),
                json.bool("separator"), json.objects("children").map(::of),
            )
        }
    }

    class Tip(val x: Float, val y: Float, val text: String)

    data class Toast(val id: Long, val text: String, val undo: Boolean, val seconds: Double)

    /** `links` and `groups` are the whole sets; `map` goes to the core as it came. */
    class Changes(val links: List<ServerLink>?, val map: JSON?, val groups: List<ServerGroup>?)

    /** A card (`server:<key>`) or one way of a link (`link:<from>:<to>`), its frame in view points. */
    class Element(val id: String, val label: String, val value: String, val frame: FloatArray, val actions: List<Action>) {
        class Action(val title: String, val command: JSON)
    }

    /** A pair of servers that can link, and which way: "a_to_b", "both", "b_to_a" or "off". */
    data class PairRow(val a: String, val b: String, val aName: String, val bName: String, val direction: String, val inUse: Boolean) {
        /** The four ways the pair can go, each named for assistive technologies, as the pairs list offers them. */
        val ways: List<Pair<String, String>>
            get() = listOf(
                "Only $aName commands $bName" to "a_to_b",
                "Both ways" to "both",
                "Only $bName commands $aName" to "b_to_a",
                "Not connected" to "off",
            )
    }

    /** A group to name, give an icon and take servers out of: `name` is its own, blank while it is called by its members' names, `placeholder`. */
    data class EditGroup(
        val group: String,
        val title: String,
        val name: String,
        val placeholder: String,
        val icon: String,
        val members: List<Member>,
    ) {
        data class Member(val id: String, val name: String, val icon: String)

        fun save(name: String, icon: String, removed: List<String>): JSON =
            json("name" to "save_group", "group" to group, "title" to name, "icon" to icon, "removed" to removed)
    }

    /** Said over the canvas, or with `empty` in its place. */
    data class Hint(val text: String, val empty: Boolean)

    companion object {
        fun of(json: JSON): LinksFrame? {
            val scene = json.obj("scene") ?: return null
            val toolbar = json.obj("toolbar")
            val selection = json.obj("selection")
            val link = selection?.strings("link")
            return LinksFrame(
                id = json.long("id"),
                scene = Scene(scene),
                animating = json.bool("animating"),
                cursor = json.string("cursor"),
                haptic = json.optionalString("haptic"),
                toolbar = toolbar?.objects("items")?.map {
                    ToolbarItem(it.obj("command") ?: EmptyJSON, it.string("title"), it.string("symbol"), it.bool("enabled"), it.optionalBool("selected"), it.int("group"))
                } ?: emptyList(),
                linkBar = toolbar?.obj("link")?.let { bar ->
                    LinkBar(
                        bar.string("a"), bar.string("b"), bar.optionalString("a_name"), bar.optionalString("b_name"), bar.double("x").toFloat(), bar.double("y").toFloat(), bar.string("direction"),
                        bar.objects("choices").map { LinkBar.Choice(it.string("direction"), it.string("title"), it.obj("command") ?: EmptyJSON) },
                        bar.obj("remove") ?: EmptyJSON,
                    )
                },
                menu = json.obj("menu")?.let { Menu(it.double("x").toFloat(), it.double("y").toFloat(), it.objects("items").map(MenuItem::of)) },
                tip = json.obj("tip")?.let { Tip(it.double("x").toFloat(), it.double("y").toFloat(), it.string("text")) },
                toast = json.obj("toast")?.let { Toast(it.long("id"), it.string("text"), it.bool("undo"), it.optionalDouble("seconds") ?: 5.0) },
                changes = json.obj("changes")?.let { changes ->
                    Changes(
                        changes["links"]?.let { changes.objects("links").map(ServerLink::of) }, changes.obj("map"),
                        changes["groups"]?.let { changes.objects("groups").map(ServerGroup::of) },
                    )
                },
                accessibility = json.objects("accessibility").map { element ->
                    val frame = element.numbers("frame").map { it.toFloat() }
                    Element(
                        element.string("id"), element.string("label"), element.string("value"),
                        FloatArray(4) { frame.getOrElse(it) { 0f } },
                        element.objects("actions").map { Element.Action(it.string("title"), it.obj("command") ?: EmptyJSON) },
                    )
                },
                pairs = json.objects("pairs").map {
                    PairRow(it.string("a"), it.string("b"), it.string("a_name"), it.string("b_name"), it.string("direction"), it.bool("in_use"))
                },
                hint = json.obj("hint")?.let { Hint(it.string("text"), it.bool("empty")) },
                openServer = json.optionalString("open_server"),
                editGroup = json.obj("edit_group")?.let {
                    EditGroup(
                        it.string("group"), it.string("title"), it.string("name"), it.string("placeholder"), it.string("icon"),
                        it.objects("members").map { member -> EditGroup.Member(member.string("id"), member.string("name"), member.string("icon")) },
                    )
                },
                handled = json.bool("handled"),
                zoom = json.optionalDouble("zoom") ?: 1.0,
                tool = json.optionalString("tool") ?: "pointer",
                selectedCards = selection?.strings("cards") ?: emptyList(),
                selectedLink = link?.takeIf { it.size == 2 }?.let { it[0] to it[1] },
            )
        }

        /** The command a pair's segmented control sends to make the pair go `direction`. */
        fun setDirection(a: String, b: String, direction: String): JSON =
            json("name" to "set_direction", "a" to a, "b" to b, "direction" to direction)
    }
}

/** A server as the canvas takes it: online now, able to link, and how many of its agents work. */
data class CanvasServer(
    val id: String, val name: String, val platform: String, val online: Boolean, val capable: Boolean, val agents: Int,
    /** It is sometimes on, so it is off rather than offline while it is away. */
    val off: Boolean = false,
    val icon: ServerIcon = ServerIcon.Server,
    /** Since when this client can't reach it, in seconds since 1970. */
    val offlineSince: Double? = null,
    val machine: ServerLinks.Machine? = null,
) {
    val json: Map<String, Any?>
        get() = mapOf(
            "id" to id, "name" to name, "platform" to platform, "online" to online, "off" to off, "capable" to capable, "agents" to agents, "offline_since" to offlineSince,
            "icon" to icon.raw,
        ) + (machine?.json ?: emptyMap())

    companion object {
        /** The account's servers in the order they are listed, with the agents that work in each one's threads. */
        fun of(servers: List<Server>, links: ServerLinks, threads: Collection<ThreadInfo>): List<CanvasServer> {
            val working = threads.filter { it.running }.groupingBy { it.serverID }.eachCount()
            return servers.filter { !it.removed }.map { server ->
                CanvasServer(
                    server.id, server.shortName, server.platform, server.state == Server.State.Connected,
                    off = server.state == Server.State.Off, capable = server.id in links.capable, agents = working[server.id] ?: 0, offlineSince = server.offlineSince,
                    machine = links.machines[server.id], icon = server.icon,
                )
            }
        }
    }
}
