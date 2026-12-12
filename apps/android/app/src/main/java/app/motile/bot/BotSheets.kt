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
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Access
import app.motile.core.Agent
import app.motile.core.AgentAccount
import app.motile.core.AppStore
import app.motile.core.BotColor
import app.motile.core.BotInfo
import app.motile.core.BotShape
import app.motile.core.Loaded
import app.motile.core.ModelInfo
import app.motile.core.botServers
import app.motile.core.createBot
import app.motile.core.createRoutine
import app.motile.core.loadBotFaces
import app.motile.core.readBotFile
import app.motile.core.updateBot
import app.motile.core.writeBotFile
import app.motile.platform.scaled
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
import app.motile.ui.Swatch
import app.motile.ui.TimeField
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
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background

/** The face pickers: the colours and the shapes, the chosen one of each marked, each in two rows on a phone's narrow screen. */
@Composable
fun BotFacePicker(shape: BotShape, color: BotColor, onShape: (BotShape) -> Unit, onColor: (BotColor) -> Unit) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    LaunchedEffect(Unit) { store.loadBotFaces() }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (row in BotColor.entries.chunked(5)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (option in row) Swatch(option.color(palette), option.title, selected = option == color, size = ControlSize.Large) { onColor(option) }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (row in BotShape.entries.chunked(4)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (option in row) {
                    val drawing = store.botFaces[option] ?: return@Row
                    ActionButton(
                        picture = { BotFace(drawing, color, IconSize.Xl) }, help = option.title, variant = ButtonVariant.Ghost,
                        size = ControlSize.Large, selected = option == shape,
                    ) { onShape(option) }
                }
            }
        }
    }
}

/** The New Bot sheet: the face large, its pickers, its name and its server, and the button that makes it under them. */
@Composable
fun NewBotSheet() {
    val store = LocalStore.current
    val new = store.newBot ?: return
    val servers = store.botServers
    SettingsScreen("New Bot") {
        Column(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalEnabled provides !new.creating) {
                SettingsList(Modifier.weight(1f), fadesEdges = true) {
                    group(bare = true) {
                        row {
                            BotFaceHeader(new.shape, new.color, scaled(96f).dp, { store.newBot = store.newBot?.copy(shape = it) }) {
                                store.newBot = store.newBot?.copy(color = it)
                            }
                        }
                    }
                    group(header = "Name") {
                        row { SettingsField("Name", new.name, { store.newBot = store.newBot?.copy(name = it) }) }
                    }
                    if (servers.size > 1) {
                        group {
                            row {
                                SettingsPicker("Server", servers.map { it.name to it.id }, new.serverID ?: "") { id ->
                                    store.newBot = store.newBot?.copy(serverID = id)
                                }
                            }
                        }
                    }
                }
            }
            SettingsBottomButton("Create Bot", pending = new.creating, disabled = new.trimmedName.isEmpty() || servers.isEmpty()) { store.createBot() }
        }
    }
}

/** The face large over its pickers, at the top of the New Bot sheet and of a bot's settings. */
@Composable
private fun BotFaceHeader(shape: BotShape, color: BotColor, side: androidx.compose.ui.unit.Dp, onShape: (BotShape) -> Unit, onColor: (BotColor) -> Unit) {
    val store = LocalStore.current
    Column(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        store.botFaces[shape]?.let { BotFace(it, color, side) }
        BotFacePicker(shape, color, onShape, onColor)
    }
}

/** A model a bot can run, under one of its server's accounts. */
class BotModelChoice(val model: ModelInfo, val account: AgentAccount, val label: String) {
    val id: String get() = "${account.id}/${model.id}"
}

/** What the settings change of a bot, kept until they are saved. */
data class BotSettingsDraft(
    val name: String,
    val description: String,
    val shape: BotShape,
    val color: BotColor,
    val choice: String?,
    val effort: String,
    val access: Access,
    val muted: Boolean,
) {
    /** What `update_bot` is sent: only what changed since the settings opened. */
    fun change(old: BotSettingsDraft, choices: List<BotModelChoice>): Map<String, Any?> = buildMap {
        val name = name.trim()
        if (name.isNotEmpty() && name != old.name) put("name", name)
        val description = description.trim()
        if (description != old.description) put("description", description)
        if (shape != old.shape || color != old.color) put("face", mapOf("shape" to shape.raw, "color" to color.raw))
        if (choice != old.choice) {
            choices.firstOrNull { it.id == choice }?.let { picked ->
                put("model", picked.model.id)
                put("agent_account", picked.account.id)
            }
        }
        if (effort != old.effort) put("effort", effort)
        if (access != old.access) put("access", access.raw)
        if (muted != old.muted) put("muted", muted)
    }

    companion object {
        /** The bot's settings, its effort the one its model runs at when it has none of its own. */
        fun of(bot: BotInfo, choice: BotModelChoice?) = BotSettingsDraft(
            bot.name, bot.description, bot.shape, bot.color, choice?.id, effort(bot.chat.effort ?: "", choice?.model), bot.chat.access, bot.muted,
        )

        fun effort(effort: String, model: ModelInfo?): String {
            if (model == null || effort in model.effortChoices) return effort
            return model.defaultEffort ?: model.effortChoices.firstOrNull() ?: ""
        }
    }
}

/** The models a bot can run on its server, each with its account. */
fun AppStore.botModelChoices(bot: BotInfo): List<BotModelChoice> {
    val server = server(bot.serverID) ?: return emptyList()
    val agents = if (server.switchesAccounts) Agent.entries else listOf(bot.chat.agent)
    return agents.flatMap { agent ->
        server.accounts(agent).flatMap { account ->
            server.models.filter { it.runs(account) }.map { BotModelChoice(it, account, "${agent.title} · ${server.label(it, account.id)}") }
        }
    }
}

fun botModelChoice(bot: BotInfo, choices: List<BotModelChoice>): BotModelChoice? =
    choices.firstOrNull { it.account.id == bot.chat.agentAccount && it.model.named(bot.chat.model) }
        ?: choices.firstOrNull { it.account.id == bot.chat.agentAccount }
        ?: choices.firstOrNull()

/** A bot's settings: its face, name and description, its instructions, how its agent runs, and whether it alerts. */
@Composable
fun BotSettingsSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val choices = remember(bot.serverID, store.servers) { store.botModelChoices(bot) }
    val opened = remember(bot.id) { BotSettingsDraft.of(bot, botModelChoice(bot, choices)) }
    var draft by remember(bot.id) { mutableStateOf(opened) }
    var instructions by remember(bot.id) { mutableStateOf<Loaded<String>>(Loaded.Loading) }
    var edited by remember(bot.id) { mutableStateOf("") }
    var saving by remember { mutableStateOf(false) }
    var editingInstructions by remember(bot.id) { mutableStateOf(false) }
    LaunchedEffect(bot.id) {
        store.loadBotFaces()
        store.readBotFile(bot, "instructions") { result ->
            instructions = Loaded.of(result, instructions)
            edited = result.getOrNull() ?: ""
        }
    }
    val picked = choices.firstOrNull { it.id == draft.choice }
    val efforts = picked?.model?.effortChoices.orEmpty()
    val instructionsChanged = instructions.value?.let { it != edited } ?: false
    val changed = draft.change(opened, choices).isNotEmpty() || instructionsChanged
    fun save() {
        if (draft.name.isBlank()) return
        val change = draft.change(opened, choices)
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
    Column(Modifier.fillMaxSize()) {
        if (editingInstructions) {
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
                            SettingsPicker("Model", choices.map { it.label to it.id }, draft.choice ?: "") { id ->
                                draft = draft.copy(choice = id, effort = BotSettingsDraft.effort(draft.effort, choices.firstOrNull { it.id == id }?.model))
                            }
                        }
                        if (efforts.isNotEmpty()) {
                            row { SettingsPicker("Reasoning", efforts.map { effortLabel(it) to it }, draft.effort, ::effortSymbol) { draft = draft.copy(effort = it) } }
                        }
                        row { SettingsPicker("Access", Access.entries.map { it.label to it }, draft.access, { it.symbol }) { draft = draft.copy(access = it) } }
                    }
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

private enum class RoutineWhen(val title: String) { Daily("Every Day"), Weekly("Weekly"), Every("Repeating"), Watch("Watch") }

private val weekDays = listOf("mon" to "Mon", "tue" to "Tue", "wed" to "Wed", "thu" to "Thu", "fri" to "Fri", "sat" to "Sat", "sun" to "Sun")
private val intervals = listOf(15 to "Every 15 min", 30 to "Every 30 min", 60 to "Every hour", 120 to "Every 2 hours", 360 to "Every 6 hours", 720 to "Every 12 hours")

/** A new routine of the bot: its name, what the bot is told, and when it runs. */
@Composable
fun NewRoutineSheet(bot: BotInfo) {
    val store = LocalStore.current
    var name by remember { mutableStateOf("") }
    var prompt by remember { mutableStateOf("") }
    var routineWhen by remember { mutableStateOf(RoutineWhen.Daily) }
    var time by remember { mutableStateOf(LocalTime.of(9, 0)) }
    var days by remember { mutableStateOf(setOf("mon")) }
    var minutes by remember { mutableIntStateOf(60) }
    var check by remember { mutableStateOf("") }
    var creating by remember { mutableStateOf(false) }
    val at = "%02d:%02d".format(time.hour, time.minute)
    val trigger: Map<String, Any?>? = when (routineWhen) {
        RoutineWhen.Daily -> mapOf("kind" to "daily", "at" to at)
        RoutineWhen.Weekly -> mapOf("kind" to "weekly", "days" to weekDays.map { it.first }.filter { it in days }, "at" to at)
        RoutineWhen.Every -> mapOf("kind" to "every", "minutes" to minutes)
        RoutineWhen.Watch -> check.trim().takeIf { it.isNotEmpty() }?.let { watched ->
            val target = if (watched.startsWith("http://") || watched.startsWith("https://")) mapOf("url" to watched) else mapOf("command" to watched)
            mapOf("kind" to "watch", "check" to target, "every_minutes" to minutes)
        }
    }
    val ready = trigger != null && name.isNotBlank() && prompt.isNotBlank()
    fun submit() {
        val made = trigger ?: return
        creating = true
        store.createRoutine(mapOf("name" to name.trim(), "prompt" to prompt.trim(), "trigger" to made), bot) { done ->
            creating = false
            if (done) store.newRoutineBotID = null
        }
    }
    val interval: SettingsRowsBuilder = {
        row { SettingsPicker("How often", intervals.map { it.second to it.first }, minutes) { minutes = it } }
    }
    SettingsScreen("New Routine") {
        Column(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalEnabled provides !creating) {
                SettingsList(Modifier.weight(1f), fadesEdges = true) {
                    group(header = "Name") { row { SettingsField("Check the deploys", name, { name = it }) } }
                    group(header = "What ${bot.name} does", footer = "What it is told each time the routine runs.") {
                        row { SettingsTextEditor("Check last night's deploys and tell me how they went.", prompt, { prompt = it }) }
                    }
                    group(header = "When", bare = true) {
                        row { Segmented(RoutineWhen.entries.map { it.title to it }, routineWhen, { routineWhen = it }, fills = true) }
                    }
                    if (routineWhen == RoutineWhen.Weekly) {
                        group(header = "On", bare = true) {
                            row {
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                    for ((day, title) in weekDays) {
                                        ActionButton(title, modifier = Modifier.weight(1f), variant = ButtonVariant.Ghost, size = ControlSize.Small, selected = day in days, fills = true) {
                                            days = if (day in days && days.size > 1) days - day else days + day
                                        }
                                    }
                                }
                            }
                        }
                    }
                    when (routineWhen) {
                        RoutineWhen.Daily, RoutineWhen.Weekly -> group {
                            row {
                                SettingsRow {
                                    RowText("At", Modifier.weight(1f))
                                    TimeField(time, { time = it }, fills = false)
                                }
                            }
                        }
                        RoutineWhen.Every -> group { interval() }
                        RoutineWhen.Watch -> {
                            group(header = "Check", footer = "A command run in its home folder, or a web address. It runs when what this returns changes.") {
                                row { SettingsField("git log -1 --format=%h", check, { check = it }, monospaced = true, keyboardOptions = plainKeyboard) }
                            }
                            group { interval() }
                        }
                    }
                }
            }
            SettingsBottomButton("Create Routine", pending = creating, disabled = !ready) { submit() }
        }
    }
}

private typealias SettingsRowsBuilder = app.motile.settings.SettingsRows.() -> Unit
