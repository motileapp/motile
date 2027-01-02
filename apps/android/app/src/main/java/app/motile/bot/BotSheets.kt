package app.motile.bot

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Access
import app.motile.core.AgentAccount
import app.motile.core.AppStore
import app.motile.core.BotColor
import app.motile.core.BotInfo
import app.motile.core.BotShape
import app.motile.core.Loaded
import app.motile.core.ModelInfo
import app.motile.core.botServers
import app.motile.core.BotRuns
import app.motile.core.botEffort
import app.motile.core.newBotRuns
import app.motile.core.newBotServer
import app.motile.core.setNewBotServer
import app.motile.core.Server
import app.motile.thread.ModelPage
import app.motile.thread.ModelPicker
import app.motile.thread.ModelSettings
import app.motile.composer.FirstThatFits
import app.motile.ui.AgentIcon
import app.motile.ui.Icon
import app.motile.ui.symbol
import app.motile.platform.Symbol
import app.motile.theme.LocalForeground
import app.motile.theme.iconSize
import androidx.compose.foundation.layout.RowScope
import app.motile.core.createBot
import app.motile.core.createRoutine
import app.motile.core.loadBotFaces
import app.motile.core.readBotFile
import app.motile.core.SettingsSection
import app.motile.core.updateBot
import app.motile.core.writeBotFile
import app.motile.platform.scaled
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.RowText
import app.motile.settings.SettingsScreen
import app.motile.settings.SettingsBottomButton
import app.motile.settings.SettingsButton
import app.motile.settings.SettingsField
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPicker
import app.motile.settings.SettingsRow
import app.motile.settings.SettingsTextEditor
import app.motile.settings.SettingsToggle
import app.motile.settings.plainKeyboard
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol
import app.motile.ui.ActionButton
import app.motile.ui.BotFace
import app.motile.ui.ButtonVariant
import app.motile.ui.LocalEnabled
import app.motile.ui.Segmented
import app.motile.ui.Spinner
import androidx.compose.foundation.layout.PaddingValues
import java.time.LocalTime
import androidx.activity.compose.BackHandler
import app.motile.settings.LocalBarBack
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsLink
import app.motile.ui.TextArea
import app.motile.ui.Text
import app.motile.theme.TextSize
import app.motile.settings.tileShape
import app.motile.settings.FieldRow
import app.motile.settings.SettingsTime
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import app.motile.core.RoutineInfo
import app.motile.core.closeRoutineForm
import app.motile.core.updateRoutine
import java.time.ZoneId
import app.motile.core.FaceMood

/** The face pickers: the shapes and the colours, alike buttons that light when pressed and when chosen, each in two rows on a phone's narrow screen. */
@Composable
fun BotFacePicker(shape: BotShape, color: BotColor, onShape: (BotShape) -> Unit, onColor: (BotColor) -> Unit) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    LaunchedEffect(Unit) { store.loadBotFaces() }
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        FaceButtons(BotShape.entries, columns = 6, after = 12.dp) { option, margin ->
            val drawing = store.botFaces[option] ?: return@FaceButtons
            ActionButton(
                picture = { BotFace(drawing, color, IconSize.Xl) }, help = option.title, variant = ButtonVariant.Choice,
                size = ControlSize.Large, selected = option == shape, margin = margin,
            ) { onShape(option) }
        }
        FaceButtons(BotColor.entries, columns = 5) { option, margin ->
            ActionButton(
                picture = { Box(Modifier.size(swatchSide).background(option.color(palette), CircleShape)) }, help = option.title, variant = ButtonVariant.Choice,
                size = ControlSize.Large, selected = option == color, margin = margin,
            ) { onColor(option) }
        }
    }
}

/** Between two of the face picker's buttons, only seen: each takes the gap after it and the one under it as its own. */
private val faceGap = 8.dp

/** A colour's dot, as wide as a shape's face looks, unedged: none of the colours fades into the page. */
private val swatchSide = ControlSize.Regular.height * 0.6f

/**
 * The options in rows of `columns`, each button given the gaps after it and under it as its margin, so that a press
 * between two lands on one. The last row takes the gap `after` it, to what comes under them.
 */
@Composable
private fun <T> FaceButtons(options: List<T>, columns: Int, after: Dp = 0.dp, button: @Composable (T, PaddingValues) -> Unit) {
    val rows = options.chunked(columns)
    Column {
        rows.forEachIndexed { line, row ->
            Row {
                row.forEachIndexed { index, option ->
                    button(option, PaddingValues(end = if (index < row.lastIndex) faceGap else 0.dp, bottom = if (line < rows.lastIndex) faceGap else after))
                }
            }
        }
    }
}

/** The New Bot sheet: the face large, its pickers, its name, its server and what its agent runs, and the button that makes it under them. */
@Composable
fun NewBotSheet() {
    val store = LocalStore.current
    val new = store.newBot ?: return
    val servers = store.botServers
    val settings = remember(store) { NewBotModelSettings(store) }
    var pickingModel by remember { mutableStateOf(false) }
    var modelPage by remember { mutableStateOf<ModelPage?>(null) }
    val access = store.newBotServer?.access
    BackHandler(enabled = pickingModel) { pickingModel = false }
    Column(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalEnabled provides !new.creating) {
            if (pickingModel) {
                ModelPicker(settings, "Model", modelPage, { modelPage = it }, Modifier.weight(1f), back = { pickingModel = false })
            } else {
                SettingsBar("New Bot")
                SettingsList(Modifier.weight(1f), fadesEdges = true) {
                    group(bare = true) {
                        row {
                            BotFaceHeader(new.shape, new.color, scaled(96f).dp, { store.newBot = store.newBot?.copy(shape = it) }, FaceMood.Eager) {
                                store.newBot = store.newBot?.copy(color = it)
                            }
                        }
                    }
                    group(header = "Name") {
                        row { SettingsField("Name", new.name, { store.newBot = store.newBot?.copy(name = it) }) }
                    }
                    group(header = "Agent", footerContent = access?.let { { ServerAccessFooter(it) } }) {
                        row {
                            SettingsLink({
                                modelPage = null
                                pickingModel = true
                            }) { ModelSummary(settings) }
                        }
                        if (servers.size > 1) {
                            row { SettingsPicker("Server", servers.map { it.shortName to it.id }, new.serverID ?: "", symbol = servers::symbol) { store.setNewBotServer(it) } }
                        }
                    }
                }
            }
        }
        SettingsBottomButton("Create Bot", pending = new.creating, disabled = new.trimmedName.isEmpty() || servers.isEmpty()) { store.createBot() }
    }
}

/** The New Bot sheet's bot, as the model picker reads and changes it, on every model of its server. */
private class NewBotModelSettings(private val store: AppStore) : ModelSettings {
    private val runs: BotRuns?
        get() {
            val bot = store.newBot ?: return null
            return store.newBotServer?.let { store.newBotRuns(bot, it) }
        }
    override val server: Server? get() = store.newBotServer
    override val choices: List<AppStore.ModelChoice> get() = server?.let { AppStore.modelChoices(it, it.models) }.orEmpty()
    override val model: ModelInfo? get() = runs?.model
    override val account: AgentAccount? get() = runs?.account
    override val effort: String? get() = runs?.effort
    override val access: Access get() = store.newBot?.access ?: Access.Auto

    override fun setModel(model: ModelInfo, account: AgentAccount) {
        store.newBot = store.newBot?.copy(model = model.id, agentAccount = account.id)
    }
    override fun setEffort(effort: String) {
        store.newBot = store.newBot?.copy(effort = effort)
    }
    override fun setAccess(access: Access) {
        store.newBot = store.newBot?.copy(access = access)
    }
}

/** The face large over its pickers, at the top of the New Bot sheet and of a bot's settings. */
@Composable
private fun BotFaceHeader(shape: BotShape, color: BotColor, side: Dp, onShape: (BotShape) -> Unit, mood: FaceMood = FaceMood.Still, onColor: (BotColor) -> Unit) {
    val store = LocalStore.current
    Column(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        store.botFaces[shape]?.let { BotFace(it, color, side, mood = mood) }
        BotFacePicker(shape, color, onShape, onColor)
    }
}

/** What the settings change of a bot, kept until they are saved. */
data class BotSettingsDraft(
    val name: String,
    val description: String,
    val shape: BotShape,
    val color: BotColor,
    /** The model's id and its account's, as the bot's server lists them. */
    val model: String?,
    val account: String?,
    val effort: String,
    val access: Access,
    val muted: Boolean,
) {
    /** What `update_bot` is sent: only what changed since the settings opened. */
    fun change(old: BotSettingsDraft): Map<String, Any?> = buildMap {
        val name = name.trim()
        if (name.isNotEmpty() && name != old.name) put("name", name)
        val description = description.trim()
        if (description != old.description) put("description", description)
        if (shape != old.shape || color != old.color) put("face", mapOf("shape" to shape.raw, "color" to color.raw))
        if ((model != old.model || account != old.account) && model != null && account != null) {
            put("model", model)
            put("agent_account", account)
        }
        if (effort != old.effort) put("effort", effort)
        if (access != old.access) put("access", access.raw)
        if (muted != old.muted) put("muted", muted)
    }

    companion object {
        /** The bot's settings, its effort the one its model runs at when it has none of its own. */
        fun of(bot: BotInfo, model: ModelInfo?, account: AgentAccount?) = BotSettingsDraft(
            bot.name, bot.description, bot.shape, bot.color, model?.id, account?.id, botEffort(bot.chat.effort ?: "", model), bot.chat.access, bot.muted,
        )
    }
}

/** The models a bot can run on its server, by account. A server from before accounts keeps it on its agent's. */
fun AppStore.botModelChoices(bot: BotInfo): List<AppStore.ModelChoice> {
    val server = server(bot.serverID) ?: return emptyList()
    val models = if (server.switchesAccounts) server.models else server.models.filter { it.agent == bot.chat.agent }
    return AppStore.modelChoices(server, models)
}

/** The model the bot runs and its account. */
fun botModel(bot: BotInfo, server: Server?): Pair<ModelInfo, AgentAccount>? {
    val account = server?.account(bot.chat.agentAccount, bot.chat.agent) ?: return null
    val model = server.running(bot.chat.model, account.id, bot.chat.agent, bot.chat.effort) ?: return null
    return model to account
}

/** The bot settings' draft, as the model picker reads and changes it through `update`, on its server's models and with no context window. */
private class BotModelSettings(
    override val server: Server?,
    override val choices: List<AppStore.ModelChoice>,
    running: Pair<ModelInfo, AgentAccount>?,
    draft: BotSettingsDraft,
    private val update: ((BotSettingsDraft) -> BotSettingsDraft) -> Unit,
) : ModelSettings {
    private val picked = choices.filter { it.account.id == draft.account }.firstNotNullOfOrNull { choice ->
        choice.models.firstOrNull { it.id == draft.model }?.let { it to choice.account }
    } ?: running
    override val model: ModelInfo? get() = picked?.first
    override val account: AgentAccount? get() = picked?.second
    override val effort: String? = picked?.first?.takeIf { it.efforts.isNotEmpty() }?.let { draft.effort }
    override val access: Access = draft.access

    override fun setModel(model: ModelInfo, account: AgentAccount) =
        update { it.copy(model = model.id, account = account.id, effort = botEffort(it.effort, model)) }
    override fun setEffort(effort: String) = update { it.copy(effort = effort) }
    override fun setAccess(access: Access) = update { it.copy(access = access) }
}

/**
 * The bot's model after its agent's logo, then its effort's and its access's symbols with their names, as the
 * composer's settings button shows them. Where there is no room, the model's account goes, then the names give way to the symbols alone.
 */
@Composable
private fun RowScope.ModelSummary(settings: ModelSettings) {
    val palette = LocalPalette.current
    val model = settings.model
    val label = model?.let { settings.server?.label(it, settings.account?.id) ?: it.shortName } ?: "No model"
    val short = model?.shortName ?: label
    val effort = settings.effort
    val access = settings.access
    @Composable
    fun line(label: String, named: Boolean) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f, fill = false), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                model?.let { AgentIcon(it.agent) }
                RowText(label, maxLines = 1)
            }
            CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
                effort?.let { SymbolLabel(effortSymbol(it), effortLabel(it).takeIf { named }) }
                SymbolLabel(access.symbol, access.label.takeIf { named })
            }
        }
    }
    FirstThatFits(Modifier.weight(1f), { line(label, named = true) }, { line(short, named = true) }, { line(short, named = false) })
}

/** A symbol with its name after it, where there is one. */
@Composable
private fun SymbolLabel(symbol: Symbol, title: String?) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(symbol, iconSize(text = TextSize.Md))
        title?.let { RowText(it, maxLines = 1) }
    }
}

/** A bot's settings: its face, name and description, its instructions, how its agent runs, and whether it alerts. */
@Composable
fun BotSettingsSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val choices = remember(bot.serverID, store.servers) { store.botModelChoices(bot) }
    val opened = remember(bot.id) { botModel(bot, store.server(bot.serverID)).let { BotSettingsDraft.of(bot, it?.first, it?.second) } }
    var draft by remember(bot.id) { mutableStateOf(opened) }
    var pickingModel by remember(bot.id) { mutableStateOf(false) }
    var modelPage by remember(bot.id) { mutableStateOf<ModelPage?>(null) }
    val modelSettings = BotModelSettings(store.server(bot.serverID), choices, botModel(bot, store.server(bot.serverID)), draft) { change -> draft = change(draft) }
    // The instructions as last read, if they were, while they are read again.
    var instructions by remember(bot.id) { mutableStateOf<Loaded<String>>(bot.instructions?.let { Loaded.Ready(it) } ?: Loaded.Loading) }
    var edited by remember(bot.id) { mutableStateOf(bot.instructions ?: "") }
    var saving by remember { mutableStateOf(false) }
    var editingInstructions by remember(bot.id) { mutableStateOf(false) }
    val access = store.server(bot.serverID)?.access
    LaunchedEffect(bot.id) {
        store.loadBotFaces()
        store.readBotFile(bot, "instructions") { result ->
            // What was typed meanwhile stays.
            val typed = edited != (instructions.value ?: "")
            instructions = Loaded.of(result, instructions)
            if (!typed) edited = instructions.value ?: ""
        }
    }
    val instructionsChanged = instructions.value?.let { it != edited } ?: false
    val changed = draft.change(opened).isNotEmpty() || instructionsChanged
    fun save() {
        if (draft.name.isBlank()) return
        val change = draft.change(opened)
        if (change.isNotEmpty()) store.updateBot(bot, change)
        if (!instructionsChanged) {
            store.editingBotID = null
            return
        }
        saving = true
        store.writeBotFile(bot, "instructions", edited) { saved ->
            saving = false
            if (saved) store.editingBotID = null
        }
    }
    BackHandler(enabled = editingInstructions) { editingInstructions = false }
    BackHandler(enabled = pickingModel) { pickingModel = false }
    // Edit Links leaves the settings for Connect Servers, scrolled to and lit, so it waits until nothing is left unsaved.
    val editLinks = {
        store.editingBotID = null
        store.openSettingsLit(SettingsSection.Servers, "links")
    }
    Column(Modifier.fillMaxSize()) {
        if (pickingModel) {
            CompositionLocalProvider(LocalEnabled provides !saving) {
                ModelPicker(modelSettings, "Model", modelPage, { modelPage = it }, Modifier.weight(1f), back = { pickingModel = false })
            }
        } else if (editingInstructions) {
            CompositionLocalProvider(LocalBarBack provides { editingInstructions = false }) { SettingsBar("Instructions") }
            CompositionLocalProvider(LocalEnabled provides !saving) {
                InstructionsEditor(instructions, edited, "Who ${bot.name} is and how it works", Modifier.weight(1f)) { edited = it }
            }
        } else {
            SettingsBar("Bot Settings")
            CompositionLocalProvider(LocalEnabled provides !saving) {
                SettingsList(Modifier.weight(1f), fadesEdges = true) {
                    group(bare = true) {
                        row { BotFaceHeader(draft.shape, draft.color, scaled(72f).dp, { draft = draft.copy(shape = it) }) { draft = draft.copy(color = it) } }
                    }
                    group(header = "Name") { row { SettingsField("Name", draft.name, { draft = draft.copy(name = it) }) } }
                    group(header = "Description", footer = "What it is for, in a line. It shows under its name.") {
                        row { SettingsField("What it is for", draft.description, { draft = draft.copy(description = it) }) }
                    }
                    group(footer = "AGENTS.md in its home folder, which it reads before every turn.") {
                        row {
                            SettingsLink({ editingInstructions = true }) {
                                RowText("Instructions", Modifier.weight(1f), maxLines = 1)
                                Text(instructionsLabel(instructions, edited), size = TextSize.Md, color = palette.mutedForeground, maxLines = 1)
                            }
                        }
                    }
                    group(header = "Agent") {
                        row {
                            SettingsLink({
                                modelPage = null
                                pickingModel = true
                            }) { ModelSummary(modelSettings) }
                        }
                        store.server(bot.serverID)?.let { server ->
                            row { DetailRow(Detail("Server", server.shortName, Detail.Icon.Of(server.icon.symbol))) }
                        }
                    }
                    access?.let { serverAccess(it, editLinks.takeIf { !changed }) }
                    group(footer = "No alerts or notifications from it. It still works and shows what it says.") {
                        row { SettingsToggle("Mute", draft.muted) { draft = draft.copy(muted = it) } }
                    }
                    group {
                        row {
                            SettingsButton("Delete Bot", destructive = true) {
                                store.editingBotID = null
                                store.deletingBot = bot
                            }
                        }
                    }
                }
            }
        }
        SettingsBottomButton("Save", pending = saving, disabled = !changed || draft.name.isBlank()) { save() }
    }
}

private fun instructionsLabel(instructions: Loaded<String>, edited: String): String = when (instructions) {
    Loaded.Loading -> ""
    is Loaded.Failed -> "Unavailable"
    is Loaded.Ready -> if (edited.isBlank()) "None" else "AGENTS.md"
}

/** The bot's `AGENTS.md`, written on a page of its own as tall as there is room. */
@Composable
private fun InstructionsEditor(instructions: Loaded<String>, text: String, placeholder: String, modifier: Modifier, onTextChange: (String) -> Unit) {
    val palette = LocalPalette.current
    Box(modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), contentAlignment = Alignment.Center) {
        when (instructions) {
            Loaded.Loading -> Spinner(ControlSize.Regular.symbol)
            is Loaded.Failed -> Text(instructions.message, size = TextSize.Md, color = palette.destructive)
            is Loaded.Ready -> {
                val shape = tileShape(first = true, last = true)
                CompositionLocalProvider(LocalSurface provides Surface.Card) {
                    FieldRow(Modifier.fillMaxSize().clip(shape).background(Surface.Card.color, shape)) {
                        TextArea(placeholder, text, onTextChange, Modifier.weight(1f), size = ControlSize.Large, monospaced = true, fills = true, bare = true)
                    }
                }
            }
        }
    }
}

private enum class RoutineWhen(val title: String, val kind: String) {
    Daily("Every Day", "daily"), Weekly("Weekly", "weekly"), Every("Repeating", "every"), Watch("Watch", "watch");

    companion object {
        fun of(kind: String) = entries.firstOrNull { it.kind == kind } ?: Daily
    }
}

private val weekDays = listOf("mon" to "Mon", "tue" to "Tue", "wed" to "Wed", "thu" to "Thu", "fri" to "Fri", "sat" to "Sat", "sun" to "Sun")
private val intervals = listOf(15, 30, 60, 120, 360, 720, 1440, 2880, 4320, 7200, 10_080).map { it to intervalLabel(it) }

/** "15 minutes", "1 hour", "3 days", "1 week". */
private fun intervalLabel(minutes: Int): String {
    val (size, unit) = listOf(10_080 to "week", 1440 to "day", 60 to "hour").firstOrNull { minutes % it.first == 0 } ?: (1 to "minute")
    val count = minutes / size
    return "$count $unit${if (count == 1) "" else "s"}"
}

/** A routine of the bot, new or `routine` to change: its name, what the bot is told, and when it runs. */
@Composable
fun RoutineSheet(bot: BotInfo, routine: RoutineInfo?) {
    val store = LocalStore.current
    val shown = routine?.schedule
    var name by remember { mutableStateOf(routine?.name ?: "") }
    var prompt by remember { mutableStateOf(routine?.prompt ?: "") }
    var routineWhen by remember { mutableStateOf(routine?.let { RoutineWhen.of(it.kind) } ?: RoutineWhen.Daily) }
    var time by remember { mutableStateOf(shown?.at?.let(::timeOfDay) ?: LocalTime.of(9, 0)) }
    var days by remember { mutableStateOf(shown?.days?.toSet()?.takeIf { it.isNotEmpty() } ?: setOf("mon")) }
    var minutes by remember { mutableIntStateOf(shown?.minutes?.takeIf { it > 0 } ?: 60) }
    var check by remember { mutableStateOf(shown?.check ?: "") }
    var creating by remember { mutableStateOf(false) }
    val at = "%02d:%02d".format(time.hour, time.minute)
    // Every so many whole days, which then run at a time of day.
    val repeatsByDay = minutes % 1440 == 0
    val trigger: Map<String, Any?>? = when (routineWhen) {
        RoutineWhen.Daily -> mapOf("kind" to "daily", "at" to at)
        RoutineWhen.Weekly -> mapOf("kind" to "weekly", "days" to weekDays.map { it.first }.filter { it in days }, "at" to at)
        RoutineWhen.Every -> mapOf("kind" to "every", "minutes" to minutes) + if (repeatsByDay) mapOf("at" to at) else emptyMap()
        RoutineWhen.Watch -> check.trim().takeIf { it.isNotEmpty() }?.let { watched ->
            val target = if (watched.startsWith("http://") || watched.startsWith("https://")) mapOf("url" to watched) else mapOf("command" to watched)
            mapOf("kind" to "watch", "check" to target, "every_minutes" to minutes)
        }
    }
    val ready = trigger != null && name.isNotBlank() && prompt.isNotBlank()
    fun finished(done: Boolean) {
        creating = false
        if (done) store.closeRoutineForm()
    }
    fun scheduleChanged(routine: RoutineInfo): Boolean {
        val was = routine.schedule
        if (routineWhen != RoutineWhen.of(routine.kind)) return true
        return when (routineWhen) {
            RoutineWhen.Daily -> at != was.at
            RoutineWhen.Weekly -> at != was.at || days != was.days.toSet()
            RoutineWhen.Every -> minutes != was.minutes || repeatsByDay && at != was.at
            RoutineWhen.Watch -> minutes != was.minutes || check.trim() != was.check
        }
    }
    fun submit() {
        val made = trigger ?: return
        if (routine == null) {
            creating = true
            return store.createRoutine(mapOf("name" to name.trim(), "prompt" to prompt.trim(), "trigger" to made), bot, ::finished)
        }
        val change = buildMap<String, Any?> {
            if (name.trim() != routine.name) put("name", name.trim())
            if (prompt.trim() != routine.prompt) put("prompt", prompt.trim())
            if (scheduleChanged(routine)) {
                put("trigger", made)
                put("time_zone", ZoneId.systemDefault().id)
            }
        }
        if (change.isEmpty()) return store.closeRoutineForm()
        creating = true
        store.updateRoutine(routine, bot, change, ::finished)
    }
    val offered = if (intervals.any { it.first == minutes }) intervals else intervals + (minutes to intervalLabel(minutes))
    val interval: SettingsRowsBuilder = {
        row { SettingsPicker("Every", offered.map { it.second to it.first }, minutes) { minutes = it } }
    }
    val timeOfDay: SettingsRowsBuilder = {
        row { SettingsTime("At", time) { time = it } }
    }
    SettingsScreen(if (routine == null) "New Routine" else "Edit Routine") {
        Column(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalEnabled provides !creating) {
                SettingsList(Modifier.weight(1f), fadesEdges = true) {
                    group(header = "Name") { row { SettingsField("Check the deploys", name, { name = it }) } }
                    group(header = "What ${bot.name} Does", footer = "What it is told each time the routine runs.") {
                        row { SettingsTextEditor("Check last night's deploys and tell me how they went.", prompt, { prompt = it }) }
                    }
                    group(header = "When", bare = true) {
                        row { Segmented(RoutineWhen.entries.map { it.title to it }, routineWhen, { routineWhen = it }, fills = true) }
                    }
                    if (routineWhen == RoutineWhen.Weekly) {
                        group(header = "On", bare = true) {
                            row {
                                Segmented(
                                    weekDays.map { (day, title) -> title to day },
                                    selected = days,
                                    onToggle = { day: String ->
                                        days = if (day in days && days.size > 1) days - day else days + day
                                    },
                                    fills = true,
                                )
                            }
                        }
                    }
                    when (routineWhen) {
                        RoutineWhen.Daily, RoutineWhen.Weekly -> group { timeOfDay() }
                        RoutineWhen.Every -> group {
                            interval()
                            if (repeatsByDay) timeOfDay()
                        }
                        RoutineWhen.Watch -> {
                            group(header = "Check", footer = "A command run in its home folder, or a web address. It runs when what this returns changes.") {
                                row { SettingsField("git log -1 --format=%h", check, { check = it }, monospaced = true, keyboardOptions = plainKeyboard) }
                            }
                            group { interval() }
                        }
                    }
                }
            }
            SettingsBottomButton(if (routine == null) "Create Routine" else "Save", pending = creating, disabled = !ready) { submit() }
        }
    }
}

/** "09:00" as a time of day; none for what isn't one. */
private fun timeOfDay(at: String): LocalTime? = runCatching { LocalTime.parse(at) }.getOrNull()

private typealias SettingsRowsBuilder = app.motile.settings.SettingsRows.() -> Unit
