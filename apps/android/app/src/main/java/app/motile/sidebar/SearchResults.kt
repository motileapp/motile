package app.motile.sidebar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.MessageMatch
import app.motile.core.SearchResult
import app.motile.core.Time
import app.motile.core.searchResults
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.fontSize
import app.motile.theme.iconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.LocalRow
import app.motile.theme.Theme
import app.motile.theme.opacity
import app.motile.ui.HighlightButton
import app.motile.ui.Highlight
import app.motile.ui.Icon
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.KeyCaps
import app.motile.ui.ProjectIcon
import app.motile.ui.PullRequestLabel
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.rowText
import app.motile.ui.BotFace
import app.motile.ui.GroupFaces

/** The field the sidebar searches its threads with. `capsule` leaves out its background and height, for a field that lies on a glass capsule and reaches its trailing end. */
@Composable
fun SearchField(
    text: String,
    onTextChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    capsule: Boolean = false,
    focusRequester: FocusRequester? = null,
    onFocusChange: ((Boolean) -> Unit)? = null,
    onSubmit: (() -> Unit)? = null,
    selectAllRequests: Int = 0,
) {
    InputField(
        "Search", text, onTextChange, modifier,
        icon = Symbol.Search,
        variant = if (capsule) InputVariant.Capsule else InputVariant.Filled,
        size = if (Platform.scale > 1) ControlSize.Large else ControlSize.Regular,
        clearable = true,
        focusRequester = focusRequester,
        onFocusChange = onFocusChange,
        onSubmit = onSubmit,
        selectAllRequests = selectAllRequests,
    )
}

/**
 * The arrow keys of a keyboard move the highlight through what the search found, round from
 * either end. They read what is found as they are pressed.
 */
fun Modifier.steersSearch(store: AppStore, highlighted: Highlight): Modifier = onPreviewKeyEvent { event ->
    if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
    val step = when (event.key) {
        Key.DirectionDown -> 1
        Key.DirectionUp -> -1
        else -> return@onPreviewKeyEvent false
    }
    val count = store.searchResults.size
    if (count == 0) return@onPreviewKeyEvent false
    highlighted.index = (highlighted.index + step + count) % count
    true
}

/** The line under what the search found while the servers still search, or in its place when it found nothing. */
@Composable
fun SearchEmptyLine(size: TextSize) {
    val store = LocalStore.current
    val color = Theme.colors.mutedStrongerForeground
    CompositionLocalProvider(LocalForeground provides color) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (store.messageSearch.searching) {
                Spinner(iconSize(text = size))
                Text("Searching messages", size = size)
            } else {
                Text("No threads found", size = size)
            }
        }
    }
}

/**
 * What the search found, on two lines that are as tall whatever was found: its project's icon, its
 * title and what it is up to, then the message it was found by, or else its project.
 */
@Composable
fun SearchResultRow(
    result: SearchResult,
    /** The arrow keys are on it. */
    highlighted: Boolean,
    modifier: Modifier = Modifier,
    /** The keys that open it, while they are held. */
    jump: String? = null,
    onLongClick: (() -> Unit)? = null,
    open: (SearchResult) -> Unit,
) {
    val store = LocalStore.current
    val palette = Theme.colors
    val project = when (result) {
        is SearchResult.Draft -> store.project(result.listed.draft.projectID)
        is SearchResult.Thread -> store.project(result.thread.projectID)?.seen(result.thread)
        is SearchResult.Bot, is SearchResult.Group -> null
    }
    val title = when (result) {
        is SearchResult.Draft -> result.listed.preview
        is SearchResult.Thread -> result.thread.title
        is SearchResult.Bot -> result.bot.name
        is SearchResult.Group -> result.group.title
    }
    val isDone = result.threadInfo?.isArchived == true
    HighlightButton(onClick = { open(result) }, modifier = modifier, radius = Radius.md, lit = highlighted, inset = rowMargin, opaque = true, onLongClick = onLongClick) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(rowMargin)
                .padding(start = ThreadRow.sidePadding, end = ThreadRow.sidePadding, top = ThreadRow.topPadding, bottom = ThreadRow.bottomPadding),
        ) {
            Row(Modifier.height(scaled(22f).dp), verticalAlignment = Alignment.CenterVertically) {
                val lit = LocalRow.current != null
                when (result) {
                    is SearchResult.Bot -> BotFace(result.bot, iconSize(text = TextSize.Sm))
                    is SearchResult.Group -> GroupFaces(result.group.faces, iconSize(text = TextSize.Sm))
                    else -> ProjectIcon(project, Modifier.opacity(Opacity.Disabled, on = isDone && !lit), size = iconSize(text = TextSize.Sm))
                }
                Text(
                    title, Modifier.weight(1f).padding(start = 6.dp, end = 6.dp), size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1,
                    color = rowText(unlit = if (isDone) palette.mutedStrongerForeground else palette.mutedForeground),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    ResultStatus(result, jump)
                }
            }
            val found = result.found
            val detail = Modifier.fillMaxWidth().height(scaled(18f).dp)
            val bot = (result as? SearchResult.Bot)?.bot
            val group = (result as? SearchResult.Group)?.group
            if (found != null) {
                Text(excerpt(found, bot?.name ?: group?.title, palette), detail, size = TextSize.Xs, maxLines = 1)
            } else if (group != null) {
                Text(group.preview.ifEmpty { group.subtitle }, detail, size = TextSize.Xs, maxLines = 1, color = palette.mutedStrongerForeground)
            } else if (bot != null) {
                Text(bot.preview.ifEmpty { "Bot" }, detail, size = TextSize.Xs, maxLines = 1, color = palette.mutedStrongerForeground)
            } else {
                val place = project?.name ?: result.threadInfo?.let { lastComponent(it.cwd) } ?: "No project"
                Text(place, detail, size = TextSize.Xs, maxLines = 1, color = palette.mutedStrongerForeground)
            }
        }
    }
}

@Composable
private fun ResultStatus(result: SearchResult, jump: String?) {
    val store = LocalStore.current
    val palette = Theme.colors
    when (result) {
        is SearchResult.Draft -> CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
            Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Symbol.File, iconSize(text = TextSize.Xs))
                Text("Draft", size = TextSize.Xs, weight = FontWeight.Medium)
            }
        }
        is SearchResult.Thread -> {
            val thread = result.thread
            val readOnly = store.onRemovedServer(thread)
            if (!readOnly) store.project(thread.projectID)?.seen(thread)?.pullRequest(thread)?.let { PullRequestLabel(it, colored = !thread.isArchived) }
            when {
                jump != null -> CompositionLocalProvider(LocalForeground provides palette.foreground) { KeyCaps(listOf(jump)) }
                readOnly -> ThreadStatus(thread, readOnly = true)
                thread.isArchived && !thread.deleting -> Text(Time.ago(thread.archivedAt ?: thread.updatedAt, AgoClock.now), size = TextSize.Xs, color = palette.mutedStrongerForeground)
                else -> ThreadStatus(thread)
            }
        }
        is SearchResult.Bot -> if (jump != null) CompositionLocalProvider(LocalForeground provides palette.foreground) { KeyCaps(listOf(jump)) } else BotStatus(result.bot)
        is SearchResult.Group -> if (jump != null) CompositionLocalProvider(LocalForeground provides palette.foreground) { KeyCaps(listOf(jump)) } else GroupStatus(result.group)
    }
}

/** Who wrote the message, then the message with what was searched for set off. */
private fun excerpt(found: MessageMatch, by: String?, palette: Palette): AnnotatedString = buildAnnotatedString {
    val size = TextSize.Xs.fontSize
    withStyle(SpanStyle(color = palette.mutedForeground, fontWeight = FontWeight.Medium, fontSize = size)) {
        append(if (found.byUser) "You: " else "${by ?: "Agent"}: ")
    }
    for (part in found.parts) {
        val style = if (part.matched) {
            SpanStyle(color = palette.foreground, fontWeight = FontWeight.SemiBold)
        } else {
            SpanStyle(color = palette.mutedStrongerForeground)
        }
        withStyle(style) { append(part.text) }
    }
}
