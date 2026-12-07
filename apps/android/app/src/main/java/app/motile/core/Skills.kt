package app.motile.core

import app.motile.platform.Symbol

/** The skills that fit the word being typed before the composer's cursor, as the core ranks them, and the word they would replace. */
data class SkillMenu(val typed: String, val rows: List<SkillRow>) {
    constructor(json: JSON) : this(json.string("typed"), json.objects("rows").map(::SkillRow))
}

data class SkillRow(
    val name: String,
    val label: String,
    val description: String,
    /** Where it comes from, and the symbol that says so on its chip: Lucide's name, or `motile` for Motile's mark. */
    val source: String,
    val sourceSymbol: String,
    val symbol: Symbol,
    /** The side chat it is: picking it points the message at that side chat instead of writing its name. */
    val sideChat: String? = null,
) {
    val id: String get() = name

    /** One of Motile's own commands, like `/side`, whose chip is the primary colour's. */
    val command: Boolean get() = source == "Motile"

    constructor(json: JSON) : this(
        json.string("name"), json.string("label"), json.string("description"), json.string("source"), json.string("source_symbol"),
        Symbol.lucide(json.string("symbol")) ?: Symbol.Box, json.optionalString("side_chat"),
    )
}

/** A skill a text starts, where its `$name` is, or the side chat command it starts with, in UTF-16 units as Kotlin's strings count. */
data class SkillSpan(val start: Int, val length: Int, val name: String, val label: String, val command: Boolean = false) {
    constructor(json: JSON) : this(json.int("start"), json.int("len"), json.string("name"), json.string("label"), json.bool("command"))

    val end: Int get() = start + length
}

/** The skill the composer's text puts in place of the word typed before its cursor, or the command it writes, or the side chat it points the message at. */
data class SkillPick(val id: Int, val name: String, val label: String, val command: Boolean = false, val sideChat: String? = null)

enum class SkillMenuKey { Up, Down, Pick, Dismiss }

/** The composer and its project on its server while it is connected, whose skills its menu offers. Each composer that opens lists them again. */
fun AppStore.composerSkillsKey(scope: ComposerScope): String? {
    val project = composerProject(scope) ?: return null
    if (server(project.serverID)?.state != Server.State.Connected) return null
    return "${project.serverID}#${project.id}#${composerKey(scope)}"
}

/** Has the composer's skills listed before its menu opens, so that it opens with them. */
fun AppStore.prefetchSkills(scope: ComposerScope) {
    val project = composerProject(scope) ?: return
    if (server(project.serverID)?.state != Server.State.Connected) return
    core.send("prefetch_skills", mapOf("server_id" to project.serverID, "project_id" to project.id))
}

/** Asks the core which skills fit the word that ends `beforeCursor`, the composer's text up to its cursor. Only the last answer counts, for the composer last typed in. */
fun AppStore.readSkillMenu(beforeCursor: String, scope: ComposerScope = ComposerScope.Main) {
    if (skillMenuScope != scope && beforeCursor.isEmpty()) return
    skillMenuScope = scope
    val thread = selectedThread?.takeIf { scope == ComposerScope.Main }
    val mentions = thread != null && canHaveSideChats(thread) && beforeCursor.contains('@')
    if (!beforeCursor.contains('$') && !beforeCursor.contains('/') && !mentions) {
        skillMenuDismissed = null
        return closeSkillMenu()
    }
    val project = composerProject(scope) ?: return closeSkillMenu()
    val account = composerAccount(scope) ?: return closeSkillMenu()
    skillMenusAsked += 1
    skillMenuAsking = true
    val asked = skillMenusAsked
    val fields = mapOf(
        "server_id" to project.serverID, "project_id" to project.id, "account" to account.id,
        "before_cursor" to beforeCursor.takeLast(200), "thread_id" to thread?.id,
    )
    core.send("skill_menu", fields) { result ->
        if (asked != skillMenusAsked) return@send
        skillMenuAsking = false
        val waiting = skillPickWaiting
        skillPickWaiting = null
        val answer = result.getOrNull() ?: return@send waiting?.invoke() ?: Unit
        val menu = SkillMenu(answer)
        if (menu.typed != skillMenuDismissed) skillMenuDismissed = null
        if (menu.rows.isEmpty() || skillMenuDismissed != null) {
            skillMenu = null
            return@send waiting?.invoke() ?: Unit
        }
        if (menu.rows.map { it.name } != skillMenu?.rows?.map { it.name }) skillHighlight = 0
        skillMenu = menu
        if (waiting != null) pickSkill()
    }
}

fun AppStore.closeSkillMenu() {
    skillMenusAsked += 1
    skillMenu = null
    skillMenuAsking = false
    skillPickWaiting = null
}

/** The menu is open, or asked for and on its way. */
val AppStore.skillMenuTakesKeys: Boolean get() = skillMenu != null || skillMenuAsking

/** The composer's menu is open, or asked for and on its way. */
fun AppStore.skillMenuTakesKeys(scope: ComposerScope): Boolean = skillMenuScope == scope && skillMenuTakesKeys

/** Leaves the menu closed until something else is typed. */
fun AppStore.dismissSkillMenu() {
    skillMenuDismissed = skillMenu?.typed
    closeSkillMenu()
}

fun AppStore.moveSkillHighlight(step: Int) {
    val count = skillMenu?.rows?.size ?: return
    if (count == 0) return
    skillHighlight = (skillHighlight + step + count) % count
}

/** Puts the lit skill in place of the word typed, once the menu has come when it is still on its way. With no skill to put in, does [orElse]. */
fun AppStore.pickLitSkill(orElse: (() -> Unit)?) {
    if (skillMenu != null) return pickSkill()
    if (!skillMenuAsking) return orElse?.invoke() ?: Unit
    skillPickWaiting = orElse ?: {}
}

/** Puts the skill, or the lit one, in place of the word typed. */
fun AppStore.pickSkill(row: SkillRow? = null) {
    val menu = skillMenu ?: return
    val picked = row ?: menu.rows.getOrNull(skillHighlight) ?: return
    skillPick = SkillPick((skillPick?.id ?: 0) + 1, picked.name, picked.label, picked.command, picked.sideChat)
    closeSkillMenu()
}

/** What a key does while the menu is open or on its way. A pick with no skill to pick does [orElse]. */
fun AppStore.skillKey(key: SkillMenuKey, orElse: (() -> Unit)? = null) = when (key) {
    SkillMenuKey.Up -> moveSkillHighlight(-1)
    SkillMenuKey.Down -> moveSkillHighlight(1)
    SkillMenuKey.Pick -> pickLitSkill(orElse)
    SkillMenuKey.Dismiss -> dismissSkillMenu()
}

/** The skills of the composer's agent that `text` names by their `$name`s, and in the open thread's composer the side chat command it starts with. */
fun AppStore.readSkillSpans(text: String, scope: ComposerScope = ComposerScope.Main, then: (List<SkillSpan>) -> Unit) {
    if (!text.contains('$') && !text.trimStart().startsWith('/')) return
    val project = composerProject(scope) ?: return
    val account = composerAccount(scope) ?: return
    val thread = selectedThread?.takeIf { scope == ComposerScope.Main }
    val fields = mapOf(
        "server_id" to project.serverID, "project_id" to project.id, "account" to account.id, "text" to text, "thread_id" to thread?.id,
    )
    core.send("skill_chips", fields) { result ->
        val answer = result.getOrNull() ?: return@send
        then(answer.objects("chips").map(::SkillSpan))
    }
}
