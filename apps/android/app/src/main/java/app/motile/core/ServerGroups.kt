package app.motile.core

import app.motile.platform.Symbol

// The account's server groups as a new thread starts from one: on the member that has its project
// and runs the fewest threads. The group picked last for a project is the next draft's.

/** What a draft starts on: a server's copy of its project, or a group. */
sealed interface DraftPlace {
    data class Server(val copyID: String) : DraftPlace
    data class Group(val groupID: String) : DraftPlace
}

/** Servers a new thread may start on any of, which share their links. */
data class ServerGroup(
    val id: String,
    /** Empty to be called by its members' names. */
    val name: String,
    val members: List<String>,
    /** One of the server icons' names, or empty for the group's own. */
    val icon: String = "",
) {
    val json: Map<String, Any?>
        get() = buildMap {
            put("id", id)
            if (name.isNotEmpty()) put("name", name)
            if (icon.isNotEmpty()) put("icon", icon)
            put("members", members)
        }

    /** What it is shown with. */
    val symbol: Symbol get() = if (icon.isEmpty()) Symbol.Group else ServerIcon.of(icon).symbol

    companion object {
        fun of(json: JSON) = ServerGroup(json.string("id"), json.optionalString("name") ?: "", json.strings("members"), json.optionalString("icon") ?: "")

        /**
         * What a draft starts on after `current`, the copy it is on, or `picked`, the group it starts from: its project's
         * servers in order, then its groups, then the first server again.
         */
        fun next(copies: List<String>, groups: List<String>, current: String?, picked: String?): DraftPlace? {
            val at = if (picked != null) groups.indexOf(picked).takeIf { it >= 0 }?.plus(copies.size) else copies.indexOf(current).takeIf { it >= 0 }
            at ?: return null
            val next = (at + 1) % (copies.size + groups.size)
            return if (next < copies.size) DraftPlace.Server(copies[next]) else DraftPlace.Group(groups[next - copies.size])
        }

        /**
         * Of a group's copies of a project, the one a new thread starts in: on a connected server that runs the fewest
         * threads. Of alike ones, the one on `staying`, then not the one on `last`, so that they take turns.
         */
        fun quietest(copies: List<Project>, connected: (String) -> Boolean, running: (String) -> Int, staying: String?, last: String?): Project? {
            val pool = copies.filter { connected(it.serverID) }.ifEmpty { copies }
            return pool.minWithOrNull(
                compareBy<Project> { running(it.serverID) }
                    .thenBy { if (it.serverID == staying) 0 else 1 }
                    .thenBy { if (it.serverID == last) 1 else 0 },
            )
        }
    }
}

val AppStore.serverGroups: List<ServerGroup> get() = serverLinks.groups

fun AppStore.serverGroup(id: String?): ServerGroup? = serverGroups.firstOrNull { it.id == id }

/** The group's servers the client knows, in its order. */
fun AppStore.members(group: ServerGroup): List<Server> = group.members.mapNotNull { server(it) }

/** Its own name, or its members', "ymini & ymini2". */
fun AppStore.labelOf(group: ServerGroup): String {
    if (group.name.isNotEmpty()) return group.name
    val names = group.members.mapNotNull { server(it)?.shortName }
    if (names.size < 2) return names.joinToString("")
    return "${names.dropLast(1).joinToString(", ")} & ${names.last()}"
}

/** The group's copies of the project `key`. */
fun AppStore.copies(key: String, group: ServerGroup): List<Project> = copies(key).filter { it.serverID in group.members }

/** The groups two or more of whose members have the open draft's project. A bot's has none. */
val AppStore.draftServerGroups: List<ServerGroup>
    get() {
        if (selectedThread != null || selectedBot != null) return emptyList()
        val project = project(selectedDraft?.projectID) ?: return emptyList()
        return serverGroups.filter { copies(project.key, it).size >= 2 }
    }

/** The group new threads in the project `key` start from, while two of its members have it. */
fun AppStore.pickedGroup(key: String): ServerGroup? {
    val id = preferences.string(AccountPreferences.newServerGroup(key)) ?: return null
    return serverGroups.firstOrNull { it.id == id && copies(key, it).size >= 2 }
}

/** The group the open draft starts from. A bot's starts from none. */
val AppStore.draftServerGroup: ServerGroup?
    get() {
        if (selectedThread != null || selectedBot != null) return null
        val project = project(selectedDraft?.projectID) ?: return null
        val group = pickedGroup(project.key) ?: return null
        return group.takeIf { project.serverID in it.members }
    }

/** Where the composer says its thread goes: the group the open draft starts from until it is sent, then the server. */
fun AppStore.composerPlace(scope: ComposerScope): String? {
    if (scope == ComposerScope.Main) draftServerGroup?.let { return labelOf(it) }
    return composerServer(scope)?.shortName
}

/** The threads working or monitoring on the server, and the new ones on their way to it. */
fun AppStore.runningThreads(serverID: String): Int =
    threads.values.count { it.serverID == serverID && it.busy } + sendingDrafts.values.count { it.serverID == serverID }

/** The group's copy of the project a new thread starts in, the draft's own server `staying` before alike ones. */
fun AppStore.groupCopy(group: ServerGroup, key: String, staying: String? = null): Project? = ServerGroup.quietest(
    copies(key, group),
    connected = { server(it)?.state == Server.State.Connected },
    running = ::runningThreads,
    staying = staying,
    last = preferences.string(AccountPreferences.newServer(key)),
)

/** Where a draft in the project `projectID` starts when its project's group was picked last. */
fun AppStore.groupPlacement(projectID: String?, staying: Boolean): String? {
    val project = project(projectID) ?: return null
    val group = pickedGroup(project.key) ?: return null
    return groupCopy(group, project.key, staying = if (staying) project.serverID else null)?.id
}

/** Starts the open draft from the group, and the project's next drafts too. */
fun AppStore.setNewThreadGroup(group: ServerGroup) {
    val project = project(selectedDraft?.projectID) ?: return
    val copy = groupCopy(group, project.key, staying = project.serverID) ?: return
    preferences.set(AccountPreferences.newServerGroup(project.key), group.id)
    setNewThreadProject(copy.id)
}

/** Starts the open draft from what ⇧⌘R picks after its server or group, or says there is none. */
fun AppStore.cycleServer(): Boolean {
    val copies = draftProjectCopies
    val groups = draftServerGroups
    val next = ServerGroup.next(copies.map { it.id }, groups.map { it.id }, selectedDraft?.projectID, draftServerGroup?.id) ?: return false
    when (next) {
        is DraftPlace.Server -> setNewThreadServer(copies.first { it.id == next.copyID })
        is DraftPlace.Group -> setNewThreadGroup(groups.first { it.id == next.groupID })
    }
    return true
}

/** What a thread's server is called, "Minis → studio" when it was started from a group that is still there. */
fun AppStore.serverLabel(thread: ThreadInfo, server: String): String {
    val group = serverGroups.firstOrNull { it.id == thread.serverGroup } ?: return server
    return "${labelOf(group)} → $server"
}

/** Starts the open draft on the server of `copy`, and the project's next drafts too, rather than from a group. */
fun AppStore.setNewThreadServer(copy: Project) {
    preferences.set(AccountPreferences.newServerGroup(copy.key), null)
    setNewThreadProject(copy.id)
}
