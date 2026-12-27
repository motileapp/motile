@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)

package app.motile.composer

import android.content.ClipData
import android.view.KeyCharacterMap
import android.view.KeyEvent as AndroidKeyEvent
import android.webkit.MimeTypeMap
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.content.MediaType
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.TransferableContent
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.content.hasMediaType
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.AttachmentMarks
import app.motile.core.ChipKind
import app.motile.core.ComposerScope
import app.motile.core.DictationModel
import app.motile.core.SkillMenuKey
import app.motile.core.SkillPick
import app.motile.core.SkillSpan
import app.motile.core.readSkillMenu
import app.motile.core.readSkillSpans
import app.motile.core.skillKey
import app.motile.core.skillMenuTakesKeys
import app.motile.composer.SkillChip.drawBox
import app.motile.platform.Platform
import app.motile.platform.scaled
import app.motile.theme.LocalDark
import app.motile.theme.Palette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ImageFiles
import app.motile.ui.Text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.max
import kotlin.math.min

/** The composer's text: its font, and how tall it grows. */
object ComposerText {
    /** Seventeen, as iOS's composer, with lines a chip fits on. */
    val style = Theme.ui(TextSize.Lg).copy(lineHeight = scaled(19f).sp)
    val verticalInset = 8.dp
    val horizontalInset = 2.dp
    /** One line: a phone has no room to spare, and the composer grows with what is typed. */
    val minimumHeight = scaled(19f).dp + verticalInset * 2
    val maximumHeight = 180.dp
}

/**
 * What is written in the composer as it is edited: the text, which holds each skill as its `$name`
 * and each thread as its link, and those of them that show as chips. A chip is one piece: the cursor steps over it and a
 * delete takes it whole.
 */
@Stable
class ComposerTextModel(private val store: AppStore, val scope: ComposerScope = ComposerScope.Main) {
    val state = TextFieldState()
    var chips by mutableStateOf(emptyList<ChipRange>())
        private set
    var focused by mutableStateOf(false)
    /** What dictation hears, shown after the text until it is written into it. */
    val pending = DictationPending()

    /** The draft the text was loaded from, and what was last written to it or read from it. */
    private var key: String? = null
    private var synced: String? = null
    /** The last skill picked from the menu that the text has put in. */
    private var picked: Int? = store.skillPick?.id
    /** An edit put in more than a character at once, as a paste does. */
    private var pasted = false
    /** What was last told to the menu as typed before the cursor. */
    private var reported: String? = null

    /** The chips that are still where the text says, in order. */
    fun chips(text: CharSequence): List<ChipRange> = chips.filter { it.holds(text) }.sortedBy { it.start }

    /** The text with each chip's characters as one character that is no word, as the core and the menu read it. */
    private fun masked(text: String): String {
        val masked = StringBuilder(text)
        for (chip in chips(text)) for (index in chip.start until chip.end) masked.setCharAt(index, '￼')
        return masked.toString()
    }

    /** Shows the store's draft, when it isn't what is shown. */
    fun load(draftKey: String, draft: String) {
        if (draftKey == key && draft == synced) return
        key = draftKey
        synced = draft
        if (state.text.toString() != draft) state.setTextAndPlaceCursorAtEnd(draft)
        val known = store.chippedDraft?.takeIf { it.first == draft }?.second ?: AttachmentMarks.spans(draft, store.attachmentNames(draftKey))
        chips = chipRanges(draft, known)
        chipify(atEnd = true)
    }

    /** Keeps the store's draft as the text is, and makes chips of what was just finished. */
    fun changed(text: String) {
        if (key == store.composerKey(scope) && text != synced) {
            synced = text
            store.setDraft(text, scope)
            store.engagement.interacted()
        }
        val wasPasted = pasted
        pasted = false
        val cursor = state.selection.start
        if (wasPasted) return chipify(atEnd = true)
        if (cursor > 0 && cursor <= text.length && text[cursor - 1].isWhitespace()) chipify(atEnd = false)
    }

    /** Tells the store the main composer's text and the chips it shows, which the message sent from it shows at once. */
    fun reportShown(text: String) {
        if (scope != ComposerScope.Main) return
        store.shownChips = text to chips(text).map { it.span }
    }

    /** Tells the menu what is typed before the cursor, or that nothing is, when that changed. */
    fun readMenu() {
        val selection = state.selection
        val text = state.text.toString()
        val before = if (!focused || !selection.collapsed) "" else masked(text).substring(0, min(selection.start, text.length))
        if (before == reported) return
        reported = before
        store.readSkillMenu(before, scope)
    }

    /** Types the text where the cursor is, as a keyboard does. */
    fun insert(typed: String) {
        val selection = state.selection
        replace(selection.min, selection.max, typed)
    }

    /** Puts the marks of the files just attached at the cursor, each as its chip apart from the words around it, once the text is the one they are for. */
    fun putMarks() {
        if (key != store.composerKey(scope) || state.text.toString() != store.draft(scope)) return
        for ((written, label) in store.takeAddedMarks(scope)) {
            val text = state.text
            val at = state.selection.max
            val before = if (at > 0 && !text[at - 1].isWhitespace()) " " else ""
            val after = if (at < text.length && text[at].isWhitespace()) "" else " "
            replace(at, at, "$before$written$after")
            chips = chips + ChipRange(at + before.length, written, label, label, AttachmentMarks.kind(written))
        }
    }

    /** Has the chips of attached files show the names their files have now, as one marked up or named late has another. */
    fun nameAttachedFiles(names: List<String>) {
        if (chips.none { it.kind.marksAttachment }) return
        val labels = AttachmentMarks.of(names).associate { it.written to it.label }
        chips = chips.map { chip -> labels[chip.written]?.let { chip.copy(name = it, label = it) } ?: chip }
    }

    /** Puts the picked skill, command, thread, model or server in place of the word typed before the cursor, as its chip. */
    fun put(pick: SkillPick?) {
        if (pick == null || pick.id == picked) return
        picked = pick.id
        if (store.skillMenuScope != scope) return
        val text = state.text.toString()
        val word = skillWord(masked(text), state.selection.start) ?: return
        val written = when (pick.kind) {
            ChipKind.Thread, ChipKind.Quote, ChipKind.Reply -> pick.link ?: return
            ChipKind.Command, ChipKind.Fork -> "/" + pick.name
            ChipKind.Skill, ChipKind.File, ChipKind.AttachedImage, ChipKind.AttachedVideo, ChipKind.AttachedFile -> "$" + pick.name
            ChipKind.Model, ChipKind.Server, ChipKind.Member -> pick.mention?.written ?: return
        }
        replace(word.first, word.last + 1, "$written ")
        chips = chips + ChipRange(word.first, written, pick.name, pick.label, pick.kind, pick.mention)
    }

    private fun replace(start: Int, end: Int, with: String) {
        state.edit {
            replace(start, end, with)
            selection = TextRange(start + with.length)
        }
        chips = shifted(chips, listOf(TextRange(start, end) to with.length))
    }

    /**
     * Makes the text's `$name`s of skills chips, the side chat command it starts with, and the models, the servers, the bots and the
     * threads it names: each once its word is finished, or with `atEnd` when it ends the text, and a link as soon as it is whole.
     * Skills still on their way become chips once they came.
     */
    private fun chipify(atEnd: Boolean, wait: Boolean = false) {
        val asked = state.text.toString()
        if (!SkillSpan.mayBeIn(asked)) return
        store.readSkillSpans(asked, scope, wait) { spans, waiting ->
            if (state.text.toString() != asked) return@readSkillSpans if (wait) chipify(atEnd = false) else Unit
            val made = chips(asked)
            val ended = spans.filter { span ->
                if (span.start < 0 || span.end > asked.length) return@filter false
                if (made.any { it.start < span.end && span.start < it.end }) return@filter false
                span.ended(asked, atEnd)
            }
            if (ended.isNotEmpty()) chips = made + chipRanges(asked, ended)
            if (waiting) chipify(atEnd, wait = true)
        }
    }

    private fun chipRanges(text: String, spans: List<SkillSpan>): List<ChipRange> = spans
        .filter { it.start >= 0 && it.end <= text.length }
        .map { ChipRange(it.start, text.substring(it.start, it.end), it.name, it.label, it.kind, it.mention) }

    /** Keeps the chips where their text moved to, and has a delete that cuts into one take it whole. */
    val keeper = InputTransformation {
        val changes = changes
        if (changes.changeCount == 1 && chips.isNotEmpty()) {
            val removed = changes.getOriginalRange(0)
            val added = changes.getRange(0)
            val cut = chips.firstOrNull { it.start < removed.max && removed.min < it.end }
            if (added.collapsed && !removed.collapsed && cut != null && (removed.min > cut.start || removed.max < cut.end)) {
                revertAllChanges()
                replace(min(removed.min, cut.start), max(removed.max, cut.end), "")
            }
        }
        val edits = (0 until this.changes.changeCount).map { index ->
            this.changes.getOriginalRange(index) to this.changes.getRange(index).length
        }
        if (edits.any { (removed, length) -> length - removed.length > 1 }) pasted = true
        if (typedNewLine() && store.skillMenuTakesKeys(scope)) {
            revertAllChanges()
            store.skillKey(SkillMenuKey.Pick) { insert("\n") }
            return@InputTransformation
        }
        if (chips.isNotEmpty()) chips = shifted(chips, edits)
    }

    /** The edit is one new line typed where the cursor was. */
    private fun TextFieldBuffer.typedNewLine(): Boolean {
        if (changes.changeCount != 1 || !changes.getOriginalRange(0).collapsed) return false
        val added = changes.getRange(0)
        return added.length == 1 && asCharSequence()[added.min] == '\n'
    }

    /** Shows each chip's `$name` or link as its chip, and what dictation hears after the text. */
    fun output(palette: Palette) = OutputTransformation {
        val written = asCharSequence().toString()
        for (chip in chips(written).asReversed()) {
            val shown = SkillChip.shown(chip.label, chip.kind)
            replace(chip.start, chip.end, shown)
            addStyle(SkillChip.style(palette, chip.kind, chip.mention), chip.start, chip.start + shown.length)
            for ((style, from, to) in SkillChip.rooms(shown)) addStyle(style, chip.start + from, chip.start + to)
        }
        val heard = store.dictation.pending(scope)
        if (heard.isEmpty()) return@OutputTransformation
        val start = length
        append(heard)
        if (store.dictation.hold == DictationModel.Hold.Cancel) {
            addStyle(SpanStyle(color = palette.mutedStrongerForeground, textDecoration = TextDecoration.LineThrough), start, start + heard.length)
            return@OutputTransformation
        }
        val muted = palette.mutedForeground
        addStyle(SpanStyle(color = muted), start, start + heard.length)
        pending.settled(heard).forEachIndexed { index, settled ->
            if (settled >= 1f) return@forEachIndexed
            addStyle(SpanStyle(color = lerp(palette.process, muted, settled)), start + index, start + index + 1)
        }
    }

    /** Where each chip is in the text as shown, and what it stands for. */
    fun shownChips(): List<Pair<IntRange, ChipRange>> {
        var shift = 0
        return chips(state.text).map { chip ->
            val length = SkillChip.shown(chip.label, chip.kind).length
            val start = chip.start + shift
            shift += length - chip.written.length
            (start until start + length) to chip
        }
    }

    companion object {
        /** The chips after edits, each a range of the text before them and the length it was replaced with, in order. A chip an edit touches is gone. */
        fun shifted(chips: List<ChipRange>, edits: List<Pair<TextRange, Int>>): List<ChipRange> = chips.mapNotNull { chip ->
            var shift = 0
            for ((removed, length) in edits) {
                when {
                    removed.max <= chip.start -> shift += length - removed.length
                    removed.min >= chip.end -> continue
                    else -> return@mapNotNull null
                }
            }
            chip.copy(start = chip.start + shift)
        }
    }
}

/**
 * The composer's text view: grows with what is typed up to a height, past which it scrolls, says
 * `placeholder` while empty and takes pasted images. Enter is a line break on the screen's keyboard
 * and sends from a keyboard with keys; while the skills' menu is open, the arrows, Enter, Tab and
 * Esc are the menu's.
 */
@Composable
fun ComposerTextField(model: ComposerTextModel, placeholder: String, focusRequester: FocusRequester, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    val dark = LocalDark.current
    val style = ComposerText.style.copy(color = palette.foreground)
    val output = remember(model, palette) { model.output(palette) }
    val scroll = rememberScrollState()
    val layout = remember { arrayOfNulls<() -> TextLayoutResult?>(1) }

    LaunchedEffect(model) {
        snapshotFlow { store.composerKey(model.scope) to store.draft(model.scope) }.collect { (key, draft) -> model.load(key, draft) }
    }
    LaunchedEffect(model) {
        snapshotFlow { model.state.text.toString() }.collect { model.changed(it) }
    }
    LaunchedEffect(model) {
        snapshotFlow { model.state.text.toString() to model.chips }.collect { (text, _) -> model.reportShown(text) }
    }
    LaunchedEffect(model) {
        snapshotFlow { Triple(model.state.text.toString(), model.state.selection, model.focused) }.collect { model.readMenu() }
    }
    LaunchedEffect(store.skillPick) { model.put(store.skillPick) }
    val heard = store.dictation.pending(model.scope)
    val marks = store.hasAddedMarks(model.scope) && heard.isEmpty()
    LaunchedEffect(model, marks) {
        if (!marks) return@LaunchedEffect
        // What is typed reaches the store a moment later, and another draft's text the model.
        snapshotFlow { Triple(store.composerKey(model.scope), store.draft(model.scope), model.state.text.toString()) }.collect { model.putMarks() }
    }
    val attached = store.attachmentNames(store.composerKey(model.scope))
    LaunchedEffect(model, attached) { model.nameAttachedFiles(attached) }
    LaunchedEffect(heard) { model.pending.show(heard) }

    BasicTextField(
        state = model.state,
        modifier = modifier
            .heightIn(min = ComposerText.minimumHeight, max = ComposerText.maximumHeight)
            .semantics { contentDescription = "Message" }
            .focusRequester(focusRequester)
            .onFocusChanged { model.focused = it.isFocused }
            .onPreviewKeyEvent { store.composerKeyPress(it, model) }
            .contentReceiver(PastedImages(store, model.scope)),
        readOnly = heard.isNotEmpty(),
        textStyle = style,
        inputTransformation = model.keeper,
        outputTransformation = output,
        lineLimits = TextFieldLineLimits.MultiLine(),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        onTextLayout = { result -> layout[0] = result },
        cursorBrush = SolidColor(palette.primary),
        scrollState = scroll,
        decorator = { field ->
            Box(Modifier.padding(horizontal = ComposerText.horizontalInset, vertical = ComposerText.verticalInset)) {
                if (model.state.text.isEmpty() && heard.isEmpty()) Text(placeholder, style = style, color = palette.mutedStrongerForeground, maxLines = 1)
                Box(Modifier.clipToBounds().drawBehind { drawChips(model, layout[0]?.invoke(), scroll, palette, dark) }) { field() }
            }
        },
    )
}

private fun androidx.compose.ui.graphics.drawscope.DrawScope.drawChips(
    model: ComposerTextModel,
    layout: TextLayoutResult?,
    scroll: ScrollState,
    palette: Palette,
    dark: Boolean,
) {
    if (layout == null) return
    for ((range, chip) in model.shownChips()) {
        drawBox(layout, range.first, range.last + 1, scroll.value.toFloat(), palette, dark, chip.kind, chip.threadID, chip.mention)
    }
}

private val menuKeys = setOf(Key.Enter, Key.NumPadEnter, Key.Tab, Key.DirectionUp, Key.DirectionDown, Key.Escape)

/**
 * What the composer does with a key, ahead of the text: Enter of a keyboard with keys sends, and the skills' menu takes its keys while it
 * is open or on its way. Enter picks from it, or with no skill to pick sends, or starts a new line from the on-screen keyboard.
 */
private fun AppStore.composerKeyPress(event: KeyEvent, model: ComposerTextModel): Boolean {
    if (event.isShiftPressed || event.isAltPressed || event.isCtrlPressed || event.isMetaPressed) return false
    val native = event.nativeKeyEvent
    val screenKey = native.deviceId == KeyCharacterMap.VIRTUAL_KEYBOARD || native.flags and AndroidKeyEvent.FLAG_SOFT_KEYBOARD != 0
    if (event.key in menuKeys) model.readMenu()
    val menuOpen = skillMenuTakesKeys(model.scope)
    val action: () -> Unit = when (event.key) {
        Key.Enter, Key.NumPadEnter -> when {
            menuOpen && screenKey -> ({ skillKey(SkillMenuKey.Pick) { model.insert("\n") } })
            screenKey -> return false
            menuOpen -> ({ skillKey(SkillMenuKey.Pick) { send(model.scope) } })
            else -> ({ send(model.scope) })
        }
        Key.Tab -> if (menuOpen) ({ skillKey(SkillMenuKey.Pick) }) else return false
        Key.DirectionUp -> if (menuOpen) ({ skillKey(SkillMenuKey.Up) }) else return false
        Key.DirectionDown -> if (menuOpen) ({ skillKey(SkillMenuKey.Down) }) else return false
        Key.Escape -> if (menuOpen) ({ skillKey(SkillMenuKey.Dismiss) }) else return false
        else -> return false
    }
    if (event.type == KeyEventType.KeyDown) action()
    return true
}

/** A copied image is attached; anything else is pasted as text. */
private class PastedImages(private val store: AppStore, private val scope: ComposerScope) : ReceiveContentListener {
    override fun onReceive(transferableContent: TransferableContent): TransferableContent? {
        if (!transferableContent.hasMediaType(MediaType.Image)) return transferableContent
        val images = mutableListOf<ClipData.Item>()
        val rest = transferableContent.consume { item ->
            val image = item.uri != null && item.text == null
            if (image) images += item
            image
        }
        if (images.isEmpty()) return rest
        attaching.launch {
            val files = images.mapNotNull { item -> savePasted(item) }
            withContext(Dispatchers.Main) { store.attach(files, scope) }
        }
        return rest
    }

    private fun savePasted(item: ClipData.Item): File? {
        val uri = item.uri ?: return null
        val resolver = Platform.context.contentResolver
        val type = resolver.getType(uri) ?: "image/png"
        val extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: "png"
        val bytes = runCatching { resolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull() ?: return null
        return ImageFiles.saveForAttaching(bytes, extension)
    }

    companion object {
        val attaching = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    }
}

/** Gives the demo driver the composer's keyboard and typing while the composer is shown. */
@Composable
fun ComposerDemoHooks(model: ComposerTextModel, focusRequester: FocusRequester) {
    DisposableEffect(model) {
        app.motile.DemoHooks.focusComposer = { runCatching { focusRequester.requestFocus() } }
        app.motile.DemoHooks.typeInComposer = { model.insert(it) }
        onDispose {
            app.motile.DemoHooks.focusComposer = null
            app.motile.DemoHooks.typeInComposer = null
        }
    }
}
