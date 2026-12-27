package app.motile.core

import app.motile.platform.Symbol

/** The skills that fit the word being typed before the composer's cursor, or the bots, the servers, the models and the threads after an `@`, as the core ranks them, and the word they would replace. */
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
    /** The link to the thread it is, which picking it writes in place of the word typed. */
    val link: String? = null,
    /** The model, the server or the bot it is, whose mention picking it writes in place of the word typed. */
    val mention: ChipMention? = null,
) {
    val id: String get() = name

    /** The bot it names: a group chat's member, or a bot by its link. */
    val member: GroupFace? get() = (mention as? MemberMention)?.face

    /** One of Motile's own commands, like `/side`, whose chip is the primary colour's. */
    val command: Boolean get() = source == "Motile"

    constructor(json: JSON) : this(
        json.string("name"), json.string("label"), json.string("description"), json.string("source"), json.string("source_symbol"),
        Symbol.lucide(json.string("symbol")) ?: Symbol.Box, json.optionalString("link"), ChipMention.of(json),
    )
}

/** Who answers what is typed in a group chat, when a skill it names changes that, or why not every skill it names runs, as the core says it. */
data class GroupAnswering(
    val text: String,
    /** The members it is about, whose faces it shows. */
    val bots: List<String>,
    val warning: Boolean,
) {
    constructor(json: JSON) : this(json.string("text"), json.strings("bots"), json.bool("warning"))
}

/**
 * What a chip stands for: a skill by its `$name`, Motile's own side chat or fork command, a thread a link names, a reply a link quotes or answers, a file
 * of the thread's folder a reply points at, a model or a server a message names, a bot an @mention or its link names, or a file
 * attached to the message that it marks.
 */
enum class ChipKind {
    Skill, Command, Fork, Thread, Quote, Reply, File, Model, Server, Member, AttachedImage, AttachedVideo, AttachedFile;

    /** A link's or a mark's chip, which is one as soon as it is whole. */
    val isLink: Boolean get() = this == Thread || this == Quote || this == Reply || this == Server || marksAttachment

    val marksAttachment: Boolean get() = this == AttachedImage || this == AttachedVideo || this == AttachedFile

    companion object {
        /** The kind of the chip of one of Motile's own commands. */
        fun command(name: String): ChipKind = if (name == "fork") Fork else Command
    }
}

/** The file a reply's chip opens: its path in the thread's folder, the lines it points at, counted from 1, and the path as the reply writes it. */
data class ChipFile(val path: String, val line: Int? = null, val endLine: Int? = null, val written: String = path) {
    constructor(json: JSON) : this(json.string("path"), json.optionalInt("line"), json.optionalInt("end_line"), json.string("written"))
}

/**
 * A chip of a text, in UTF-16 units as Kotlin's strings count: a skill it starts by its `$name`, the command of Motile's own it starts with,
 * a thread it links to, with the `url` that opens it, a reply it quotes or answers, a file a reply points at, a model or a server it
 * names, or the `attachment` it marks, by its place among the message's. `written` is what a thread's, a quote's, a file's, a model's or a server's chip stands for in the text, which copying gives.
 */
data class SkillSpan(
    val start: Int, val length: Int, val name: String, val label: String, val kind: ChipKind = ChipKind.Skill, val url: String? = null,
    val file: ChipFile? = null, val written: String? = null, val quote: ChipQuote? = null, val mention: ChipMention? = null,
    val attachment: Int? = null,
) {
    constructor(json: JSON) : this(json, json.obj("quote")?.let(ChipQuote::of), ChipMention.of(json))

    private constructor(json: JSON, quote: ChipQuote?, mention: ChipMention?) : this(
        json.int("start"), json.int("len"), json.string("name"), json.string("label"),
        when {
            json.obj("attachment") != null -> AttachmentMarks.kind(json.obj("attachment")?.string("written") ?: "")
            quote != null -> if (quote.reply) ChipKind.Reply else ChipKind.Quote
            json.obj("thread") != null -> ChipKind.Thread
            json.obj("file") != null -> ChipKind.File
            mention != null -> mention.kind
            json.bool("command") -> ChipKind.command(json.string("name"))
            else -> ChipKind.Skill
        },
        json.obj("thread")?.string("url"),
        json.obj("file")?.let(::ChipFile),
        quote?.written ?: json.obj("thread")?.optionalString("written") ?: json.obj("file")?.optionalString("written")
            ?: mention?.written ?: json.obj("attachment")?.optionalString("written"),
        quote,
        mention,
        json.obj("attachment")?.int("index"),
    )

    val end: Int get() = start + length

    /** The bot it names: a group chat's member, or a bot by its link. */
    val member: GroupFace? get() = (mention as? MemberMention)?.face

    /** A link's chip, a bot's link too, which is one as soon as the link is whole. */
    val isLink: Boolean get() = kind.isLink || (mention as? MemberMention)?.link != null

    /**
     * Whether what it names is whole in `text`: a link always is, anything else once its word is finished, by a space or a line after
     * whatever punctuation follows it, or with `atEnd` by the end of the text.
     */
    fun ended(text: String, atEnd: Boolean): Boolean = isLink || atEnd || (end until text.length).any { text[it].isWhitespace() }

    companion object {
        /** Whether `text` may have chips: a `$name`, a command it starts with, a thread's link, a quote's or an answer's, a model's, a server's or a bot's mention, or an attached file's mark. */
        fun mayBeIn(text: String): Boolean =
            text.contains('$') || text.contains('@') || text.trimStart().startsWith('/') || text.contains(ThreadLink.SCHEME) || ChipQuote.mayBeIn(text) ||
                AttachmentMarks.mayBeIn(text) ||
                text.contains("model:") || text.contains("](motile://server/") ||
                text.contains("](motile://server-group/") || text.contains("](motile://bot/")
    }
}

/** What the composer's text puts in place of the word typed before its cursor: a skill, the command it writes, the link to a thread, or a model's, a server's or a member's mention. */
data class SkillPick(
    val id: Int, val name: String, val label: String, val kind: ChipKind = ChipKind.Skill, val link: String? = null, val mention: ChipMention? = null,
)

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

/** Where the composer's menu and chips come from. */
private class MenuPlace(val server: String, val project: String, val account: String)

/** The composer's project, or the open bot's or group's chat, which has none and offers its bots' skills and what its server reaches. */
private fun AppStore.composerMenuPlace(scope: ComposerScope): MenuPlace? {
    val project = composerProject(scope)
    val account = composerAccount(scope)
    if (project != null && account != null) return MenuPlace(project.serverID, project.id, account.id)
    if (scope != ComposerScope.Main) return null
    val server = selectedBot?.serverID ?: selectedGroup?.serverID ?: return null
    return MenuPlace(server, "", "")
}

/** The thread the composer writes in, for the core to leave out of its menu: in the main composer the open bot's or group's chat, or the open thread. */
private fun AppStore.composerThreadID(scope: ComposerScope): String? {
    if (scope != ComposerScope.Main) return null
    return selectedBot?.chatID ?: selectedGroup?.chatID ?: selectedThread?.id
}

/** Asks the core which skills fit the word that ends `beforeCursor`, the composer's text up to its cursor. Only the last answer counts, for the composer last typed in. */
fun AppStore.readSkillMenu(beforeCursor: String, scope: ComposerScope = ComposerScope.Main) {
    if (skillMenuScope != scope && beforeCursor.isEmpty()) return
    skillMenuScope = scope
    if (!Native.opensMenu(beforeCursor)) {
        skillMenuDismissed = null
        return closeSkillMenu()
    }
    val place = composerMenuPlace(scope) ?: return closeSkillMenu()
    skillMenusAsked += 1
    skillMenuAsking = true
    skillMenuTyped = beforeCursor
    val asked = skillMenusAsked
    val fields = mapOf(
        "server_id" to place.server, "project_id" to place.project, "account" to place.account,
        "before_cursor" to beforeCursor.takeLast(200), "thread_id" to composerThreadID(scope),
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
        if (menu.rows.map { it.name } != skillMenu?.rows?.map { it.name }) skillHighlight = litRow(menu)
        skillMenu = menu
        if (waiting != null) pickSkill()
    }
}

/** The row `menu` opens lit: the first, or the one lit now when only the skills changed. */
private fun AppStore.litRow(menu: SkillMenu): Int {
    val shown = skillMenu?.takeIf { it.typed == menu.typed && skillHighlight > 0 } ?: return 0
    val lit = shown.rows.getOrNull(skillHighlight) ?: return 0
    return menu.rows.indexOfFirst { it.name == lit.name }.coerceAtLeast(0)
}

/** Asks for the menu again once the skills of its composer's project changed, while a word is typed that it offers them for. */
fun AppStore.skillsChanged(serverID: String, projectID: String) {
    val typed = skillMenuTyped ?: return
    val project = composerProject(skillMenuScope)
    val ours = if (project != null) project.serverID == serverID && project.id == projectID else selectedChat && projectID.startsWith("bot:")
    if (!ours) return
    readSkillMenu(typed, skillMenuScope)
}

fun AppStore.closeSkillMenu() {
    skillMenusAsked += 1
    skillMenuTyped = null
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
    picked.member?.let { member ->
        skillPick = SkillPick((skillPick?.id ?: 0) + 1, member.botID, member.name, ChipKind.Member, mention = picked.mention)
        return closeSkillMenu()
    }
    val kind = when {
        picked.mention != null -> picked.mention.kind
        picked.link != null -> ChipKind.Thread
        picked.command -> ChipKind.command(picked.name)
        else -> ChipKind.Skill
    }
    skillPick = SkillPick((skillPick?.id ?: 0) + 1, picked.name, picked.label, kind, picked.link, picked.mention)
    closeSkillMenu()
}

/** What a key does while the menu is open or on its way. A pick with no skill to pick does [orElse]. */
fun AppStore.skillKey(key: SkillMenuKey, orElse: (() -> Unit)? = null) = when (key) {
    SkillMenuKey.Up -> moveSkillHighlight(-1)
    SkillMenuKey.Down -> moveSkillHighlight(1)
    SkillMenuKey.Pick -> pickLitSkill(orElse)
    SkillMenuKey.Dismiss -> dismissSkillMenu()
}

/**
 * The skills of the composer's agent that `text` names by their `$name`s, the threads it links to, the attached files it marks, and in the open thread's composer
 * the side chat command it starts with; none when they can't be read. Answers at once, and says whether skills never heard yet were left
 * out, which with `wait` it waits for.
 */
fun AppStore.readSkillSpans(text: String, scope: ComposerScope = ComposerScope.Main, wait: Boolean = false, then: (List<SkillSpan>, Boolean) -> Unit) {
    if (!SkillSpan.mayBeIn(text)) return then(emptyList(), false)
    val place = composerMenuPlace(scope) ?: return then(emptyList(), false)
    val fields = mapOf(
        "server_id" to place.server, "project_id" to place.project, "account" to place.account, "text" to text, "thread_id" to composerThreadID(scope),
        "wait" to wait, "attachments" to attachmentNames(composerKey(scope)),
    )
    core.send("skill_chips", fields) { result ->
        val answer = result.getOrNull() ?: return@send then(emptyList(), false)
        then(answer.objects("chips").map(::SkillSpan), answer.bool("waiting"))
    }
}

/** Asks who answers the open group chat's draft, as it is written, with its chips' `$name`s. */
fun AppStore.readAnswering() {
    val text = draft(ComposerScope.Main)
    val group = selectedGroup?.takeIf { '$' in text } ?: run { composerAnswering = null; return }
    val fields = mapOf("server_id" to group.serverID, "project_id" to "", "account" to "", "text" to text, "thread_id" to group.chatID, "wait" to true)
    core.send("skill_chips", fields) { result ->
        val answer = result.getOrNull() ?: return@send
        if (selectedGroup?.id != group.id || draft(ComposerScope.Main) != text) return@send
        composerAnswering = answer.obj("answering")?.let(::GroupAnswering)
    }
}

/** The chips the main composer shows of `draft`, where they are in `text`, what is sent of it. */
fun AppStore.shownSpans(text: String, draft: String): List<SkillSpan>? {
    val shown = shownChips?.takeIf { it.first == draft } ?: return null
    val lead = draft.indexOf(text).takeIf { it >= 0 } ?: return null
    return shown.second.map { it.copy(start = it.start - lead) }
}
