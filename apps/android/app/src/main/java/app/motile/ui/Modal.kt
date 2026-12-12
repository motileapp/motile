package app.motile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.font.FontWeight
import app.motile.theme.Palette
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.motile.core.EngagedWindow
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.scrim
import app.motile.theme.shadow
import kotlinx.coroutines.launch

/** Closes the modal a view lies in. */
class CloseModal(private val action: () -> Unit) {
    operator fun invoke() = action()
}

val LocalCloseModal = staticCompositionLocalOf { CloseModal {} }

/** Whether the sheet a view lies in is kept from being swiped, tapped or backed away. */
private val LocalModalHeld = staticCompositionLocalOf<MutableState<Boolean>?> { null }

/** Keeps the sheet the view lies in open while `held`, as iOS's `interactiveDismissDisabled`. */
@Composable
fun HoldsModal(held: Boolean) {
    val hold = LocalModalHeld.current ?: return
    SideEffect { hold.value = held }
    DisposableEffect(hold) { onDispose { hold.value = false } }
}

/**
 * What `Asking` puts to the user: a title, what it means, and the answers besides the one that lets
 * it go. The last answer is the one Enter picks.
 */
data class Confirmation(
    val title: String,
    val message: String = "",
    val answers: List<Answer> = emptyList(),
    /** What the button that lets it go says. */
    val dismissal: String = "Cancel",
    /** Words the user types before the last answer can be picked, for what can't be undone and would cost too much to do by mistake. */
    val typed: String? = null,
) {
    /** Whether `text` is the words to type, as they were meant, whatever their case and the spaces around them. */
    fun matches(text: String): Boolean = typed == null || text.trim().equals(typed, ignoreCase = true)
}

data class Answer(val title: String, val variant: ButtonVariant = ButtonVariant.Primary, val action: () -> Unit)

/** Shows the content while `item` is set, as a sheet from the bottom on the background. The content closes it with `LocalCloseModal`. */
@Composable
fun <T : Any> Modal(item: T?, onDismiss: () -> Unit, content: @Composable (T) -> Unit) {
    if (item == null) return
    Sheet(onDismiss) { content(item) }
}

@Composable
fun Modal(shown: Boolean, onDismiss: () -> Unit, content: @Composable () -> Unit) {
    if (!shown) return
    Sheet(onDismiss, content)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Sheet(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val held = remember { mutableStateOf(false) }
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { it != SheetValue.Hidden || !held.value })
    val scope = rememberCoroutineScope()
    val close = CloseModal { scope.launch { state.hide() }.invokeOnCompletion { onDismiss() } }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = state,
        shape = RoundedCornerShape(topStart = Radius.xxl, topEnd = Radius.xxl),
        containerColor = palette.background,
        contentColor = palette.foreground,
        scrimColor = palette.scrim,
        tonalElevation = 0.dp,
        dragHandle = { Grabber() },
    ) {
        CompositionLocalProvider(LocalModalHeld provides held) { EngagedWindow { SheetKeyboardTap { SheetSurface(close, content) } } }
    }
}

/** The bar across a sheet's top that says it can be pulled down. */
@Composable
private fun Grabber() {
    Box(Modifier.padding(vertical = 8.dp).size(width = 36.dp, height = 5.dp).background(LocalPalette.current.mutedStrongestForeground, CircleShape))
}

/** A sheet's content: on the background, with what lies on it filled from there, and closed by `LocalCloseModal`. */
@Composable
fun SheetSurface(close: CloseModal, content: @Composable () -> Unit) {
    CompositionLocalProvider(
        LocalSurface provides Surface.Background,
        LocalRow provides null,
        LocalForeground provides LocalPalette.current.foreground,
        LocalCloseModal provides close,
        content = content,
    )
}

/**
 * Asks before something happens, while `item` is set: a card over the window with the answers under what it asks, or, when it has
 * words to type, a sheet from the bottom with a field for them, which the last answer waits for.
 */
@Composable
fun <T : Any> Asking(item: T?, onDismiss: () -> Unit, confirmation: (T) -> Confirmation) {
    if (item == null) return
    val asked = confirmation(item)
    if (asked.typed != null) {
        Modal(asked, onDismiss) { TypedConfirmationSheet(it, it.typed ?: return@Modal) }
    } else {
        ConfirmationDialog(asked, onDismiss)
    }
}

/** What asks for the words to type: the words in the destructive colour, bold, between muted quotes and words, as one text that wraps as one. */
private fun typingPrompt(typed: String, palette: Palette): AnnotatedString = buildAnnotatedString {
    append("Type “")
    withStyle(SpanStyle(color = palette.destructive, fontWeight = FontWeight.SemiBold)) { append(typed) }
    append("” to confirm.")
}

/** A confirmation that waits for the words to be typed, as a short sheet above the keyboard: it closes, then does what was picked. */
@Composable
private fun TypedConfirmationSheet(confirmation: Confirmation, typed: String) {
    val palette = LocalPalette.current
    val close = LocalCloseModal.current
    val last = confirmation.answers.lastOrNull()
    var text by remember(typed) { mutableStateOf("") }
    val matches = confirmation.matches(text)
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    val answer = { chosen: Answer ->
        close()
        chosen.action()
    }
    Column(Modifier.fillMaxWidth().navigationBarsPadding().imePadding()) {
        SheetBar(confirmation.title)
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 20.dp)) {
            if (confirmation.message.isNotEmpty()) Text(confirmation.message, size = TextSize.Sm, color = palette.mutedForeground)
            Text(typingPrompt(typed, palette), Modifier.padding(top = 12.dp), size = TextSize.Sm, color = palette.mutedForeground)
            InputField(
                typed, text, { text = it }, Modifier.fillMaxWidth().padding(top = 10.dp), size = ControlSize.Large, focusRequester = focus,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                onSubmit = { last?.let(answer) }, ready = matches,
            )
            Row(Modifier.fillMaxWidth().padding(top = 14.dp), horizontalArrangement = Arrangement.End) {
                ActionButton(confirmation.dismissal, variant = ButtonVariant.Ghost, size = ControlSize.Large) { close() }
                for (each in confirmation.answers) {
                    ActionButton(
                        each.title, variant = each.variant, size = ControlSize.Large, margin = beside(start = 8.dp), disabled = each === last && !matches,
                    ) { answer(each) }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ConfirmationDialog(confirmation: Confirmation, onDismiss: () -> Unit) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.xl)
    val last = confirmation.answers.lastOrNull()
    val answer = { chosen: Answer ->
        onDismiss()
        chosen.action()
    }
    Dialog(onDismissRequest = onDismiss) {
        SheetSurface(CloseModal(onDismiss)) {
            Column(
                Modifier
                    .widthIn(max = 420.dp)
                    .shadow(ShadowSize.Xl, shape, Opacity.ShadowStrongest)
                    .background(palette.background, shape)
                    .border(1.dp, palette.border, shape)
                    .onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown || event.key != Key.Enter || last == null) return@onPreviewKeyEvent false
                        answer(last)
                        true
                    }
                    .padding(20.dp),
            ) {
                Text(confirmation.title, size = TextSize.Lg, weight = FontWeight.SemiBold)
                if (confirmation.message.isNotEmpty()) {
                    Text(confirmation.message, Modifier.padding(top = 6.dp), size = TextSize.Sm, color = palette.mutedForeground)
                }
                val gap = 8.dp
                val margin = PaddingValues(start = gap, bottom = gap)
                FlowRow(Modifier.fillMaxWidth().padding(top = 22.dp).reaching(start = gap, bottom = gap), horizontalArrangement = Arrangement.End) {
                    val dismissal = if (confirmation.answers.isEmpty()) ButtonVariant.Primary else ButtonVariant.Ghost
                    ActionButton(confirmation.dismissal, variant = dismissal, size = ControlSize.Large, margin = margin, onClick = onDismiss)
                    for (each in confirmation.answers) {
                        ActionButton(each.title, variant = each.variant, size = ControlSize.Large, margin = margin) { answer(each) }
                    }
                }
            }
        }
    }
}
