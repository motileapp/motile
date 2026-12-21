package app.motile.thread

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.closeFind
import app.motile.core.setFindQuery
import app.motile.core.shortcutHelp
import app.motile.core.stepFind
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.transcript.TranscriptView
import app.motile.ui.ActionButton
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.onEscape

object FindBar {
    private val radius = Radius.lg
    /** Its last button's corner runs along the bar's. */
    internal val margin = radius - ControlSize.Regular.radius
    internal val shape = RoundedCornerShape(radius)
    /** The room above the bar, and between it and the toast under it. */
    val gap = 6.dp
    /** How much lower the cards rest than right under the top bar, clear of the rows' fade under it, so that it does nothing to them until they go under it. */
    val clearOfTopBar = TranscriptView.topFade - gap
    /** What the bar covers of the top of the transcript, with a little room under it. */
    val cover = gap + clearOfTopBar + ControlSize.Regular.height + margin * 2 + 8.dp
}

/** Finding in the open thread, as a browser finds in a page: a card over the top of the thread, over the toast. */
@Composable
fun FindBar(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val find = store.find
    FindCard(
        "Search in thread", find.query, { store.setFindQuery(it) },
        label = find.label, count = find.count, searching = !find.ready, focusRequests = find.focusRequests,
        step = { store.stepFind(back = it) }, close = { store.closeFind() }, modifier = modifier,
    )
}

/**
 * The card finding shows, as a browser's: the field, how many matches there are and which one is
 * current, and the buttons that go to the one before and the next and close it. Enter goes to the
 * next match, with Shift the one before; Esc closes it.
 */
@Composable
fun FindCard(
    placeholder: String,
    query: String,
    onQuery: (String) -> Unit,
    label: String,
    count: Int,
    /** Asks the field to take the keys and select what it has, each time it goes up. */
    focusRequests: Int,
    step: (back: Boolean) -> Unit,
    close: () -> Unit,
    modifier: Modifier = Modifier,
    onFocus: (Boolean) -> Unit = {},
    /** Whether the search goes on through what isn't on this device, as a long thread's older turns. */
    searching: Boolean = false,
) {
    val store = LocalStore.current
    val palette = Theme.colors
    val size = ControlSize.Regular
    val focus = remember { FocusRequester() }
    // A card that has just come in takes the keys once it is placed.
    LaunchedEffect(focusRequests) {
        withFrameNanos {}
        runCatching { focus.requestFocus() }
    }
    CompositionLocalProvider(LocalSurface provides Surface.Popover, LocalRow provides null, LocalForeground provides palette.foreground) {
        Row(
            modifier
                .fillMaxWidth()
                .background(palette.popover, FindBar.shape)
                .border(1.dp, palette.borderPopover, FindBar.shape)
                .padding(FindBar.margin)
                .height(size.height),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) {
                InputField(
                    placeholder, query, onQuery,
                    Modifier
                        .onEscape(close)
                        .onPreviewKeyEvent { event ->
                            if (event.key != Key.Enter && event.key != Key.NumPadEnter) return@onPreviewKeyEvent false
                            if (event.type == KeyEventType.KeyDown) step(event.isShiftPressed)
                            true
                        },
                    icon = Symbol.Search,
                    variant = InputVariant.Bare,
                    focusRequester = focus,
                    onFocusChange = onFocus,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    onSubmit = { step(false) },
                    selectAllRequests = focusRequests,
                )
            }
            if (searching && label.isNotEmpty()) Spinner(size.symbol, Modifier.padding(start = size.gap))
            if (label.isNotEmpty()) {
                Text(
                    label, Modifier.padding(horizontal = size.gap), size = size.textSize,
                    color = if (count == 0) palette.mutedStrongerForeground else palette.mutedForeground, maxLines = 1,
                )
            }
            Box(Modifier.padding(horizontal = size.gap).width(1.dp).height(size.height - FindBar.margin * 2).background(palette.borderPopover))
            ActionButton(icon = Symbol.ChevronUp, help = store.shortcutHelp("Previous match", "find.previous"), disabled = count == 0) { step(true) }
            ActionButton(icon = Symbol.ChevronDown, help = store.shortcutHelp("Next match", "find.next"), disabled = count == 0) { step(false) }
            ActionButton(icon = Symbol.X, help = "Close") { close() }
        }
    }
}
