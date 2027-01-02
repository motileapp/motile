package app.motile.settings

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.Composable
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Server
import app.motile.layout.KeyboardFocus
import app.motile.layout.keyboard
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.iconSize
import app.motile.theme.IconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.Surface
import app.motile.theme.Opacity
import app.motile.theme.opacity
import app.motile.ui.ActionButton
import app.motile.ui.ActionMenu
import app.motile.ui.ButtonVariant
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.LocalEnabled
import app.motile.ui.Spinner
import app.motile.ui.Switch
import app.motile.ui.Text
import app.motile.ui.Chip
import app.motile.ui.standingPastLine
import app.motile.ui.TextArea
import app.motile.ui.pressable
import app.motile.ui.GatewayMark
import app.motile.ui.proxied
import app.motile.ui.fadesHiddenEdges
import app.motile.ui.TimeField
import app.motile.ui.fieldInset
import java.time.LocalTime

/** The text of a row, as iOS's body. */
internal val ROW_TEXT = TextSize.Md
/** The text under a row's title, and of the headers and footers, as iOS's footnote. */
internal val NOTE_TEXT = TextSize.Xs
private val rowPadding = 16.dp
/** The room around what a page lists. */
internal val listPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 40.dp)

/** A row's least height, and its room above and below what it holds. */
internal const val ROW_HEIGHT = 38f
internal val rowInset = 6.dp

/** Between two rows of a group: Android draws each row as a tile of its own, with no line between them. */
internal val tileGap = 2.dp

/** A row's tile: the group's outer corners round more than the corners between its rows, as Android's settings do. */
internal fun tileShape(first: Boolean, last: Boolean): RoundedCornerShape {
    val top = if (first) Radius.xxl else Radius.xs
    val bottom = if (last) Radius.xxl else Radius.xs
    return RoundedCornerShape(topStart = top, topEnd = top, bottomStart = bottom, bottomEnd = bottom)
}

/** The colour of a row's title, which the settings' search lights; its other words keep theirs. */
private val LocalRowTitle = compositionLocalOf<Color?> { null }

/** A group's rows, each a tile of its own on the card's colour, their titles in the colour `title` gives its index. */
@Composable
fun SettingsTiles(rows: List<@Composable () -> Unit>, place: (Int) -> Modifier = { Modifier }, title: @Composable (Int) -> Color? = { null }) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(tileGap)) {
        rows.forEachIndexed { index, row -> RowTile(first = index == 0, last = index == rows.lastIndex, place(index), title = title(index), content = row) }
    }
}

/** One row's tile, the `first` or the `last` of its group. */
@Composable
private fun RowTile(first: Boolean, last: Boolean, modifier: Modifier = Modifier, title: Color? = null, content: @Composable () -> Unit) {
    val shape = tileShape(first, last)
    Column(modifier.fillMaxWidth().clip(shape).background(Surface.Card.color, shape)) {
        CompositionLocalProvider(
            LocalSurface provides Surface.Card, LocalRow provides null, LocalForeground provides LocalPalette.current.foreground, LocalRowTitle provides title,
        ) { content() }
    }
}

/** The same rows in a lazy list, for a group that can have hundreds: only those on screen are built. `key` names each, alike for no other of the list. */
fun <T> LazyListScope.settingsTiles(rows: List<T>, key: (T) -> Any, row: @Composable (T) -> Unit) {
    itemsIndexed(rows, key = { _, item -> key(item) }, contentType = { _, _ -> "tile" }) { index, item ->
        val first = index == 0
        RowTile(first, last = index == rows.lastIndex, Modifier.animateItem().padding(top = if (first) 0.dp else tileGap)) { row(item) }
    }
}

/** One of the system's inset groups: a header over a card of rows and a footer under it. Its `id`, or a row's, is what a search scrolls to. */
class SettingsGroup(
    val id: String?,
    val header: (@Composable () -> Unit)?,
    val footer: String?,
    /** A footer of its own, drawn in the footer's place. */
    val footerContent: (@Composable () -> Unit)?,
    /** What went wrong, said in the footer's place in the destructive colour. */
    val failure: String?,
    val rows: List<@Composable () -> Unit>,
    /** The ids of its rows that a search finds on their own, as `rows` are ordered. */
    val rowIDs: List<String?>,
    /** Its rows lie on the page, not on a card, like a project's name under its icon. */
    val bare: Boolean,
)

/** Builds a page's groups, as SwiftUI's sections in a list. */
class SettingsGroups {
    internal val groups = mutableListOf<SettingsGroup>()

    fun group(
        id: String? = null,
        header: String? = null,
        footer: String? = null,
        failure: String? = null,
        headerContent: (@Composable () -> Unit)? = null,
        footerContent: (@Composable () -> Unit)? = null,
        bare: Boolean = false,
        rows: SettingsRows.() -> Unit,
    ) {
        val built = SettingsRows().apply(rows)
        if (built.rows.isEmpty() && footer == null && footerContent == null && failure == null) return
        val shownHeader = headerContent ?: header?.let { title -> @Composable { GroupHeader(title) } }
        groups += SettingsGroup(id, shownHeader, footer, footerContent, failure, built.rows, built.ids, bare)
    }

    /** Said on a page with nothing to set yet. */
    fun note(text: String) = group { row { RowText(text, color = LocalPalette.current.mutedForeground) } }
}

class SettingsRows {
    internal val rows = mutableListOf<@Composable () -> Unit>()
    internal val ids = mutableListOf<String?>()

    /** A row; one with an `id` is found by a search on its own, and lit alone. */
    fun row(id: String? = null, content: @Composable () -> Unit) {
        rows += content
        ids += id
    }
}

/**
 * The settings' list: the system's inset groups, `spacing` apart, drawn on the theme's colours. It
 * scrolls to the group `target` names, then calls `reached`, and lights what the settings' search
 * opened. One that `fits` is only as tall as its groups, as a sheet that fits them needs. One that
 * `fadesEdges` fades out where more is hidden, as one over a bottom button does.
 */
@Composable
fun SettingsList(
    modifier: Modifier = Modifier,
    target: String? = null,
    reached: () -> Unit = {},
    state: LazyListState = rememberLazyListState(),
    spacing: Dp = 20.dp,
    fits: Boolean = false,
    fadesEdges: Boolean = false,
    build: SettingsGroups.() -> Unit,
) {
    val groups = SettingsGroups().apply(build).groups
    val lit = LocalStore.current.settingsLight.id
    val targetRow = remember { BringIntoViewRequester() }
    LaunchedEffect(target) {
        val index = groups.indexOfFirst { it.names(target) }.takeIf { target != null && it >= 0 } ?: return@LaunchedEffect
        state.animateScrollToItem(index)
        val item = state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == index }
        if (item != null) {
            val centred = (state.layoutInfo.viewportStartOffset + state.layoutInfo.viewportEndOffset - item.size) / 2f
            state.animateScrollBy(item.offset - centred)
            if (target in groups[index].rowIDs) targetRow.bringIntoView()
        }
        reached()
    }
    LazyColumn(
        (if (fits) modifier.fillMaxWidth() else modifier.fillMaxSize()).then(if (fadesEdges) Modifier.fadesHiddenEdges(state) else Modifier),
        state = state,
        contentPadding = listPadding,
    ) {
        items(groups.size, key = { groups[it].id ?: "#$it" }) { index ->
            Group(groups[index], lit, target, targetRow, if (index == 0) 0.dp else spacing)
        }
    }
}

private fun SettingsGroup.names(target: String?): Boolean = target != null && (id == target || target in rowIDs)

/** Whether `lit` names this group, whose title lights then, not one of its rows. */
private fun SettingsGroup.titleLit(lit: String?): Boolean = lit != null && id == lit && lit !in rowIDs && header != null

/** Whether the title of row `index` lights for `lit`: the row it names, or the first of a group it names that has no title. */
private fun SettingsGroup.rowLit(index: Int, lit: String?): Boolean {
    if (lit == null) return false
    if (lit in rowIDs) return rowIDs[index] == lit
    return id == lit && header == null && index == 0
}

/** The find colour while `lit`, fading back to `color` once it goes out. */
@Composable
private fun foundColor(lit: Boolean, color: Color): Color {
    val light by animateColorAsState(if (lit) LocalPalette.current.findCurrent else color, tween(if (lit) 0 else 800), label = "found")
    return light
}

@Composable
private fun Group(group: SettingsGroup, lit: String?, target: String?, targetRow: BringIntoViewRequester, spacing: Dp) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth().padding(top = spacing)) {
        group.header?.let {
            Box(Modifier.padding(start = rowPadding, end = rowPadding, bottom = 7.dp)) {
                CompositionLocalProvider(LocalForeground provides foundColor(group.titleLit(lit), palette.mutedForeground)) { it() }
            }
        }
        if (group.bare) {
            Column(Modifier.fillMaxWidth()) { group.rows.forEach { it() } }
        } else if (group.rows.isNotEmpty()) {
            val place = { index: Int -> if (target != null && group.rowIDs[index] == target) Modifier.bringIntoViewRequester(targetRow) else Modifier }
            SettingsTiles(group.rows, place) { index -> foundColor(group.rowLit(index, lit), palette.foreground) }
        }
        val footerContent = group.footerContent
        if (group.failure == null && footerContent != null) {
            Box(Modifier.padding(start = rowPadding, end = rowPadding, top = 7.dp)) { footerContent() }
            return@Column
        }
        (group.failure ?: group.footer)?.let {
            val color = if (group.failure == null) palette.mutedForeground else palette.destructive
            Text(it, Modifier.padding(start = rowPadding, end = rowPadding, top = 7.dp), size = NOTE_TEXT, color = color)
        }
    }
}

@Composable
private fun GroupHeader(title: String) {
    Text(title, size = NOTE_TEXT, weight = FontWeight.Medium, color = LocalForeground.current, maxLines = 1)
}

/** A row's frame: as tall as a finger needs, with the room the system's rows have at their sides. */
@Composable
fun SettingsRow(modifier: Modifier = Modifier, end: Dp = rowPadding, content: @Composable RowScope.() -> Unit) {
    Row(
        modifier.fillMaxWidth().heightIn(min = pressable(ROW_HEIGHT)).padding(start = rowPadding, end = end, top = rowInset, bottom = rowInset),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

/** A row that does something when pressed, lit while it is or `lit`, as by the arrow keys, and under the pointer unless `hovered` says otherwise. */
@Composable
fun SettingsPressRow(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    lit: Boolean = false,
    hovered: Boolean? = null,
    onLongClick: (() -> Unit)? = null,
    content: @Composable RowScope.() -> Unit,
) {
    val usable = enabled && LocalEnabled.current
    HighlightButton(onClick, modifier.fillMaxWidth().opacity(Opacity.Disabled, on = !usable), enabled = enabled, radius = 0.dp, lit = lit, hovered = hovered, onLongClick = onLongClick) {
        SettingsRow(content = content)
    }
}

/** A row that opens a page: its content, then a chevron. */
@Composable
fun SettingsLink(onClick: () -> Unit, enabled: Boolean = true, content: @Composable RowScope.() -> Unit) {
    SettingsPressRow(onClick, enabled = enabled) {
        Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically, content = content)
        Icon(Symbol.ChevronRight, iconSize(text = ROW_TEXT), color = LocalPalette.current.mutedStrongerForeground)
    }
}

/** A button's row: its words alone, in the tint or the destructive colour; a `pending` one with the spinner after them, not pressable. */
@Composable
fun SettingsButton(title: String, destructive: Boolean = false, enabled: Boolean = true, pending: Boolean = false, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val color = if (destructive) palette.destructive else palette.primary
    if (pending) {
        SettingsRow {
            RowText(title, Modifier.weight(1f, fill = false), color = color)
            Spinner(iconSize(text = ROW_TEXT), color = color)
        }
        return
    }
    SettingsPressRow(onClick, enabled = enabled) {
        RowText(title, color = color)
    }
}

/** A button's row in a list: its symbol and its words, in the tint. */
@Composable
fun SettingsActionLabel(title: String, symbol: Symbol) {
    val color = LocalPalette.current.primary
    Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { Icon(symbol, IconSize.Xl, color = color) }
    RowText(title, color = color)
}

/** A row's words. */
@Composable
fun RowText(text: String, modifier: Modifier = Modifier, color: Color = LocalForeground.current, maxLines: Int = Int.MAX_VALUE) {
    Text(text, modifier, size = ROW_TEXT, color = color, maxLines = maxLines)
}

/** A row's title, lit when the settings' search opened the row. */
@Composable
fun RowTitle(text: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    RowText(text, modifier, color = LocalRowTitle.current ?: LocalForeground.current, maxLines = maxLines)
}

/** A row's picture: its symbol, as large as the agents' and projects' icons beside it, before a title and what it is under it. */
object SettingsTile {
    const val size = 30f
    val symbolSize = IconSize.Lg
}

@Composable
fun SettingsTile(symbol: Symbol, color: Color = LocalPalette.current.foreground) {
    Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { Icon(symbol, SettingsTile.symbolSize, color = color) }
}

/** What names something, with what it is under it, in as many lines as `lines`, and its picture before it. */
@Composable
fun RowScope.SettingsItem(
    title: String,
    description: String?,
    truncates: TextOverflow = TextOverflow.Ellipsis,
    lines: Int = 1,
    /** What the title names runs through the gateway, which its symbol after it says. */
    proxied: Boolean = false,
    /** What keeps it from working, in a chip beside the title. */
    warning: String? = null,
    /** What sets it apart, after the title. */
    mark: (@Composable () -> Unit)? = null,
    footer: (@Composable () -> Unit)? = null,
    picture: (@Composable () -> Unit)? = null,
) {
    picture?.invoke()
    Column(Modifier.weight(1f).padding(vertical = 2.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            val color = LocalRowTitle.current ?: LocalPalette.current.foreground
            if (proxied) {
                Text(
                    AnnotatedString(title).proxied(true), Modifier.weight(1f, fill = false), size = ROW_TEXT, color = color, maxLines = 1,
                    inlineContent = GatewayMark.content(color, ROW_TEXT),
                )
            } else {
                RowText(title, Modifier.weight(1f, fill = false), color = color, maxLines = 1)
            }
            mark?.invoke()
            warning?.let { Chip(it, Modifier.standingPastLine(), tone = LocalPalette.current.warning, compact = true) }
        }
        description?.let { Text(it, size = NOTE_TEXT, color = LocalPalette.current.mutedForeground, maxLines = lines, overflow = truncates) }
        footer?.let { Box(Modifier.padding(top = 2.dp)) { it() } }
    }
}

/** A server's row: its icon and its name, with what keeps it from working under it. */
@Composable
fun RowScope.ServerItem(server: Server, description: String? = null) {
    SettingsItem(server.name, description, lines = Int.MAX_VALUE) { SettingsTile(server.icon.symbol) }
}

@Composable
fun ServerToggle(server: Server, isOn: Boolean, description: String? = null, onChange: (Boolean) -> Unit) {
    SettingsRow {
        ServerItem(server, description)
        Switch(isOn, onChange)
    }
}

/** A name with its value after it, as SwiftUI's `LabeledContent`. */
@Composable
fun SettingsLabeled(title: String, value: String, truncates: TextOverflow = TextOverflow.Ellipsis, color: Color? = null) {
    SettingsRow {
        RowTitle(title, maxLines = 1)
        Text(
            value, Modifier.weight(1f), size = ROW_TEXT, color = color ?: LocalPalette.current.mutedForeground, maxLines = 1, overflow = truncates,
            align = androidx.compose.ui.text.style.TextAlign.End,
        )
    }
}

/** A name with something of its own after it, like an update's button. */
@Composable
fun SettingsLabeled(title: String, value: @Composable () -> Unit) {
    SettingsRow {
        RowTitle(title, Modifier.weight(1f), maxLines = 1)
        value()
    }
}

@Composable
fun SettingsToggle(title: String, isOn: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    SettingsRow {
        RowTitle(title, Modifier.weight(1f))
        Switch(isOn, onChange, enabled = enabled)
    }
}

/**
 * A choice, its name before the menu that shows the one chosen, or the `placeholder` without one, as SwiftUI's picker
 * in a list.
 */
@Composable
fun <T> SettingsPicker(
    title: String,
    options: List<Pair<String, T>>,
    selection: T,
    symbol: ((T) -> Symbol)? = null,
    placeholder: String = "",
    picture: (@Composable () -> Unit)? = null,
    onSelect: (T) -> Unit,
) {
    SettingsRow {
        picture?.invoke()
        RowTitle(title, Modifier.weight(1f), maxLines = 2)
        ActionMenu(options.firstOrNull { it.second == selection }?.first ?: placeholder, icon = symbol?.invoke(selection), variant = ButtonVariant.Ghost) {
            for ((label, value) in options) item(label, symbol?.invoke(value), checked = value == selection) { onSelect(value) }
        }
    }
}

/** A time of day, its name before the field that shows it, which is as far from the row's end as from its top and bottom. */
@Composable
fun SettingsTime(title: String, time: LocalTime, onPick: (LocalTime) -> Unit) {
    SettingsRow(end = rowInset) {
        RowTitle(title, Modifier.weight(1f))
        TimeField(time, onPick)
    }
}

/** A line to type in, in a row of its own, whose action key submits its form as `InputField`'s does. */
@Composable
fun SettingsField(
    placeholder: String,
    text: String,
    onTextChange: (String) -> Unit,
    monospaced: Boolean = false,
    secure: Boolean = false,
    keyboardOptions: androidx.compose.foundation.text.KeyboardOptions = plainKeyboard,
    onSubmit: (() -> Unit)? = null,
    ready: Boolean = true,
    last: Boolean = true,
) {
    FieldRow {
        Box(Modifier.weight(1f).height(ControlSize.Large.height)) {
            InputField(
                placeholder, text, onTextChange, variant = InputVariant.Bare, size = ControlSize.Large, monospaced = monospaced, secure = secure,
                keyboardOptions = keyboardOptions, onSubmit = onSubmit, ready = ready, last = last,
            )
        }
    }
}

/** A row that starts with a field, less the field's own inset, so that what is typed starts where a row's title does. */
@Composable
fun FieldRow(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    val inset = (rowPadding - (ControlSize.Large.padding - fieldInset)).coerceAtLeast(0.dp)
    Row(
        modifier.fillMaxWidth().heightIn(min = pressable(ROW_HEIGHT)).padding(start = inset, end = rowPadding, top = rowInset, bottom = rowInset),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

/** Text to write a few lines of, in a row of its own. */
@Composable
fun SettingsTextEditor(placeholder: String, text: String, onTextChange: (String) -> Unit, monospaced: Boolean = false) {
    FieldRow {
        TextArea(
            placeholder, text, onTextChange, Modifier.weight(1f),
            size = ControlSize.Large, monospaced = monospaced, lines = 6, maxLines = 16, bare = true,
        )
    }
}

/** What is typed as it is: no capitals or corrections, as names, folders and scripts need. */
internal val plainKeyboard = androidx.compose.foundation.text.KeyboardOptions(
    capitalization = androidx.compose.ui.text.input.KeyboardCapitalization.None,
    autoCorrectEnabled = false,
)

/** An address, typed as it is. */
internal val urlKeyboard = plainKeyboard.copy(keyboardType = androidx.compose.ui.text.input.KeyboardType.Uri)

/** What a page does with what was typed in it, under the page and above the keyboard. */
@Composable
fun SettingsBottomButton(
    title: String, variant: ButtonVariant = ButtonVariant.Primary, pending: Boolean = false, disabled: Boolean = false, onClick: () -> Unit,
) {
    Box(
        Modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.keyboard.union(WindowInsets.navigationBars).only(WindowInsetsSides.Bottom))
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        ActionButton(
            title, variant = variant, size = ControlSize.Large, round = true, fills = true, pending = pending, disabled = disabled,
            onClick = onClick,
        )
    }
}
