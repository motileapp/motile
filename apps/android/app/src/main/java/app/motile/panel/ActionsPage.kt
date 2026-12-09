package app.motile.panel

import app.motile.core.JSON
import app.motile.core.bool
import app.motile.core.double
import app.motile.core.int
import app.motile.core.long
import app.motile.core.objects
import app.motile.core.optionalString
import app.motile.core.string
import app.motile.platform.Symbol

/** Where a GitHub Actions run, job or step stands, as the protocol spells it. */
enum class RunState(val raw: String) {
    Queued("queued"), Waiting("waiting"), Running("running"), Success("success"), Failure("failure"), Cancelled("cancelled"),
    Skipped("skipped"), TimedOut("timed_out"), ActionRequired("action_required"), Neutral("neutral");

    val finished: Boolean get() = this != Queued && this != Waiting && this != Running

    val failed: Boolean get() = this == Failure || this == TimedOut

    /** What it is drawn with; a running one is the spinner instead. */
    val symbol: Symbol
        get() = when (this) {
            Success -> Symbol.CircleCheck
            Failure, TimedOut -> Symbol.CircleX
            Cancelled, Skipped -> Symbol.Ban
            Running -> Symbol.Loader
            Queued -> Symbol.ListEnd
            Waiting -> Symbol.Hourglass
            ActionRequired -> Symbol.CircleAlert
            Neutral -> Symbol.Circle
        }

    companion object {
        fun of(raw: String): RunState = entries.firstOrNull { it.raw == raw } ?: Neutral
    }
}

/** The repository's workflow runs as the actions tab lists them. It is read off the main thread. */
class WorkflowRunList(json: JSON) {
    class Workflow(val id: Long, val name: String)

    class Row(json: JSON) {
        val id = json.long("id")
        val number = json.long("number")
        val title = json.string("title")
        val workflow = json.string("workflow")
        val state = RunState.of(json.string("state"))
        val label = json.string("label")
        val tone = Tone.of(json)
        val branch = json.string("branch")
        val byline = json.string("byline")
        val at = json.double("at")
        val duration = json.string("duration")
        val url = json.string("url")
        val canCancel = json.bool("can_cancel")
        val canRerun = json.bool("can_rerun")

        val tab: PanelTab get() = PanelTab.ActionRun(id, "$workflow #$number")
    }

    /** "5,101 workflow runs". */
    val total = json.string("total")
    val branch = json.optionalString("branch")
    val workflows = json.objects("workflows").map { Workflow(it.long("id"), it.string("name")) }
    val rows = json.objects("rows").map(::Row)
}

/** A run as its tab shows it. It is read off the main thread. */
class WorkflowRunPage(json: JSON) {
    class Step(json: JSON) {
        val number = json.int("number")
        val name = json.string("name")
        val state = RunState.of(json.string("state"))
        val tone = Tone.of(json)
        val duration = json.optionalString("duration")
    }

    class Job(json: JSON) {
        val id = json.long("id")
        val name = json.string("name")
        val state = RunState.of(json.string("state"))
        val label = json.string("label")
        val tone = Tone.of(json)
        val duration = json.optionalString("duration")
        val url = json.string("url")
        val steps = json.objects("steps").map(::Step)
        /** What stands under the opened job while it has no steps. */
        val noSteps = json.optionalString("no_steps")
        /** The prompt that has the agent fix it. */
        val fix = json.optionalString("fix")
        val canRerun = json.bool("can_rerun")
        /** It finished, so GitHub has its log. */
        val hasLog = json.bool("has_log")
    }

    class Artifact(val name: String, val size: String, val expired: Boolean)

    val id = json.long("id")
    val number = json.long("number")
    val title = json.string("title")
    val workflow = json.string("workflow")
    /** "release.yml". */
    val file = json.string("file")
    val event = json.string("event")
    val url = json.string("url")
    val state = RunState.of(json.string("state"))
    val label = json.string("label")
    val tone = Tone.of(json)
    /** "Triggered via push", before how long ago. */
    val trigger = json.string("trigger")
    val at = json.double("at")
    val actor = json.string("actor")
    val sha = json.string("sha")
    val branch = json.string("branch")
    val attempt = json.optionalString("attempt")
    val duration = json.optionalString("duration")
    val jobs = json.objects("jobs").map(::Job)
    /** What stands under "Jobs" while there are none. */
    val noJobs = json.optionalString("no_jobs")
    val artifacts = json.objects("artifacts").map { Artifact(it.string("name"), it.string("size"), it.bool("expired")) }
    val canCancel = json.bool("can_cancel")
    val canRerun = json.bool("can_rerun")
    val canRerunFailed = json.bool("can_rerun_failed")
}

/** What a finished job printed, by its steps. It is read off the main thread. */
class JobLog(json: JSON) {
    enum class Kind { Plain, Group, Error, Warning, Notice, Command, Debug }

    class Line(val text: String, val kind: Kind)

    /** The lines of each step, by its number. */
    val steps: Map<Int, List<Line>> = json.objects("steps").associate { step ->
        step.int("number") to step.objects("lines").map { line ->
            Line(line.string("text"), Kind.entries.firstOrNull { it.name.lowercase() == line.string("kind") } ?: Kind.Plain)
        }
    }

    /** Only the end of the log was read. */
    val truncated = json.bool("truncated")
}
