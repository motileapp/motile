package app.motile.panel

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Loaded
import app.motile.core.Preferences
import app.motile.core.Time
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Radius
import app.motile.theme.SurfaceBox
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import app.motile.ui.ActionButton
import app.motile.ui.ActionMenu
import app.motile.ui.ButtonVariant
import app.motile.ui.Chip
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.InputField
import app.motile.ui.MenuPopup
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.beside
import app.motile.ui.pressPosition
import app.motile.ui.pressable
import app.motile.ui.rememberMenuState
import kotlinx.coroutines.delay

/** Which runs the list shows, with what its menu calls them. */
private val runStates = listOf("" to "All", "in_progress" to "In Progress", "queued" to "Queued", "success" to "Success", "failure" to "Failure", "cancelled" to "Cancelled")

/** "5m ago", or "just now". */
private fun agoText(at: Double): String = Time.ago(at).let { if (it == "now") "just now" else "$it ago" }

/** Where a run, a job or a step is, in its colour: a slow spinner while it runs. */
@Composable
fun RunStateIcon(state: RunState, tone: Tone, modifier: Modifier = Modifier, size: IconSize = IconSize.Md) {
    val palette = LocalPalette.current
    if (state == RunState.Running) return Spinner(size, modifier, color = tone.color, slow = true)
    Icon(state.symbol, size, modifier, color = if (tone == Tone.Neutral) palette.mutedStrongerForeground else tone.color)
}

/** The repository's latest runs of GitHub Actions, the newest first, to open one in a tab of its own. */
@Composable
fun ActionsListSurface(target: PanelTarget) {
    val store = LocalStore.current
    val actions = store.rightPanel.actions
    val workflow = actions.workflow(target)
    var thisBranch by remember { mutableStateOf(Preferences.bool("actions.thisBranch")) }
    var state by remember { mutableStateOf(Preferences.string("actions.state") ?: "") }
    var search by rememberSaveable { mutableStateOf("") }
    var asked by remember { mutableIntStateOf(0) }
    val focus = remember { FocusRequester() }
    val workflows = actions.list.value?.workflows.orEmpty()
    Column(Modifier.fillMaxSize()) {
        PanelBar(leadsWithButton = true) {
            ActionMenu(workflows.firstOrNull { it.id == workflow }?.name ?: "All Workflows", help = "Which workflow's runs to show") {
                toggle("All Workflows", workflow == null) { actions.choose(null, target) }
                for (choice in workflows) toggle(choice.name, workflow == choice.id) { actions.choose(choice.id, target) }
            }
            Spacer(Modifier.weight(1f).widthIn(min = 4.dp))
            InputField(
                "Search", search, { search = it }, Modifier.widthIn(max = 180.dp),
                icon = Symbol.Search, clearable = true, focusRequester = focus,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                ActionMenu(icon = Symbol.ListFilter, help = "Which runs to show", margin = beside(end = panelBarGap)) {
                    toggle("This Branch", thisBranch) {
                        thisBranch = it
                        Preferences.set("actions.thisBranch", it)
                    }
                    divider()
                    for ((value, name) in runStates) {
                        toggle(name, state == value) {
                            state = value
                            Preferences.set("actions.state", value)
                        }
                    }
                }
                ActionButton(icon = Symbol.RotateCw, help = "Read the runs again", pending = actions.readingList) { asked += 1 }
            }
        }
        actions.notice?.let { notice -> PullRequestNoticeBar(notice) { actions.dismissNotice() } }
        val reason = store.actionsUnavailable
        if (reason != null) return@Column PanelMessage(reason)
        val load = { actions.loadList(target, workflow, thisBranch, state.ifEmpty { null }) }
        LaunchedEffect(target, workflow, thisBranch, state, store.workspaceVersion, asked) { load() }
        LaunchedEffect(target, workflow, thisBranch, state, actions.listReads) {
            delay(if (actions.listRuns) 10_000 else 30_000)
            load()
        }
        when (val list = actions.list) {
            Loaded.Loading -> PanelLoading()
            is Loaded.Failed -> PanelMessage(list.message, failed = true)
            is Loaded.Ready -> RunRows(target, list.value, filtered(list.value.rows, search), search) { asked += 1 }
        }
    }
}

private fun filtered(rows: List<WorkflowRunList.Row>, search: String): List<WorkflowRunList.Row> {
    val words = search.trim().lowercase()
    if (words.isEmpty()) return rows
    return rows.filter { "${it.title} ${it.workflow} ${it.byline} ${it.branch}".lowercase().contains(words) }
}

@Composable
private fun RunRows(target: PanelTarget, list: WorkflowRunList, shown: List<WorkflowRunList.Row>, search: String, acted: () -> Unit) {
    val palette = LocalPalette.current
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 8.dp, end = 8.dp, top = 10.dp - panelRowMargin.calculateTopPadding(), bottom = panelEndRoom - panelRowMargin.calculateBottomPadding()),
    ) {
        item("total") {
            val total = list.branch?.let { "${list.total} on $it" } ?: list.total
            Text(total, Modifier.padding(start = 10.dp, end = 10.dp, bottom = 4.dp), size = TextSize.Xs, color = palette.mutedStrongerForeground)
        }
        if (shown.isEmpty()) {
            item("none") {
                val words = if (search.isEmpty()) "No workflow runs." else "None match “$search”."
                Text(words, Modifier.fillMaxWidth().padding(top = 40.dp), size = TextSize.Xs, color = palette.mutedForeground, align = TextAlign.Center)
            }
        }
        items(shown, key = { it.id }) { row -> RunListRow(row, target, acted) }
    }
}

@Composable
private fun RunListRow(row: WorkflowRunList.Row, target: PanelTarget, acted: () -> Unit) {
    val store = LocalStore.current
    val actions = store.rightPanel.actions
    val palette = LocalPalette.current
    val menu = rememberMenuState()
    Box {
        HighlightButton(
            onClick = { store.rightPanel.open(row.tab) },
            modifier = Modifier.fillMaxWidth().pressPosition(menu),
            inset = panelRowMargin,
            onLongClick = { menu.openAtPress() },
        ) {
            Row(
                Modifier.padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(Modifier.heightIn(min = scaled(18f).dp).semantics { contentDescription = row.label }, contentAlignment = Alignment.Center) {
                    RunStateIcon(row.state, row.tone)
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.Top) {
                        Text(row.title, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 2)
                        BranchName(row.branch, Modifier.widthIn(max = 140.dp))
                    }
                    Text(
                        row.byline,
                        size = TextSize.Xs, color = palette.mutedForeground, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                    Row(Modifier.fillMaxWidth().padding(top = 3.dp), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                        Box(Modifier.weight(1f)) { RunFact(Symbol.Timer, row.duration) }
                        RunFact(Symbol.Calendar, agoText(row.at))
                    }
                }
            }
        }
        MenuPopup(menu) {
            if (row.canCancel) item("Cancel Run") { actions.act(mapOf("kind" to "cancel"), "list", target, row.id, acted) }
            if (row.canRerun) item("Run Again") { actions.act(mapOf("kind" to "rerun"), "list", target, row.id, acted) }
            if (row.url.isNotEmpty()) {
                if (row.canCancel || row.canRerun) divider()
                item("Open on GitHub") { Platform.open(row.url) }
                item("Copy Link") { Platform.copy(row.url) }
            }
        }
    }
}

/** When a run started or how long it took, after its symbol. */
@Composable
private fun RunFact(symbol: Symbol, text: String) {
    val color = LocalPalette.current.mutedForeground
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(symbol, IconSize.Xs, color = color)
        Text(text, size = TextSize.Xs, color = color, maxLines = 1)
    }
}

/** One run of GitHub Actions: where it stands, its jobs with their steps, what each step printed, and what it kept. */
@Composable
fun ActionRunSurface(target: PanelTarget, id: Long) {
    val store = LocalStore.current
    val actions = store.rightPanel.actions
    var asked by remember { mutableIntStateOf(0) }
    val page = actions.run.value?.takeIf { it.id == id }
    Column(Modifier.fillMaxSize()) {
        PanelBar { RunBar(page, target, id) { asked += 1 } }
        actions.notice?.let { notice -> PullRequestNoticeBar(notice) { actions.dismissNotice() } }
        val reason = store.actionsUnavailable
        if (reason != null) return@Column PanelMessage(reason)
        LaunchedEffect(target, id, store.workspaceVersion, asked) { actions.loadRun(target, id) }
        LaunchedEffect(target, id, actions.runReads) {
            val finished = actions.run.value?.state?.finished ?: return@LaunchedEffect
            delay(if (finished) 60_000 else 10_000)
            actions.loadRun(target, id)
        }
        val run = actions.run
        when {
            page != null -> RunPageView(page, target)
            run is Loaded.Failed -> PanelMessage(run.message, failed = true)
            else -> PanelLoading()
        }
    }
}

@Composable
private fun RowScope.RunBar(page: WorkflowRunPage?, target: PanelTarget, id: Long, ask: () -> Unit) {
    val actions = LocalStore.current.rightPanel.actions
    val palette = LocalPalette.current
    if (page != null) {
        RunStateIcon(page.state, page.tone, size = IconSize.Sm)
        Text("#${page.number}", Modifier.padding(start = 2.dp), style = Theme.uiDigits(TextSize.Xs, FontWeight.Medium), color = palette.foreground)
    } else {
        Text("Run", size = TextSize.Xs, weight = FontWeight.Medium, color = palette.foreground)
    }
    Spacer(Modifier.weight(1f).widthIn(min = 4.dp))
    val working = actions.working
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (page != null && page.canCancel) {
            ActionButton(
                "Cancel", variant = ButtonVariant.Danger, pending = working == "cancel", disabled = working != null,
                margin = beside(end = 6.dp),
            ) { actions.act(mapOf("kind" to "cancel"), "cancel", target, id) }
        }
        if (page != null && page.canRerun) {
            ActionMenu(
                "Run Again", variant = ButtonVariant.Secondary, pending = working == "rerun", disabled = working != null,
                margin = beside(end = 6.dp),
            ) {
                item("All Jobs") { actions.act(mapOf("kind" to "rerun"), "rerun", target, id) }
                if (page.canRerunFailed) item("Failed Jobs") { actions.act(mapOf("kind" to "rerun_failed"), "rerun", target, id) }
            }
        }
        if (page != null && page.url.isNotEmpty()) {
            ActionButton(icon = Symbol.SquareArrowOutUpRight, help = "Open on GitHub", margin = beside(end = panelBarGap)) { Platform.open(page.url) }
        }
        ActionButton(icon = Symbol.RotateCw, help = "Read the run again", pending = actions.readingRun, onClick = ask)
    }
}

/** A step of a job, to open its log by. */
private data class StepKey(val job: Long, val step: Int)

/** How far a step's row and its log are from the side, past the job's chevron. */
private val stepIndent = 30.dp
private val logIndent = 22.dp

/** The room above a log's first line and under its last. */
private val logEdge = 8.dp

@Composable
private fun RunPageView(page: WorkflowRunPage, target: PanelTarget) {
    val actions = LocalStore.current.rightPanel.actions
    var openJobs by remember(page.id) { mutableStateOf(failedJobs(page)) }
    var openSteps by remember(page.id) { mutableStateOf(failedSteps(page)) }
    LaunchedEffect(page, openJobs, openSteps, actions.logs) {
        for (job in page.jobs) {
            if (job.id in openJobs && job.hasLog && openSteps.any { it.job == job.id }) actions.loadLog(target, job.id)
        }
    }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 14.dp, end = 14.dp, top = 14.dp, bottom = panelEndRoom),
    ) {
        item("header") { RunHeader(page, Modifier.padding(bottom = 16.dp)) }
        item("facts") { RunFacts(page, Modifier.padding(bottom = 20.dp)) }
        item("jobs") { SectionTitle("Jobs") }
        page.noJobs?.let { item("no-jobs") { Text(it, size = TextSize.Xs, color = LocalPalette.current.mutedForeground) } }
        for (job in page.jobs) {
            val open = job.id in openJobs
            item("job:${job.id}") {
                JobRow(job, page, target, open) { openJobs = if (open) openJobs - job.id else openJobs + job.id }
            }
            if (!open) continue
            job.noSteps?.let { item("no-steps:${job.id}") { LogNote(it) } }
            for (step in job.steps) {
                val key = StepKey(job.id, step.number)
                val stepOpen = key in openSteps
                item("step:${job.id}:${step.number}") {
                    StepRow(step, job, stepOpen) { openSteps = if (stepOpen) openSteps - key else openSteps + key }
                }
                if (stepOpen && job.hasLog) stepLog(job, step, actions.logs[job.id])
            }
        }
        if (page.artifacts.isNotEmpty()) {
            item("artifacts") { SectionTitle("Artifacts", Modifier.padding(top = 20.dp)) }
            items(page.artifacts, key = { "artifact:${it.name}" }) { ArtifactRow(it) }
        }
    }
}

/** A failed job starts open on the step that failed, as GitHub shows it. */
private fun failedJobs(page: WorkflowRunPage): Set<Long> = page.jobs.filter { it.state.failed }.map { it.id }.toSet()

private fun failedSteps(page: WorkflowRunPage): Set<StepKey> =
    page.jobs.filter { it.state.failed }.flatMap { job -> job.steps.filter { it.state.failed }.map { StepKey(job.id, it.number) } }.toSet()

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RunHeader(page: WorkflowRunPage, modifier: Modifier) {
    val palette = LocalPalette.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SelectionContainer {
            Text(page.title, size = TextSize.Lg, weight = FontWeight.SemiBold, color = palette.foreground)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            Chip(page.label, picture = { RunStateIcon(page.state, page.tone, size = IconSize.Xs) }, tone = page.tone.color)
            Text("${page.trigger} ${agoText(page.at)} by ${page.actor}", size = TextSize.Xs, color = palette.mutedForeground)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            BranchName(page.branch)
            Chip(page.sha, icon = Symbol.GitCommitHorizontal, monospaced = true)
            val about = listOfNotNull(page.file, "on: ${page.event}", page.attempt).filter { it.isNotEmpty() }.joinToString(" · ")
            Text(about, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
        }
    }
}

@Composable
private fun RunFacts(page: WorkflowRunPage, modifier: Modifier) {
    val palette = LocalPalette.current
    SurfaceBox(RoundedCornerShape(Radius.lg), modifier.fillMaxWidth()) {
        Row(Modifier.padding(vertical = 12.dp)) {
            Fact("Status", page.label, if (page.tone == Tone.Neutral) palette.foreground else page.tone.color)
            Fact("Total duration", page.duration ?: "–", palette.foreground)
            Fact("Artifacts", page.artifacts.size.toString(), palette.foreground)
        }
    }
}

@Composable
private fun RowScope.Fact(name: String, value: String, color: Color) {
    Column(Modifier.weight(1f).padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(name, size = TextSize.Xs, color = LocalPalette.current.mutedForeground, maxLines = 1)
        Text(value, style = Theme.uiDigits(TextSize.Sm, FontWeight.Medium), color = color, maxLines = 1)
    }
}

@Composable
private fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier.padding(bottom = 6.dp), size = TextSize.Sm, weight = FontWeight.SemiBold, color = LocalPalette.current.foreground)
}

@Composable
private fun JobRow(job: WorkflowRunPage.Job, page: WorkflowRunPage, target: PanelTarget, open: Boolean, toggle: () -> Unit) {
    val store = LocalStore.current
    val actions = store.rightPanel.actions
    val palette = LocalPalette.current
    val menu = rememberMenuState()
    Box {
        HighlightButton(
            onClick = toggle,
            modifier = Modifier.fillMaxWidth().pressPosition(menu),
            inset = panelRowMargin,
            onLongClick = { menu.openAtPress() },
        ) {
            Row(
                Modifier.padding(panelRowMargin).heightIn(min = pressable(32f)).padding(horizontal = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(if (open) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Sm, color = palette.mutedStrongerForeground)
                RunStateIcon(job.state, job.tone, modifier = Modifier.semantics { contentDescription = job.label })
                Text(job.name, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                job.fix?.let { fix ->
                    ActionButton("Fix", help = "Have the agent fix it", variant = ButtonVariant.Link, size = ControlSize.Small) { store.handOff(fix) }
                }
                job.duration?.let { Text(it, style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1) }
            }
        }
        MenuPopup(menu) {
            if (job.canRerun) {
                item("Run Job Again", disabled = actions.working != null) {
                    actions.act(mapOf("kind" to "rerun_job", "job_id" to job.id), "rerun", target, page.id)
                }
            }
            if (job.url.isNotEmpty()) item("Open on GitHub") { Platform.open(job.url) }
        }
    }
}

@Composable
private fun StepRow(step: WorkflowRunPage.Step, job: WorkflowRunPage.Job, open: Boolean, toggle: () -> Unit) {
    val palette = LocalPalette.current
    val row = @Composable {
        Row(
            Modifier.padding(panelRowMargin).heightIn(min = pressable(26f)).padding(start = stepIndent, end = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (job.hasLog) {
                Icon(if (open) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Sm, color = palette.mutedStrongerForeground)
            } else {
                Spacer(Modifier.size(symbolSide(IconSize.Sm)))
            }
            RunStateIcon(step.state, step.tone, size = IconSize.Sm)
            Text("${step.number}", style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1)
            Text(step.name, Modifier.weight(1f), size = TextSize.Xs, color = palette.foreground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            step.duration?.let { Text(it, style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1) }
        }
    }
    if (!job.hasLog) return row()
    HighlightButton(onClick = toggle, modifier = Modifier.fillMaxWidth(), inset = panelRowMargin) { row() }
}

/** What the step printed, line by line, once its job's log is read. */
private fun LazyListScope.stepLog(job: WorkflowRunPage.Job, step: WorkflowRunPage.Step, log: Loaded<JobLog>?) {
    val prefix = "log:${job.id}:${step.number}"
    when (log) {
        is Loaded.Ready -> {
            val lines = log.value.steps[step.number].orEmpty()
            if (log.value.truncated && step.number == job.steps.firstOrNull()?.number) item("$prefix:truncated") { LogNote("Only the end of this log is shown.") }
            if (lines.isEmpty()) item("$prefix:empty") { LogNote("This step printed nothing.") }
            items(lines.size, key = { "$prefix:$it" }) { index -> LogLineRow(index + 1, lines[index], first = index == 0, last = index == lines.lastIndex) }
        }
        is Loaded.Failed -> item("$prefix:failed") { LogNote(log.message) }
        Loaded.Loading, null -> item("$prefix:loading") {
            Box(Modifier.padding(start = stepIndent + logIndent + 4.dp, top = 6.dp, bottom = 6.dp)) {
                Spinner(ControlSize.Small.symbol, color = LocalPalette.current.mutedStrongerForeground)
            }
        }
    }
}

@Composable
private fun LogNote(text: String) {
    Text(
        text, Modifier.padding(start = stepIndent + logIndent + 4.dp, top = 4.dp, bottom = 4.dp),
        size = TextSize.Xs, color = LocalPalette.current.mutedForeground,
    )
}

@Composable
private fun LogLineRow(number: Int, line: JobLog.Line, first: Boolean, last: Boolean) {
    val palette = LocalPalette.current
    val color = when (line.kind) {
        JobLog.Kind.Error -> palette.destructive
        JobLog.Kind.Warning -> palette.warning
        JobLog.Kind.Notice -> palette.primary
        JobLog.Kind.Command, JobLog.Kind.Debug -> palette.mutedForeground
        JobLog.Kind.Plain, JobLog.Kind.Group -> palette.foreground
    }
    val weight = if (line.kind == JobLog.Kind.Group) FontWeight.SemiBold else FontWeight.Normal
    Row(
        Modifier.fillMaxWidth()
            .background(
                palette.backgroundSecondary,
                RoundedCornerShape(
                    topStart = if (first) Radius.md else 0.dp, topEnd = if (first) Radius.md else 0.dp,
                    bottomStart = if (last) Radius.md else 0.dp, bottomEnd = if (last) Radius.md else 0.dp,
                ),
            )
            .padding(start = logIndent, end = 8.dp, top = if (first) 1.dp + logEdge else 1.dp, bottom = if (last) 1.dp + logEdge else 1.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("$number", Modifier.widthIn(min = 26.dp), style = Theme.uiMono(TextSize.Xs), color = palette.mutedStrongestForeground, align = TextAlign.End, maxLines = 1)
        Text(line.text, Modifier.weight(1f), style = Theme.uiMono(TextSize.Xs, weight), color = color)
    }
}

@Composable
private fun ArtifactRow(artifact: WorkflowRunPage.Artifact) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = pressable(26f)).padding(horizontal = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Symbol.File, IconSize.Sm, color = palette.mutedForeground)
        Text(
            artifact.name, Modifier.weight(1f), size = TextSize.Xs, color = if (artifact.expired) palette.mutedForeground else palette.foreground,
            maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
        )
        Text(if (artifact.expired) "Expired" else artifact.size, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
    }
}
