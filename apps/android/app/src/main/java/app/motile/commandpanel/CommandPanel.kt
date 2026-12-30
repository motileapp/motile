package app.motile.commandpanel

import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import app.motile.DemoHooks
import app.motile.LocalCloseSheet
import app.motile.LocalStore
import app.motile.composer.StopMark
import app.motile.core.PanelPage
import app.motile.core.PanelAnswer
import app.motile.core.PanelRanking
import app.motile.core.Time
import app.motile.layout.handlePanelShortcut
import app.motile.theme.IconSize
import app.motile.theme.Opacity
import app.motile.theme.opacity
import app.motile.ui.ActionButton
import app.motile.ui.Disabled
import app.motile.ui.EmptyNote
import app.motile.ui.Spinner
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import app.motile.layout.KeyboardFocus
import app.motile.layout.keyboard
import app.motile.platform.Symbol
import app.motile.sidebar.SnoozeDatePage
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.transcript.ShimmerText
import app.motile.transcript.ticking
import app.motile.ui.GlassButton
import app.motile.ui.GlassGroup
import app.motile.ui.Icon
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.SheetBar
import app.motile.ui.Text
import app.motile.ui.glassButton
import kotlinx.coroutines.flow.drop

/**
 * The panel to start a thread, open one, add a project, choose a project's icon or run a command.
 * Its pages push on a stack of their own, each with a search field at the bottom, picked by a tap;
 * the keyboard only comes by itself where the page is something to type.
 *
 * `inStack` is the panel pushed on another sheet's pages, like the settings': its first page goes
 * back with `onLeave`, which is also what closes it.
 */
@Composable
fun CommandPanel(start: PanelPage, inStack: Boolean = false, onLeave: (() -> Unit)? = null) {
    val store = LocalStore.current
    val closeSheet = LocalCloseSheet.current
    val scope = rememberCoroutineScope()
    val state = remember { PanelState(start, store, scope, inStack) }
    state.leave = onLeave ?: closeSheet
    val page = state.page
    val field = remember { FocusRequester() }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // A keyboard with keys goes on steering what is found from the field.
    val keepsKeys = LocalConfiguration.current.keyboard == Configuration.KEYBOARD_QWERTY
    state.dismissKeyboard = {
        if (!keepsKeys) focus.clearFocus()
        keyboard?.hide()
    }

    LaunchedEffect(start) {
        if (!inStack && start != state.page) state.restart(start)
    }
    LaunchedEffect(Unit) {
        if (inStack) store.readGitHubOfServers()
        if (state.lists(state.page) || state.ranks(state.page) || state.page is PanelPage.Ask) state.arrive()
    }
    DisposableEffect(state) {
        val ranked: (PanelRanking) -> Unit = state::ranked
        val answered: (PanelAnswer) -> Unit = state::answered
        store.panelRanked = ranked
        store.panelAnswered = answered
        onDispose {
            state.stopAsking()
            if (store.panelRanked === ranked) store.panelRanked = null
            if (store.panelAnswered === answered) store.panelAnswered = null
        }
    }
    LaunchedEffect(Unit) { snapshotFlow { store.github }.drop(1).collect { state.followGitHub() } }
    LaunchedEffect(Unit) { snapshotFlow { store.projectsAdded }.drop(1).collect { state.close() } }
    LaunchedEffect(page) {
        withFrameNanos {}
        if (page is PanelPage.Ask && !page.takesKeyboard) return@LaunchedEffect state.dismissKeyboard()
        if (!page.takesKeyboard || !state.canType(page)) return@LaunchedEffect focus.clearFocus()
        field.requestFocus()
        keyboard?.show()
    }
    DisposableEffect(Unit) {
        val previous = DemoHooks.search
        val typing: (String) -> Unit = { text ->
            field.requestFocus()
            if (text.isNotEmpty()) state.type(state.query + text)
        }
        DemoHooks.search = typing
        onDispose {
            if (DemoHooks.search === typing) DemoHooks.search = previous
            KeyboardFocus.editable = false
        }
    }
    BackHandler(enabled = state.pages.size > 1 || inStack) {
        if (state.pages.size > 1) state.back() else state.leave()
    }

    Column(
        Modifier
            .fillMaxSize()
            .onPreviewKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                if (!inStack && store.handlePanelShortcut(event)) return@onPreviewKeyEvent true
                val number = digits.indexOf(event.key) + 1
                if (number > 0 && (event.isCtrlPressed || event.isMetaPressed)) {
                    state.runNumber(number)
                    return@onPreviewKeyEvent true
                }
                when (event.key) {
                    Key.DirectionDown -> state.steer(1)
                    Key.DirectionUp -> state.steer(-1)
                    Key.Tab -> return@onPreviewKeyEvent state.complete()
                    Key.Escape -> if (state.asking) state.stopAsking() else return@onPreviewKeyEvent false
                    Key.Backspace -> if (state.query.isEmpty() && state.pages.size > 1) state.back() else return@onPreviewKeyEvent false
                    else -> return@onPreviewKeyEvent false
                }
                true
            }
            .onKeyEvent { event ->
                if (event.key != Key.Escape || event.type != KeyEventType.KeyDown) return@onKeyEvent false
                if (state.pages.size > 1) state.back() else state.close()
                true
            },
    ) {
        SheetBar(
            state.title(page),
            back = when {
                inStack -> ({ if (state.pages.size > 1) state.back() else state.leave() })
                state.pages.size > 1 -> ({ state.back() })
                else -> null
            },
            trailing = page.githubID?.let { id ->
                {
                    GlassButton(Symbol.RotateCw, "Refresh", onClick = { store.loadRepos(id, fresh = true) }, bare = true, pending = id in store.listingRepos)
                }
            },
        )
        AnimatedContent(
            targetState = page,
            modifier = Modifier.fillMaxWidth().weight(1f),
            transitionSpec = {
                val side = if (state.forward) 1 else -1
                (slideInHorizontally { it * side } + fadeIn()) togetherWith (slideOutHorizontally { -it * side / 3 } + fadeOut())
            },
            label = "page",
        ) { shown ->
            if (shown is PanelPage.SnoozeDate) SnoozeDatePage(shown.snooze) else Results(state, shown, onDrag = {
                focus.clearFocus()
                keyboard?.hide()
            })
        }
        state.contentStatus?.let { ContentStatusLine(it) }
        if (page !is PanelPage.SnoozeDate) SearchField(state, field)
    }
}

private val digits = listOf(Key.One, Key.Two, Key.Three, Key.Four, Key.Five, Key.Six, Key.Seven, Key.Eight, Key.Nine)

/** How many lines the search through the files' contents found, that it goes on, or that its expression can't be read. */
@Composable
private fun ContentStatusLine(status: ContentStatus) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().height(noticeHeight).padding(horizontal = 24.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        when (status) {
            ContentStatus.Searching -> {
                Spinner(IconSize.Sm, color = palette.mutedStrongerForeground)
                Text("Searching", size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
            }
            ContentStatus.InvalidRegex -> Text("Invalid regular expression", size = TextSize.Xs, color = palette.destructive, maxLines = 1)
            is ContentStatus.Counted -> Text(status.text, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
        }
    }
}

/** The search field, at the bottom of the sheet as on iOS, over the keyboard while it is up. */
@Composable
private fun SearchField(state: PanelState, field: FocusRequester) {
    val page = state.page
    GlassGroup(
        8.dp,
        Modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.keyboard.union(WindowInsets.navigationBars))
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Row(
            Modifier
                .weight(1f)
                .height(GlassButton.side)
                .glassButton(CircleShape)
                .padding(start = 8.dp, end = if (page == PanelPage.Contents) 6.dp else 0.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Disabled(!state.canType(page)) { Field(state, field, Modifier.weight(1f).fillMaxHeight()) }
            if (page == PanelPage.Contents) ContentToggles(state)
        }
        AskButton(state)
    }
}

/** Asks AI what is typed, sends the question or stops the one that runs. */
@Composable
private fun AskButton(state: PanelState) {
    when {
        state.ranks(state.page) -> GlassButton(Symbol.Sparkles, "Ask AI", onClick = state::openAsk)
        state.page !is PanelPage.Ask -> Unit
        state.asking && state.typed.isEmpty() -> GlassButton("Stop", onClick = state::stopAsking) { StopMark() }
        else -> {
            val asks = state.typed.isNotEmpty()
            GlassButton("Ask", onClick = { state.ask(state.typed) }, enabled = asks, primary = asks) {
                Icon(Symbol.ArrowUp, IconSize.Lg, Modifier.opacity(Opacity.Disabled, on = !asks))
            }
        }
    }
}

/** Match case, whole word and regular expression, each on while it is lit. */
@Composable
private fun ContentToggles(state: PanelState) {
    val options = state.options
    Disabled(!state.canType(PanelPage.Contents)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            ActionButton(icon = Symbol.CaseSensitive, help = "Match case", selected = options.caseSensitive) {
                state.changeOptions(options.copy(caseSensitive = !options.caseSensitive))
            }
            ActionButton(icon = Symbol.WholeWord, help = "Match whole word", selected = options.wholeWord) {
                state.changeOptions(options.copy(wholeWord = !options.wholeWord))
            }
            ActionButton(icon = Symbol.Regex, help = "Use regular expression", selected = options.regex) {
                state.changeOptions(options.copy(regex = !options.regex))
            }
        }
    }
}

@Composable
private fun Field(state: PanelState, field: FocusRequester, modifier: Modifier) {
    val page = state.page
    val asks = page is PanelPage.Ask
    InputField(
        state.prompt(page),
        state.query,
        state::type,
        modifier,
        icon = if (asks) Symbol.Sparkles else Symbol.Search,
        iconColor = if (asks) LocalPalette.current.mutedForeground else null,
        variant = InputVariant.Capsule,
        size = ControlSize.Large,
        clearable = true,
        focusRequester = field,
        keyboardOptions = KeyboardOptions(
            capitalization = if (asks) KeyboardCapitalization.Sentences else KeyboardCapitalization.None,
            autoCorrectEnabled = asks,
            imeAction = if (asks) ImeAction.Send else if (page.isTyped) ImeAction.Go else ImeAction.Search,
        ),
        onSubmit = state::submit,
    )
}

private val noticeHeight = 36.dp

/** The question asked last and how it went, on a line over what was found for it. */
@Composable
private fun Question(shown: ShownPage, asked: String) {
    val how = when {
        shown.asking -> "Answering"
        shown.answer?.phase == PanelAnswer.Phase.Failed -> "Couldn't answer"
        else -> "Answered"
    }
    val palette = LocalPalette.current
    Text(
        buildAnnotatedString {
            withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append("$how: ") }
            append(asked)
        },
        Modifier.padding(horizontal = PanelRow.sideMargin + 10.dp).padding(top = 14.dp, bottom = 6.dp),
        size = TextSize.Sm,
        color = palette.mutedForeground,
        maxLines = 1,
    )
}

/**
 * How long the answer takes, or why there is none. It is where and as large
 * as the title of the first section, which takes its place without moving anything.
 */
@Composable
private fun Progress(shown: ShownPage, askedAt: Double) {
    val palette = LocalPalette.current
    val answer = shown.answer
    val line = Modifier.padding(horizontal = PanelRow.sideMargin + 10.dp).padding(top = 10.dp)
    if (shown.waitsForRows) {
        val words = "Thinking for ${Time.elapsed(askedAt, ticking(true))}"
        return ShimmerText(AnnotatedString(words), Theme.uiDigits(TextSize.Xs, FontWeight.Medium), palette.mutedStrongerForeground, palette.emphasizedForeground, true, line.padding(bottom = 4.dp))
    }
    if (answer?.phase != PanelAnswer.Phase.Failed) return
    Text(answer.note ?: "That didn't work.", line, size = TextSize.Xs, weight = FontWeight.Medium, color = palette.destructive)
}

@Composable
private fun Results(state: PanelState, page: PanelPage, onDrag: () -> Unit) {
    val palette = LocalPalette.current
    val shown = state.shown(page)
    val sections = shown.sections
    val items = sections.flatMap { it.items }
    val refused = state.notice(page)
    val list = rememberLazyListState()
    LaunchedEffect(list) {
        list.interactionSource.interactions.collect { if (it is DragInteraction.Start) onDrag() }
    }
    val asks = page is PanelPage.Ask
    val answer = shown.answer.takeIf { asks }
    LaunchedEffect(state.asked) { if (asks) list.scrollToItem(0) }
    LaunchedEffect(state.highlighted) {
        val position = (listPosition(sections, state.highlighted) ?: return@LaunchedEffect) + if (asks) 1 else 0
        val visible = list.layoutInfo.visibleItemsInfo
        val inSight = visible.any { it.index == position && it.offset >= 0 && it.offset + it.size <= list.layoutInfo.viewportEndOffset }
        if (!inSight) list.animateScrollToItem(position)
    }
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = 32.dp)) {
        val empty = state.emptyText(page)
        if (items.isEmpty() && empty != null) {
            item("empty") {
                EmptyNote(empty)
            }
        }
        if (asks) {
            // Never without a height, or the list starts under it and stays there as it fills.
            item("question") {
                Column(Modifier.fillMaxWidth().heightIn(min = 1.dp)) {
                    shown.asked?.let { asked ->
                        Question(shown, asked)
                        Progress(shown, state.askedAt)
                    }
                }
            }
        }
        for (section in sections) {
            item("section-${section.title}") {
                if (section.title.isEmpty()) return@item Spacer(Modifier.height(PanelRow.sideMargin))
                Text(
                    section.title,
                    Modifier.padding(start = PanelRow.sideMargin + 10.dp, end = PanelRow.sideMargin + 10.dp, top = 10.dp, bottom = 4.dp),
                    size = TextSize.Xs,
                    weight = FontWeight.Medium,
                    color = palette.mutedStrongerForeground,
                )
            }
            items(section.items, key = { "${section.title}/${it.key}" }) { item ->
                PanelRow(item, lit = state.steered && item.selectable && item.index == state.highlighted) { state.run(item) }
            }
        }
        val note = answer?.takeIf { it.phase == PanelAnswer.Phase.Done }?.note
        if (note != null) {
            item("note") {
                Text(note, Modifier.padding(horizontal = PanelRow.sideMargin + 10.dp).padding(top = 10.dp), size = TextSize.Xs, color = palette.mutedForeground)
            }
        }
        if (refused != null) {
            item("notice") {
                Box(Modifier.fillMaxWidth().height(noticeHeight).padding(horizontal = PanelRow.sideMargin + 10.dp), contentAlignment = Alignment.CenterStart) {
                    Text(refused, size = TextSize.Xs, color = palette.destructive, maxLines = 2)
                }
            }
        }
    }
}

/** Where the selectable item at `index` is in the list, past the section titles. */
private fun listPosition(sections: List<PanelSection>, index: Int): Int? {
    var position = 0
    for (section in sections) {
        position += 1
        for (item in section.items) {
            if (item.index == index && item.selectable) return position
            position += 1
        }
    }
    return null
}
