package app.motile.settings

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.composer.DictationOffer
import app.motile.core.AppStore
import app.motile.core.DeviceEngine
import app.motile.core.DictationModel
import app.motile.core.DictationNeed
import app.motile.core.DictationShortcut
import app.motile.core.MicrophoneTest
import app.motile.core.SpeechLocales
import app.motile.core.VoiceModel
import app.motile.core.VoiceProvider
import app.motile.core.VoiceSettings
import app.motile.core.VoiceTarget
import app.motile.core.VoiceWord
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.Chip
import app.motile.ui.SheetBarButton
import app.motile.ui.Spinner
import app.motile.ui.Switch
import app.motile.ui.Text

/** Dictation: where its audio goes, the models and keys that write it out, and what is done with the text. */
@Composable
fun VoicePage() {
    val store = LocalStore.current
    val dictation = store.dictation
    val navigator = LocalSettingsNavigator.current
    var waiting by remember { mutableStateOf<(() -> Unit)?>(null) }
    val microphone = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) waiting?.invoke() else store.errorMessage = DictationModel.MICROPHONE_REFUSED
        waiting = null
    }
    val allowing = { test: () -> Unit ->
        if (dictation.asksMicrophone) {
            waiting = test
            microphone.launch(Manifest.permission.RECORD_AUDIO)
        } else {
            test()
        }
    }
    var cue by remember { mutableStateOf(dictation.settings.correctionCue) }
    LaunchedEffect(Unit) { dictation.readGoogleStatus() }
    DisposableEffect(Unit) { onDispose { dictation.endTests() } }
    SettingsList(target = store.settingsTarget, reached = { store.settingsTarget = null }) {
        target(dictation)
        transcription(dictation, navigator)
        providers(dictation, navigator)
        language(dictation)
        dictionary(store, navigator)
        text(dictation, cue) { cue = it }
        shortcut(store)
        microphones(dictation)
        tests(dictation, allowing)
    }
}

private fun SettingsGroups.target(dictation: DictationModel) {
    val options = buildList {
        if (dictation.deviceAvailable) add("This ${Platform.device}" to VoiceTarget.Device)
        for (server in dictation.voiceServers) add(server.name to VoiceTarget.Server(server.id))
        for (server in dictation.providerServers) {
            for (provider in dictation.providers(server.id)) add("${provider.name} on ${server.name}" to VoiceTarget.Cloud(server.id, provider.id))
        }
        dictation.settings.target?.let { chosen -> if (none { it.second == chosen }) add(dictation.name(chosen) to chosen) }
    }
    val target = dictation.target
    if (options.isEmpty() || target == null) {
        return note("Dictation needs a server with voice, a cloud provider's key on a server, or a ${Platform.device} that writes out speech.")
    }
    group("voice-target", header = "Transcribe With", footer = DictationOffer.destination(target, dictation)) {
        row("voice-target") { SettingsPicker("Transcribe with", options, target, symbol = dictation::symbol) { dictation.setTarget(it) } }
    }
}

private fun SettingsGroups.transcription(dictation: DictationModel, navigator: SettingsNavigator) {
    val device = dictation.models(null)?.takeIf { it.supported && dictation.deviceEngine == DeviceEngine.Whisper }
    group("voice-models", header = "Transcription", footer = "What writes out what is said, on this ${Platform.device} and on your servers.") {
        if (dictation.deviceEngine == DeviceEngine.Google) row { GoogleRow(dictation) }
        if (device != null) row {
            SettingsLink({ navigator.push(SettingsRoute.VoiceModels(null)) }) {
                SettingsItem("This ${Platform.device}", null) { SettingsTile(Platform.deviceSymbol) }
                RowText(device.selected?.name ?: "None", color = LocalPalette.current.mutedForeground, maxLines = 1)
            }
        }
        for (server in dictation.voiceServers) row {
            SettingsLink({ navigator.push(SettingsRoute.VoiceModels(server.id)) }) {
                SettingsItem(server.name, null) { SettingsTile(server.icon.symbol) }
                RowText(dictation.models(server.id)?.selected?.name ?: "None", color = LocalPalette.current.mutedForeground, maxLines = 1)
            }
        }
    }
}

/** Google's speech model on this device, and how it stands. */
@Composable
private fun GoogleRow(dictation: DictationModel) {
    val need = dictation.need(VoiceTarget.Device)
    SettingsRow {
        SettingsItem("Google speech recognition", "On this ${Platform.device}, in ${SpeechLocales.name(dictation.settings.language)}")
        when (need) {
            DictationNeed.Ready -> RowText("Ready", color = LocalPalette.current.mutedForeground)
            is DictationNeed.Download -> ActionButton("Download", size = ControlSize.Small) { dictation.download(VoiceTarget.Device) }
            is DictationNeed.Downloading -> Text("${(need.fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = LocalPalette.current.mutedForeground)
            DictationNeed.Preparing -> Spinner(ControlSize.Small.symbol, color = LocalPalette.current.mutedForeground)
            is DictationNeed.Failed -> ActionButton("Try Again", size = ControlSize.Small) { dictation.download(VoiceTarget.Device) }
            else -> RowText("Unavailable", color = LocalPalette.current.mutedForeground)
        }
    }
}

private fun SettingsGroups.providers(dictation: DictationModel, navigator: SettingsNavigator) {
    val single = dictation.providerServers.singleOrNull()
    group(
        "voice-providers", header = "Cloud Providers",
        footer = "A server keeps each key and sends your recordings on with it. The key never comes back to this ${Platform.device}.",
    ) {
        for (provider in dictation.providerIDs) row {
            val route = if (single != null) SettingsRoute.VoiceProvider(single.id, provider) else SettingsRoute.VoiceProviderServers(provider)
            SettingsLink({ navigator.push(route) }) {
                SettingsItem(VoiceProvider.name(provider), null) { SettingsTile(VoiceProvider.symbol(provider)) }
                RowText(dictation.keySummary(provider), color = LocalPalette.current.mutedForeground, maxLines = 1)
            }
        }
    }
}

private fun SettingsGroups.language(dictation: DictationModel) {
    val settings = dictation.settings
    val languages = (listOf(VoiceSettings.AUTO) + SpeechLocales.offered).map { SpeechLocales.name(it) to it }
    group(
        "voice-language", header = "Language",
        footer = "Auto is this ${Platform.device}’s language on its own recognizer. Translating works with Whisper and some cloud providers.",
    ) {
        row { SettingsPicker("Language", languages, settings.language) { dictation.set(settings.copy(language = it), "language" to it) } }
        row { SettingsToggle("Translate to English", settings.translate) { dictation.set(settings.copy(translate = it), "translate" to it) } }
    }
}

private fun SettingsGroups.dictionary(store: AppStore, navigator: SettingsNavigator) {
    val dictation = store.dictation
    group(
        "voice-dictionary", header = "Dictionary",
        footer = "Words dictation gets wrong, spelled the way you want them. Each project has its own in Settings → Projects.",
    ) {
        row {
            SettingsLink({ navigator.push(SettingsRoute.VoiceWords(null)) }) {
                RowText("Words", Modifier.weight(1f), maxLines = 1)
                RowText("${dictation.settings.words.size}", color = LocalPalette.current.mutedForeground)
            }
        }
    }
}

private fun SettingsGroups.text(dictation: DictationModel, cue: String, setCue: (String) -> Unit) {
    val settings = dictation.settings
    group(
        "voice-text", header = "Text",
        footer = "Cleanup sends the text and the draft around it, never your audio, to your server’s text generation, which fixes punctuation, numbers and what you corrected as you spoke.",
    ) {
        row {
            SettingsRow {
                SettingsItem("Skip silence", "A recording without speech writes nothing.", lines = Int.MAX_VALUE)
                Switch(settings.skipSilence, { dictation.set(settings.copy(skipSilence = it), "skip_silence" to it) })
            }
        }
        row {
            SettingsRow {
                SettingsItem("Remove fillers", "Leaves out um, uh and the like.", lines = Int.MAX_VALUE)
                Switch(settings.removeFillers, { dictation.set(settings.copy(removeFillers = it), "remove_fillers" to it) })
            }
        }
        row {
            SettingsRow {
                val caption = if (settings.cleanup && !dictation.canCleanUp) "No connected server can clean up right now, so the text comes as it was said." else null
                SettingsItem("Transcript cleanup", caption, lines = Int.MAX_VALUE)
                Switch(settings.cleanup, { dictation.set(settings.copy(cleanup = it), "cleanup" to it) })
            }
        }
        if (settings.cleanup) row {
            SettingsField("Correction cue, as “scratch that”", cue, { text ->
                setCue(text)
                dictation.set(settings.copy(correctionCue = text), "correction_cue" to text)
            })
        }
    }
}

private fun SettingsGroups.shortcut(store: AppStore) {
    val settings = store.dictation.settings
    val keys = store.shortcuts.label("dictation.toggle") ?: "Ctrl+Shift+D"
    group("voice-shortcut", header = "Dictation Shortcut", footer = "${settings.shortcut.description} The keys are $keys; Esc drops what is recorded.") {
        row {
            SettingsPicker("Shortcut", DictationShortcut.entries.map { it.label to it }, settings.shortcut) {
                store.dictation.set(settings.copy(shortcut = it), "shortcut_mode" to it.raw)
            }
        }
    }
}

private fun SettingsGroups.microphones(dictation: DictationModel) {
    val settings = dictation.settings
    val ranked = settings.microphones
    fun move(from: Int, to: Int) {
        val moved = ranked.toMutableList().apply { add(to, removeAt(from)) }
        dictation.set(settings.copy(microphones = moved), "microphones" to moved.map { it.raw })
    }
    group("voice-microphones", header = "Microphone Priority", footer = "The first one connected is used.") {
        for ((index, kind) in ranked.withIndex()) row {
            SettingsRow {
                RowText("${index + 1}. ${kind.label}", Modifier.weight(1f), maxLines = 1)
                Row {
                    ActionButton(icon = Symbol.ChevronUp, help = "Move up", size = ControlSize.Small, disabled = index == 0) { move(index, index - 1) }
                    ActionButton(icon = Symbol.ChevronDown, help = "Move down", size = ControlSize.Small, disabled = index == ranked.lastIndex) { move(index, index + 1) }
                }
            }
        }
    }
}

private fun SettingsGroups.tests(dictation: DictationModel, allowing: (() -> Unit) -> Unit) {
    val microphone = dictation.microphoneTest
    val test = dictation.modelTest
    val target = dictation.target
    group("voice-tests", header = "Testing") {
        row {
            SettingsRow {
                val said = when (microphone.phase) {
                    null -> "Records ten seconds and plays them back. Nothing is written out."
                    MicrophoneTest.Phase.Recording -> "Recording. Speak now."
                    MicrophoneTest.Phase.Playing -> "Playing it back."
                }
                SettingsItem("Test microphone", said, lines = Int.MAX_VALUE)
                val title = when (microphone.phase) {
                    null -> "Start"
                    MicrophoneTest.Phase.Recording -> "Play Back"
                    MicrophoneTest.Phase.Playing -> "Stop"
                }
                ActionButton(title, size = ControlSize.Small) {
                    if (microphone.phase != null) return@ActionButton microphone.stop()
                    allowing {
                        microphone.start(dictation.settings.microphones, dictation.standIn) { dictation.store?.errorMessage = "The microphone couldn’t start: ${it.message}" }
                    }
                }
            }
        }
        row {
            SettingsRow {
                val said = when (test) {
                    null -> "Records a few seconds and shows what ${target?.let(dictation::name) ?: "dictation"} writes, as it comes."
                    is DictationModel.ModelTest.Recording -> "Recording. Speak now."
                    DictationModel.ModelTest.Transcribing -> "Writing it out."
                    is DictationModel.ModelTest.Heard -> test.text.ifEmpty { "Nothing was heard." }
                    is DictationModel.ModelTest.Failed -> test.error
                }
                SettingsItem("Test model", said, lines = Int.MAX_VALUE)
                val recording = test is DictationModel.ModelTest.Recording
                ActionButton(
                    if (recording) "Stop" else "Start", size = ControlSize.Small, pending = test == DictationModel.ModelTest.Transcribing, disabled = target == null,
                ) {
                    if (recording) return@ActionButton dictation.stopModelTest()
                    allowing { dictation.startModelTest() }
                }
            }
        }
    }
}

/** A machine's Whisper models: its catalog by language, to download, use and remove, a file of its own, and how it runs. */
@Composable
internal fun VoiceModelsPage(machine: String?) {
    val dictation = LocalStore.current.dictation
    val models = dictation.models(machine)
    val title = machine?.let(dictation::serverName) ?: "This ${Platform.device}"
    var language by remember { mutableStateOf(dictation.settings.language) }
    var path by remember { mutableStateOf("") }
    fun useExisting() {
        dictation.modelCommand("voice_model_use_existing", machine, mapOf("path" to path.trim()))
        path = ""
    }
    SettingsScreen(title) {
        SettingsList {
            if (models == null || !models.supported) return@SettingsList note("$title doesn’t run Whisper.")
            val languages = listOf("All Languages" to VoiceSettings.AUTO) + SpeechLocales.offered.map { SpeechLocales.name(it) to it }
            group { row { SettingsPicker("Shown for", languages, language) { language = it } } }
            group("models", header = "Models", footer = "Large v3 Turbo is used until another is chosen.") {
                for (model in models.models.filter { it.speaks(language) }) row { ModelRow(model, machine, dictation) }
            }
            group("existing", header = "Use Existing", footer = "A ggml or gguf model file on $title.") {
                row {
                    SettingsField(
                        "/path/to/model.bin", path, { path = it }, monospaced = true, keyboardOptions = plainKeyboard,
                        onSubmit = ::useExisting, ready = path.isNotBlank(),
                    )
                }
                row { SettingsButton("Use This File", enabled = path.isNotBlank(), onClick = ::useExisting) }
            }
            group(
                "advanced", header = "Advanced",
                footer = "Auto runs on the GPU, and on the CPU after an error there. Streaming shows the text as you speak; without it, the text comes once you stop.",
            ) {
                val devices = listOf("Auto" to "auto", "GPU" to "gpu", "CPU" to "cpu")
                row { SettingsPicker("Device", devices, models.device) { dictation.modelCommand("voice_model_settings", machine, mapOf("device" to it)) } }
                row {
                    SettingsPicker("Unload after", unloadOptions(models.idleUnloadSecs), models.idleUnloadSecs) {
                        dictation.modelCommand("voice_model_settings", machine, mapOf("idle_unload_secs" to it))
                    }
                }
                row { SettingsToggle("Streaming transcription", models.streaming) { dictation.modelCommand("voice_model_settings", machine, mapOf("streaming" to it)) } }
                row { SettingsButton("Unload Now", enabled = models.loaded) { dictation.modelCommand("voice_model_unload", machine) } }
            }
        }
    }
}

/** The idle times a model is unloaded after, with `current` among them. */
private fun unloadOptions(current: Int): List<Pair<String, Int>> {
    val minutes = (listOf(60, 180, 300, 600, 1800) + current).filter { it > 0 }.distinct().sorted()
    return minutes.map { seconds -> (if (seconds % 60 == 0) plural(seconds / 60, "Minute") else plural(seconds, "Second")) to seconds }
}

private fun plural(count: Int, unit: String): String = if (count == 1) "1 $unit" else "$count ${unit}s"

@Composable
private fun ModelRow(model: VoiceModel, machine: String?, dictation: DictationModel) {
    val palette = LocalPalette.current
    val use = { id: String -> dictation.modelCommand("voice_model_use", machine, mapOf("model" to id)) }
    SettingsRow {
        val languages = if (model.languages.isEmpty() || "multilingual" in model.languages) "Every language" else model.languages.joinToString(", ") { SpeechLocales.name(it) }
        SettingsItem(
            model.name, listOfNotNull(model.sizeText, languages).joinToString(" · "), lines = 2,
            mark = if (model.selected) ({ Chip("In use", compact = true) }) else null,
            footer = model.error?.takeIf { model.status == VoiceModel.Status.Failed }?.let { error -> { Text(error, size = NOTE_TEXT, color = palette.destructive) } },
        )
        when (model.status) {
            VoiceModel.Status.Missing -> ActionButton("Download", size = ControlSize.Small) {
                dictation.modelCommand("voice_model_download", machine, mapOf("model" to model.id))
            }
            VoiceModel.Status.Downloading -> {
                Text("${(model.fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = palette.mutedForeground)
                ActionButton(icon = Symbol.X, help = "Cancel the download", size = ControlSize.Small) {
                    dictation.modelCommand("voice_model_cancel", machine, mapOf("model" to model.id))
                }
            }
            VoiceModel.Status.Ready -> {
                if (!model.selected) ActionButton("Use", size = ControlSize.Small) { use(model.id) }
                ActionButton(icon = Symbol.Trash2, help = "Remove", size = ControlSize.Small) {
                    dictation.modelCommand("voice_model_remove", machine, mapOf("model" to model.id))
                }
            }
            VoiceModel.Status.Failed -> ActionButton("Try Again", size = ControlSize.Small) {
                dictation.modelCommand("voice_model_download", machine, mapOf("model" to model.id))
            }
        }
    }
}

/** A cloud provider's servers: its key on every one of them, or on each. */
@Composable
internal fun VoiceProviderServersPage(provider: String) {
    val dictation = LocalStore.current.dictation
    val navigator = LocalSettingsNavigator.current
    SettingsScreen(VoiceProvider.name(provider)) {
        SettingsList {
            group {
                row {
                    SettingsLink({ navigator.push(SettingsRoute.VoiceProvider(null, provider)) }) {
                        SettingsItem("Every Server", null) { SettingsTile(VoiceProvider.symbol(provider)) }
                    }
                }
            }
            group("servers", header = "Servers") {
                for (server in dictation.providerServers(provider)) row {
                    SettingsLink({ navigator.push(SettingsRoute.VoiceProvider(server.id, provider)) }) {
                        SettingsItem(server.name, null) { SettingsTile(server.icon.symbol) }
                        RowText(if (dictation.hasKey(server.id, provider)) "Key set" else "No key", color = LocalPalette.current.mutedForeground, maxLines = 1)
                    }
                }
            }
        }
    }
}

/** A cloud provider's key and model, which a server keeps; with no server, the key every server that offers it keeps. */
@Composable
internal fun VoiceProviderPage(server: String?, provider: String) {
    val dictation = LocalStore.current.dictation
    val navigator = LocalSettingsNavigator.current
    val servers = server?.let(::listOf) ?: dictation.providerServers(provider).map { it.id }
    val entry = server?.let { id -> dictation.providers(id).firstOrNull { it.id == provider } }
    val name = VoiceProvider.name(provider)
    var key by remember { mutableStateOf("") }
    fun save() {
        for (id in servers) dictation.setProvider(id, provider, key = key.trim())
        navigator.pop()
    }
    val trailing: @Composable () -> Unit = { SheetBarButton("Save", disabled = key.isBlank(), onClick = ::save) }
    val footer = if (server == null) {
        "Every server keeps it and sends your recordings to $name with it. It never comes back to this ${Platform.device}."
    } else {
        val kept = if (entry?.configured == true) "A key is set; a new one replaces it." else "No key is set yet."
        "$kept ${dictation.serverName(server)} keeps it and sends your recordings to $name with it. It never comes back to this ${Platform.device}."
    }
    SettingsScreen(name, trailing = trailing) {
        SettingsList {
            group("for") { row { KeyFor(provider, servers, dictation) } }
            group("key", header = "API Key", footer = footer) {
                row { SettingsField("Key", key, { key = it }, monospaced = true, secure = true, onSubmit = ::save, ready = key.isNotBlank()) }
            }
            if (server == null || entry == null) return@SettingsList
            if (entry.configured) group {
                row {
                    SettingsButton("Remove Key", destructive = true) {
                        dictation.setProvider(server, provider, key = "")
                        navigator.pop()
                    }
                }
            }
            if (entry.models.isNotEmpty()) group("model", header = "Model") {
                row { SettingsPicker("Model", entry.models.map { it to it }, entry.model ?: entry.models.first()) { dictation.setProvider(server, provider, model = it) } }
            }
        }
    }
}

/** What a key is for: its provider, and the servers that keep it, each behind its icon. */
@Composable
private fun KeyFor(provider: String, servers: List<String>, dictation: DictationModel) {
    SettingsRow {
        SettingsItem(
            VoiceProvider.name(provider), null,
            footer = { Facts { for (server in servers) Fact(dictation.serverName(server)) { MutedMark(dictation.serverSymbol(server)) } } },
        ) { SettingsTile(VoiceProvider.symbol(provider)) }
    }
}

/** The personal dictionary, or a project's: its words with what dictation hears them as, to add, change and remove. */
@Composable
internal fun VoiceWordsPage(projectID: String?) {
    val store = LocalStore.current
    val dictation = store.dictation
    val project = projectID?.let(store::project)
    val words = if (project != null) dictation.words(project) else dictation.settings.words
    val others = if (project != null) dictation.settings.words.size else 0
    val room = VoiceWord.room(words.size, others)
    var term by remember { mutableStateOf("") }
    var aliases by remember { mutableStateOf("") }
    val save = { changed: List<VoiceWord> -> if (project != null) dictation.setWords(changed, project) else dictation.setWords(changed) }
    val replaces = words.any { it.term.equals(term.trim(), ignoreCase = true) }
    val canAdd = term.isNotBlank() && (room > 0 || replaces)
    fun add() {
        save(VoiceWord.replacing(words, VoiceWord(term.trim(), VoiceWord.aliases(aliases))))
        term = ""
        aliases = ""
    }
    LaunchedEffect(project?.id) { project?.let(dictation::readWords) }
    val footer = listOfNotNull(
        "Dictation writes Motile wherever it hears motel or mo tile.",
        "Used in this project’s threads, with yours. Where both have a word, this one wins.".takeIf { project != null },
        "Full: ${VoiceWord.LIMIT} words at most, yours and a project’s together.".takeIf { room == 0 },
    ).joinToString(" ")
    SettingsScreen(if (project == null) "Dictionary" else "Dictation Dictionary") {
        SettingsList {
            group("term", header = "Correct Spelling") {
                row { SettingsField("Motile", term, { term = it }, onSubmit = ::add, ready = canAdd, last = false) }
            }
            group("aliases", header = "Heard As", footer = footer) {
                row { SettingsField("motel, mo tile", aliases, { aliases = it }, onSubmit = ::add, ready = canAdd) }
            }
            group("add") {
                row {
                    SettingsButton(if (replaces) "Change" else "Add", enabled = canAdd, onClick = ::add)
                }
            }
            group("words", header = "Words") {
                for (word in words) row {
                    SettingsPressRow({
                        term = word.term
                        aliases = word.aliases.joinToString(", ")
                    }) {
                        SettingsItem(word.term, word.aliases.takeIf { it.isNotEmpty() }?.joinToString(", ", prefix = "Heard as "))
                        ActionButton(icon = Symbol.Trash2, help = "Remove", size = ControlSize.Small) { save(words - word) }
                    }
                }
            }
        }
    }
}
