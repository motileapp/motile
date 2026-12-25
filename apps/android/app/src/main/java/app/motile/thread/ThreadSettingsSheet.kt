package app.motile.thread

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.focusable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.LocalComposerScope
import app.motile.composer.BranchPicker
import app.motile.core.Access
import app.motile.core.Agent
import app.motile.core.ContextFill
import app.motile.core.AppStore
import app.motile.core.AppStore.AccountChoices
import app.motile.core.ModelContext
import app.motile.core.ModelInfo
import app.motile.core.Preferences
import app.motile.core.Project
import app.motile.core.Server
import app.motile.core.draftServerGroup
import app.motile.core.draftServerGroups
import app.motile.core.labelOf
import app.motile.core.setNewThreadGroup
import app.motile.core.setNewThreadServer
import app.motile.platform.Symbol
import app.motile.layout.KeyboardFocus
import app.motile.layout.handleShortcut
import app.motile.theme.IconSize
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.LocalForeground
import app.motile.theme.Theme
import app.motile.ui.AgentIcon
import app.motile.ui.DimButton
import app.motile.ui.EmptyNote
import app.motile.ui.SheetBar
import app.motile.settings.SettingsSearchField
import app.motile.settings.SettingsTiles
import app.motile.settings.settingsTiles
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.Menu
import app.motile.ui.GatewayMark
import app.motile.ui.Text
import app.motile.ui.pressable
import app.motile.ui.proxied
import app.motile.usage.LimitBar
import app.motile.usage.LimitPills

private val rowText = TextSize.Lg
private val noteText = TextSize.Xs
/** A row's symbol and check, and the lighter chevron that opens what it chooses, as the iOS app's list draws them. */
private val rowSymbol = IconSize.Md
private val rowChevron = IconSize.Sm
private val noteSymbol = iconSize(text = noteText)
private val titleGap = 6.dp
private val rowPadding = 16.dp
private val sectionGap = 20.dp
/** Between two providers' tiles, closer than two sections. */
private val providerGap = 8.dp

/** A page of the model picker other than its first, which goes back to it. */
sealed interface ModelPage {
    data object Reasoning : ModelPage
    data object Access : ModelPage

    /** The models of a group with too many to list in place, by its id. */
    data class Models(val group: String) : ModelPage
}

/**
 * What the Mac has around its composer, as a sheet: the model, the reasoning effort, how much the
 * agent may do without asking, where the thread works and how full its context is.
 */
@Composable
fun ThreadSettingsSheet() {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val settings = remember(store, scope) { ComposerModelSettings(store, scope) }
    var page by remember { mutableStateOf<ModelPage?>(null) }
    val keys = remember { FocusRequester() }
    LaunchedEffect(Unit) { keys.requestFocus() }
    LaunchedEffect(store.modelPickerProviderStep, store.modelPickerJump) {
        if (store.modelPickerProviderStep == null && store.modelPickerJump == null) return@LaunchedEffect
        if (page is ModelPage.Models && store.modelPickerProviderStep == null) return@LaunchedEffect
        page = null
        store.showsBranches = false
    }
    LaunchedEffect(Unit) { if (Preferences.bool("tmpReasoning")) page = ModelPage.Reasoning }
    val branchesOf = store.composerProject(scope)?.takeIf { store.showsBranches }
    BackHandler(enabled = branchesOf != null) { store.showsBranches = false }
    Column(Modifier.fillMaxSize().navigationBarsPadding().onPreviewKeyEvent { store.handleShortcut(it) }.focusRequester(keys).focusable()) {
        if (branchesOf != null) {
            val base = if (store.draftUsesWorktree) store.draftBase else null
            PageBar(if (base == null) "Branch" else "Start From", back = { store.showsBranches = false })
            Box(Modifier.weight(1f)) { BranchPicker(branchesOf, base) }
        } else {
            ModelPicker(
                settings, "Thread Settings", page, { page = it }, Modifier.weight(1f),
                options = {
                    store.composerProject(scope)?.let { project ->
                        when {
                            store.draftProjectCopies.isNotEmpty() -> add { ServerPicker(project) }
                            else -> store.server(project.serverID)?.let { server -> add { Labeled("Server", server.shortName) } }
                        }
                    }
                },
            ) {
                ContextSection(store.composerContextFill(scope))
                store.composerProject(scope)?.let { Workspace(it) }
            }
        }
    }
}

/**
 * The model picker, on what `settings` reads and changes: each account's models, then the reasoning, the context
 * window and the access, which open pages of their own, under a bar with `title` and the way `back` when there is one.
 * `options` adds rows after them, and `sections` whole sections after those.
 */
@Composable
fun ModelPicker(
    settings: ModelSettings,
    title: String,
    page: ModelPage?,
    open: (ModelPage?) -> Unit,
    modifier: Modifier = Modifier,
    back: (() -> Unit)? = null,
    options: MutableList<@Composable () -> Unit>.() -> Unit = {},
    sections: (@Composable ColumnScope.() -> Unit)? = null,
) {
    BackHandler(enabled = page != null) { open(null) }
    Column(modifier) {
        when (page) {
            is ModelPage.Models -> settings.accountChoices.firstOrNull { it.id == page.group }?.let { ModelGroupPage(settings, it) { open(null) } }
            ModelPage.Reasoning -> {
                PageBar("Reasoning", back = { open(null) })
                settings.model?.let { model ->
                    ChoiceList(model.effortChoices, settings.effort ?: "", ::effortLabel, ::effortSymbol) {
                        settings.setEffort(it)
                        open(null)
                    }
                }
            }
            ModelPage.Access -> {
                PageBar("Access", back = { open(null) })
                ChoiceList(Access.entries, settings.access, { it.label }, { it.symbol }) {
                    settings.setAccess(it)
                    open(null)
                }
            }
            null -> {
                PageBar(title, back)
                val listed = rememberListedModels(settings, open)
                LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(start = rowPadding, end = rowPadding, bottom = 20.dp)) {
                    models(settings, listed) { open(ModelPage.Models(it.id)) }
                    item("options") {
                        Column(Modifier.animateItem().padding(top = sectionGap), verticalArrangement = Arrangement.spacedBy(sectionGap)) {
                            Options(settings, open, options)
                            sections?.invoke(this)
                        }
                    }
                }
            }
        }
    }
}

/** The bar over a page: its title, with the way back from a page the sheet pushed. */
@Composable
private fun PageBar(title: String, back: (() -> Unit)? = null) {
    SheetBar(title, back = back)
}

/** Which of the model picker's groups are open, by their ids. The others are only their names. */
@Stable
private class ListedModels(settings: ModelSettings) {
    var open by mutableStateOf(setOfNotNull(settings.accountChoices.firstOrNull { it.holds(settings) }?.id))
    var agent by mutableStateOf(settings.model?.agent)

    fun turn(choice: AccountChoices) {
        agent = choice.account.agent
        open = if (choice.id in open) open - choice.id else open + choice.id
    }

    /** Opens every group of the next agent, or the one before. */
    fun step(by: Int, choices: List<AccountChoices>) {
        val agents = Agent.entries.filter { candidate -> choices.any { it.account.agent == candidate } }
        if (agents.isEmpty()) return
        val index = agents.indexOf(agent)
        val next = if (index < 0) { if (by > 0) 0 else agents.lastIndex } else (index + by + agents.size) % agents.size
        agent = agents[next]
        open = choices.filter { it.account.agent == agent }.map { it.id }.toSet()
    }
}

/** Whether the model `settings` have is one of this group's. */
private fun AccountChoices.holds(settings: ModelSettings): Boolean = models.any { settings.runs(it, this) }

private fun ModelSettings.runs(model: ModelInfo, choice: AccountChoices): Boolean = model.id == this.model?.id && choice.account.id == account?.id

/** The groups that are open, only the chosen model's at first, which the shortcuts step through and pick from. */
@Composable
private fun rememberListedModels(settings: ModelSettings, open: (ModelPage) -> Unit): ListedModels {
    val store = LocalStore.current
    val listed = remember { ListedModels(settings) }
    LaunchedEffect(store.modelPickerJump) {
        val jump = store.modelPickerJump ?: return@LaunchedEffect
        store.modelPickerJump = null
        val rows = settings.accountChoices.filter { it.id in listed.open && !it.opensPage }.flatMap { choice -> choice.models.map { choice.account to it } }
        val row = rows.getOrNull(jump) ?: return@LaunchedEffect
        settings.setModel(row.second, row.first)
    }
    LaunchedEffect(store.modelPickerProviderStep) {
        val step = store.modelPickerProviderStep ?: return@LaunchedEffect
        store.modelPickerProviderStep = null
        listed.step(step, settings.accountChoices)
        val groups = settings.accountChoices.filter { it.id in listed.open }
        if (groups.isNotEmpty() && groups.all { it.opensPage }) open(ModelPage.Models(groups.first().id))
    }
    return listed
}

/** Each group's models under its name, which shows or hides them, or opens their page where they are many. */
private fun LazyListScope.models(settings: ModelSettings, listed: ListedModels, openPage: (AccountChoices) -> Unit) {
    settings.accountChoices.forEachIndexed { index, choice ->
        val open = choice.id in listed.open && !choice.opensPage
        item("group ${choice.id}", contentType = "group") {
            ModelGroupHeader(choice, settings.server, open, Modifier.animateItem().padding(top = if (index == 0) 0.dp else sectionGap)) {
                if (choice.opensPage) openPage(choice) else listed.turn(choice)
            }
        }
        if (choice.opensPage) {
            // Of the many, the chosen one shows, and opens the others.
            settingsTiles(choice.models.filter { settings.runs(it, choice) }, key = { "model ${choice.id} ${it.id}" }) { model ->
                ModelRow(model, chosen = true, opens = true) { openPage(choice) }
            }
        }
        if (!open) return@forEachIndexed
        choice.sections.forEachIndexed { place, section ->
            if (place > 0) item("gap ${section.id}", contentType = "gap") { Spacer(Modifier.animateItem().height(providerGap)) }
            settingsTiles(section.models, key = { "model ${choice.id} ${it.id}" }) { model ->
                val provider = section.title.takeIf { choice.namesProviders && model.id == section.models.first().id }
                ModelRow(model, settings.runs(model, choice), provider = provider) { settings.setModel(model, choice.account) }
            }
        }
    }
}

/** A model to choose, checked when it is the chosen one, with a chevron when it `opens` the others, under its `provider`'s name where it is given. */
@Composable
private fun ModelRow(model: ModelInfo, chosen: Boolean, opens: Boolean = false, provider: String? = null, onClick: () -> Unit) {
    ListRow(onClick) {
        Column(Modifier.weight(1f).padding(vertical = if (provider == null) 0.dp else 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            provider?.let { Text(it, size = noteText, color = Theme.colors.mutedForeground, maxLines = 1) }
            Text(model.shortName, size = rowText)
        }
        if (chosen) Icon(Symbol.Check, rowSymbol)
        if (opens) Icon(Symbol.ChevronRight, rowChevron, color = Theme.colors.mutedStrongerForeground)
    }
}

/** One account's models on a page of their own, by provider, with a search. Picking one goes back. */
@Composable
private fun ColumnScope.ModelGroupPage(settings: ModelSettings, choice: AccountChoices, back: () -> Unit) {
    val store = LocalStore.current
    var query by remember { mutableStateOf("") }
    val found = remember(choice, query) { choice.matching(query) }
    val list = rememberLazyListState(remember { choice.placeOfChosen(settings) })
    fun choose(model: ModelInfo) {
        settings.setModel(model, choice.account)
        back()
    }
    LaunchedEffect(store.modelPickerJump) {
        val jump = store.modelPickerJump ?: return@LaunchedEffect
        store.modelPickerJump = null
        found.flatMap { it.models }.getOrNull(jump)?.let(::choose)
    }
    DisposableEffect(Unit) { onDispose { KeyboardFocus.editable = false } }
    PageBar(choice.account.agent.title, back)
    SettingsSearchField("Search models", query, {
        query = it
        list.requestScrollToItem(0)
    })
    if (found.isEmpty()) return EmptyNote("No models found", Modifier.weight(1f))
    LazyColumn(Modifier.weight(1f), state = list, contentPadding = PaddingValues(horizontal = rowPadding, vertical = 20.dp)) {
        found.forEachIndexed { index, section ->
            if (choice.namesProviders) {
                item("provider ${section.id}", contentType = "provider") {
                    val gap = if (index == 0) 0.dp else sectionGap
                    Text(section.title, Modifier.padding(start = 4.dp, end = 4.dp, top = gap, bottom = 6.dp), size = noteText, color = Theme.colors.mutedForeground)
                }
            }
            settingsTiles(section.models, key = { it.id }) { model -> ModelRow(model, settings.runs(model, choice)) { choose(model) } }
        }
    }
}

/** Where the chosen model is among the page's items, the providers' names among them; at the first provider's models, the top. */
private fun AccountChoices.placeOfChosen(settings: ModelSettings): Int {
    val place = models.indexOfFirst { settings.runs(it, this) }
    if (place < 0 || !namesProviders) return place.coerceAtLeast(0)
    val section = sections.indexOfFirst { section -> section.models.any { settings.runs(it, this) } }
    return if (place == 0) 0 else place + section + 1
}

/** "Claude Code", the gateway's symbol, then the account its bars are from, a step quieter. */
@Composable
private fun ModelGroupHeader(choice: AccountChoices, server: Server?, open: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val palette = Theme.colors
    val turn by animateFloatAsState(if (open) 180f else 0f, label = "chevron")
    DimButton(onClick, modifier) {
        Column(
            Modifier.fillMaxWidth().heightIn(min = pressable(32f)).padding(horizontal = 4.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(titleGap), verticalAlignment = Alignment.CenterVertically) {
                AgentIcon(choice.account.agent, size = noteSymbol)
                val next = server?.nextAccounts?.get(choice.account.id)
                val title = buildAnnotatedString {
                    append(AnnotatedString(choice.account.agent.title).proxied(choice.account.gateway))
                    choice.name?.let {
                        withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append(" · ") }
                        append(it)
                    }
                    if (next != null) {
                        withStyle(SpanStyle(color = palette.mutedStrongestForeground)) { append(" · ") }
                        withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append(next) }
                    }
                }
                Text(
                    title, Modifier.weight(1f), size = noteText,
                    color = palette.mutedForeground, maxLines = 1, inlineContent = GatewayMark.content(palette.mutedForeground, noteText, noteSymbol),
                )
                Icon(if (choice.opensPage) Symbol.ChevronRight else Symbol.ChevronDown, noteSymbol, Modifier.rotate(turn), color = palette.mutedForeground)
            }
            choice.windows(server).takeIf { it.isNotEmpty() }?.let { windows ->
                LimitPills(windows, Modifier.padding(bottom = 8.dp))
            }
        }
    }
}

/** The reasoning, the context window where the model offers more than one, and the access, then `more`. */
@Composable
private fun Options(settings: ModelSettings, open: (ModelPage) -> Unit, more: MutableList<@Composable () -> Unit>.() -> Unit) {
    val model = settings.model
    val access = settings.access
    Section("Options") {
        Group(buildList {
            if (model != null && model.efforts.isNotEmpty()) {
                val effort = settings.effort ?: ""
                add { Labeled("Reasoning", { open(ModelPage.Reasoning) }) { SymbolValue(effortLabel(effort), effortSymbol(effort)) } }
            }
            val context = settings.context
            if (model != null && model.contexts.size > 1 && context != null) add { ContextPicker(model, context, settings::setContext) }
            add { Labeled("Access", { open(ModelPage.Access) }) { SymbolValue(access.label, access.symbol) } }
            more()
        })
    }
}

/**
 * Where the thread works: the folder or a worktree of its own, and the branch checked
 * out there. A thread that starts in a new worktree picks the branch it starts from.
 */
@Composable
private fun Workspace(project: Project) {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val draft = store.composerThread(scope) == null
    val branch = project.branch
    val footer = if (draft && branch != null && project.git?.hasCommit == false) "A worktree can start once $branch has a commit." else null
    Section("Workspace", footer) {
        Group(buildList {
            add { Labeled("Project", project.name) }
            when {
                project.worktree != null -> add { Labeled("Works in", "Worktree") }
                !draft && branch != null -> add { Labeled("Works in", "Local checkout") }
                draft && store.canUseWorktrees(project) -> add { WorksIn() }
                draft && branch != null && project.git?.hasCommit == false -> add { Labeled("Works in", "Current checkout") }
            }
            branchRow(store, project)?.let(::add)
        })
    }
}

/** The tokens the thread's session holds and the part of the context window they fill. */
@Composable
private fun ContextSection(fill: ContextFill) {
    Section("Context") {
        Group(listOf {
            ListRow {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        val muted = SpanStyle(color = Theme.colors.mutedForeground)
                        val tokens = buildAnnotatedString {
                            append(fill.tokens)
                            fill.window?.let { withStyle(muted) { append(" / $it") } }
                        }
                        Text(tokens, Modifier.weight(1f), size = rowText, maxLines = 1)
                        fill.used?.let { Text(it, size = rowText, color = Theme.colors.foreground, maxLines = 1) }
                    }
                    fill.usedPercent?.let { LimitBar(it, fill.tone, Modifier.padding(bottom = 4.dp)) }
                }
            }
        })
    }
}

/** The branch the thread works on, or the one its new worktree starts from, which can be picked where branches can be switched. */
private fun branchRow(store: AppStore, project: Project): (@Composable () -> Unit)? {
    val startsInWorktree = store.draftUsesWorktree
    val branch = (if (startsInWorktree) store.draftBase else project.branch) ?: return null
    val title = if (startsInWorktree) "Starts from" else "Branch"
    val value = if (startsInWorktree) store.draftStart ?: branch else branch
    if (project.worktree != null || !store.canSwitchBranches(project)) return { Labeled(title, value) }
    return { Labeled(title, { store.showBranches(project) }) { Text(value, size = rowText, color = Theme.colors.mutedForeground, align = TextAlign.End) } }
}

/** The server a new thread whose project is on more than one starts on, or the group it starts from. */
@Composable
private fun ServerPicker(project: Project) {
    val store = LocalStore.current
    val palette = Theme.colors
    val picked = store.draftServerGroup
    ListRow {
        Text("Server", Modifier.weight(1f), size = rowText)
        Menu(
            items = {
                val groups = store.draftServerGroups
                section(if (groups.isEmpty()) null else "Server") {
                    store.draftProjectCopies.forEach { copy ->
                        val server = store.server(copy.serverID) ?: return@forEach
                        toggle(server.shortName, isOn = picked == null && copy.id == project.id, symbol = server.icon.symbol) { store.setNewThreadServer(copy) }
                    }
                }
                if (groups.isNotEmpty()) {
                    section("Server Group") {
                        groups.forEach { group ->
                            toggle(store.labelOf(group), isOn = group.id == picked?.id, symbol = group.symbol) { store.setNewThreadGroup(group) }
                        }
                    }
                }
            },
        ) {
            val server = store.server(project.serverID)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                val symbol = picked?.symbol ?: server?.icon?.symbol
                symbol?.let { Icon(it, rowSymbol, color = palette.primary) }
                Text(picked?.let(store::labelOf) ?: server?.shortName ?: "", size = rowText, color = palette.primary)
                Icon(Symbol.ChevronDown, rowChevron, color = palette.primary)
            }
        }
    }
}

/** The context window the model runs with, where it offers more than one. */
@Composable
private fun ContextPicker(model: ModelInfo, chosen: ModelContext, choose: (ModelContext) -> Unit) {
    val palette = Theme.colors
    ListRow {
        Text("Context window", Modifier.weight(1f), size = rowText)
        Menu(
            items = {
                model.contexts.forEach { context -> toggle(context.label, isOn = context.model == chosen.model) { choose(context) } }
            },
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(chosen.label, size = rowText, color = palette.primary)
                Icon(Symbol.ChevronDown, rowChevron, color = palette.primary)
            }
        }
    }
}

/** Whether a new thread works in the project's checkout or in a new worktree of its own. */
@Composable
private fun WorksIn() {
    val store = LocalStore.current
    val palette = Theme.colors
    val worktree = store.draftUsesWorktree
    ListRow {
        Text("Works in", Modifier.weight(1f), size = rowText)
        Menu(
            items = {
                toggle("Current Checkout", isOn = !worktree) { store.setDraftWorktree(false) }
                toggle("New Worktree", isOn = worktree) { store.setDraftWorktree(true) }
            },
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(if (worktree) "New Worktree" else "Current Checkout", size = rowText, color = palette.primary)
                Icon(Symbol.ChevronDown, rowChevron, color = palette.primary)
            }
        }
    }
}

/** A setting's options on a page of their own, drawn like the sheet's list. Picking one goes back. */
@Composable
internal fun <T> ChoiceList(options: List<T>, chosen: T, label: (T) -> String, symbol: (T) -> Symbol, choose: (T) -> Unit) {
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = rowPadding)) {
        Group(options.map { option ->
            {
                ListRow({ choose(option) }) {
                    Box(Modifier.weight(1f)) { SymbolValue(label(option), symbol(option)) }
                    if (option == chosen) Icon(Symbol.Check, rowSymbol)
                }
            }
        })
    }
}

/** A group of rows under a header, with a note under it. */
@Composable
private fun Section(header: String, footer: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val palette = Theme.colors
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(header, Modifier.padding(horizontal = 4.dp), size = noteText, color = palette.mutedForeground)
        content()
        footer?.let { Text(it, Modifier.padding(horizontal = 4.dp), size = noteText, color = palette.mutedForeground) }
    }
}

/** Rows as the settings' tiles. */
@Composable
private fun Group(rows: List<@Composable () -> Unit>) {
    if (rows.isEmpty()) return
    SettingsTiles(rows)
}

/** A row of a group, which does something when tapped if it has `onClick`. */
@Composable
private fun ListRow(onClick: (() -> Unit)? = null, content: @Composable RowScope.() -> Unit) {
    val row = @Composable {
        Row(
            Modifier.fillMaxWidth().heightIn(min = pressable(38f)).padding(horizontal = rowPadding, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
            content = content,
        )
    }
    if (onClick == null) {
        row()
        return
    }
    HighlightButton(onClick, Modifier.fillMaxWidth(), radius = 0.dp) { row() }
}

/** A setting's name and its value at the end, which goes on to more lines rather than being cut. */
@Composable
private fun Labeled(title: String, value: String) {
    ListRow {
        TitledValue(title) { Text(value, size = rowText, color = Theme.colors.mutedForeground, align = TextAlign.End) }
    }
}

/** A setting's name and its value, which opens what changes it. */
@Composable
private fun Labeled(title: String, onClick: () -> Unit, value: @Composable () -> Unit) {
    val palette = Theme.colors
    ListRow(onClick) {
        TitledValue(title) {
            CompositionLocalProvider(LocalForeground provides palette.mutedForeground) { value() }
        }
        Icon(Symbol.ChevronRight, rowChevron, color = palette.mutedStrongerForeground)
    }
}

/** A title and its value on one baseline, in a row of their own so that the tile centres them together. */
@Composable
private fun RowScope.TitledValue(title: String, value: @Composable () -> Unit) {
    Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(title, Modifier.alignByBaseline(), size = rowText)
        Box(Modifier.weight(1f).alignByBaseline(), contentAlignment = Alignment.CenterEnd) { value() }
    }
}

/** Words with their symbol before them, as a row's value or a choice. */
@Composable
private fun SymbolValue(title: String, symbol: Symbol) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(symbol, rowSymbol)
        Text(title, size = rowText, maxLines = 1)
    }
}

/** How an effort reads: "Extra" for xhigh, "Default" for the agent's own, else the effort capitalised. */
fun effortLabel(effort: String): String = when (effort) {
    "xhigh" -> "Extra"
    "" -> "Default"
    else -> effort.replaceFirstChar { it.uppercase() }
}

fun effortSymbol(effort: String): Symbol = when (effort) {
    "none", "minimal", "low" -> Symbol.EffortLow
    "medium" -> Symbol.EffortMedium
    "high" -> Symbol.EffortHigh
    "xhigh" -> Symbol.Zap
    "max" -> Symbol.Rocket
    "persistent" -> Symbol.Infinity
    "ultracode" -> Symbol.BotMessageSquare
    else -> Symbol.Gauge
}
