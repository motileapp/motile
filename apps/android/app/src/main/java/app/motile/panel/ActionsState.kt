package app.motile.panel

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.core.EmptyJSON
import app.motile.core.Loaded
import app.motile.core.coreError
import app.motile.core.obj
import app.motile.core.string

/** What the GitHub Actions tabs show of the folder the thread works in, and what they do. All of it is used on the main thread. */
class ActionsState(val panel: RightPanel) {
    var list by mutableStateOf<Loaded<WorkflowRunList>>(Loaded.Loading)
        private set
    var run by mutableStateOf<Loaded<WorkflowRunPage>>(Loaded.Loading)
        private set
    /** What each job of the run shown printed, by the job. */
    var logs by mutableStateOf(mapOf<Long, Loaded<JobLog>>())
        private set
    /** What the last action on a run did, or why it couldn't. */
    var notice by mutableStateOf<PullRequestNotice?>(null)
        private set
    /** The list or the run is being read, whose button to read it again turns meanwhile. */
    var readingList by mutableStateOf(false)
        private set
    var readingRun by mutableStateOf(false)
        private set
    /** Goes up each time the list or the run has been read. */
    var listReads by mutableIntStateOf(0)
        private set
    var runReads by mutableIntStateOf(0)
        private set
    /** The button whose action runs. */
    var working by mutableStateOf<String?>(null)
        private set

    /** The workflow whose runs the list shows, by project. */
    private var workflows by mutableStateOf(mapOf<String, Long>())
    private var listKey: String? = null
    private var runKey: String? = null
    private val main = Handler(Looper.getMainLooper())

    private val store get() = panel.store

    /** A run of the list still goes, so the list is read again sooner. */
    val listRuns: Boolean get() = list.value?.rows?.any { !it.state.finished } == true

    fun workflow(target: PanelTarget): Long? = workflows[target.projectID]

    fun choose(workflow: Long?, target: PanelTarget) {
        workflows = if (workflow == null) workflows - target.projectID else workflows + (target.projectID to workflow)
    }

    private fun command(target: PanelTarget): MutableMap<String, Any?> = target.request.toMutableMap().apply { put("server_id", target.serverID) }

    /** Asks the server for the latest runs: of a workflow, of the branch the folder has checked out, in a state ("in_progress", "queued", "success", "failure", "cancelled"). */
    fun loadList(target: PanelTarget, workflow: Long?, thisBranch: Boolean, state: String?) {
        val store = store ?: return
        val key = "${target.key}/${workflow ?: 0}/$thisBranch/${state.orEmpty()}"
        if (listKey != key) {
            listKey = key
            list = Loaded.Loading
        }
        val command = command(target)
        command["this_branch"] = thisBranch
        if (workflow != null) command["workflow"] = workflow
        if (state != null) command["state"] = state
        readingList = true
        store.core.send("workflow_runs", command, read = ::WorkflowRunList) { result ->
            if (listKey != key) return@send
            readingList = false
            val found = result.getOrNull()
            val error = result.coreError?.message ?: ""
            when {
                found != null -> list = Loaded.Ready(found)
                list.value == null -> list = Loaded.Failed(error)
                else -> say(PullRequestNotice(error, failed = true))
            }
            listReads += 1
        }
    }

    /** Asks the server for the run. What is shown of it stays until the answer is there, unless it is another one. */
    fun loadRun(target: PanelTarget, id: Long) {
        val store = store ?: return
        val key = "${target.key}/$id"
        if (runKey != key) {
            runKey = key
            run = Loaded.Loading
            logs = emptyMap()
            notice = null
        }
        val command = command(target)
        command["run_id"] = id
        readingRun = true
        store.core.send("workflow_run", command, read = { WorkflowRunPage(it.obj("page") ?: EmptyJSON) }) { result ->
            if (runKey != key) return@send
            readingRun = false
            val page = result.getOrNull()
            val error = result.coreError?.message ?: ""
            when {
                page != null -> show(page)
                run.value == null -> run = Loaded.Failed(error)
                else -> say(PullRequestNotice(error, failed = true))
            }
            runReads += 1
        }
    }

    /** A job that runs again drops its last attempt's log, and one whose log couldn't be read while it ran can be read once it finished. */
    private fun show(page: WorkflowRunPage) {
        run = Loaded.Ready(page)
        val stale = page.jobs.filter { !it.hasLog || logs[it.id] is Loaded.Failed }.map { it.id }.filter { it in logs }
        if (stale.isNotEmpty()) logs = logs - stale.toSet()
    }

    /** Asks the server for what the job printed, once. */
    fun loadLog(target: PanelTarget, job: Long) {
        val store = store ?: return
        val key = runKey ?: return
        if (logs[job] != null) return
        logs = logs + (job to Loaded.Loading)
        val command = command(target)
        command["job_id"] = job
        store.core.send("job_log", command, read = ::JobLog) { result ->
            if (runKey != key) return@send
            val log = result.getOrNull()
            logs = logs + (job to if (log != null) Loaded.Ready(log) else Loaded.Failed(result.coreError?.message ?: ""))
        }
    }

    /** Cancels or runs again the run: `action` is the protocol's `WorkflowRunAction`. `key` names the button it came from, which waits meanwhile. `done` is called when it worked. */
    fun act(action: Map<String, Any?>, key: String, target: PanelTarget, id: Long, done: (() -> Unit)? = null) {
        val store = store ?: return
        if (working != null) return
        working = key
        notice = null
        val command = command(target)
        command["run_id"] = id
        command["action"] = action
        val shown = runKey
        val read = { answer: app.motile.core.JSON -> answer.string("title") to WorkflowRunPage(answer.obj("page") ?: EmptyJSON) }
        store.core.send("workflow_run_action", command, read = read) { result ->
            working = null
            val answer = result.getOrNull()
            if (answer == null) return@send say(PullRequestNotice(result.coreError?.message ?: "", failed = true))
            val (title, page) = answer
            if (runKey == shown && run.value?.id == page.id) show(page)
            say(PullRequestNotice(title, failed = false))
            done?.invoke()
        }
    }

    /** What worked goes away by itself; what failed stays until it is closed. */
    private fun say(notice: PullRequestNotice) {
        this.notice = notice
        if (notice.failed) return
        main.postDelayed({ if (this.notice === notice) this.notice = null }, 8_000)
    }

    fun dismissNotice() {
        notice = null
    }
}
