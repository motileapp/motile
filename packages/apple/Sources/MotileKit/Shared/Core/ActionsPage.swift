import Foundation
import Observation

/// Where a run of GitHub Actions, one of its jobs or one of their steps is.
enum ActionState: String {
    case queued, waiting, running, success, failure, cancelled, skipped, neutral
    case timedOut = "timed_out"
    case actionRequired = "action_required"

    init(json: JSON, key: String = "state") {
        self = Self(rawValue: json.string(key)) ?? .neutral
    }

    var finished: Bool { self != .queued && self != .waiting && self != .running }

    var symbol: Symbol {
        switch self {
        case .success: .circleCheck
        case .failure, .timedOut: .circleX
        case .cancelled, .skipped: .ban
        case .running: .loader
        case .queued: .listEnd
        case .waiting: .hourglass
        case .actionRequired: .circleAlert
        case .neutral: .circle
        }
    }
}

/// The repository's runs as the list tab shows them.
struct ActionsList {
    struct Workflow: Identifiable {
        let id: Int
        let name: String
    }

    let total: String
    let branch: String?
    let workflows: [Workflow]
    let rows: [ActionRunRow]

    init(json: JSON) {
        total = json.string("total")
        branch = json.optionalString("branch")
        workflows = json.objects("workflows").map { Workflow(id: $0.int("id"), name: $0.string("name")) }
        rows = json.objects("rows").map(ActionRunRow.init)
    }
}

struct ActionRunRow: Identifiable {
    let id: Int
    let number: Int
    let title: String
    let workflow: String
    let state: ActionState
    let label: String
    let tone: PullRequestPage.Tone
    let branch: String
    let byline: String
    let at: Double
    let duration: String
    let url: URL?
    let canCancel: Bool
    let canRerun: Bool

    init(json: JSON) {
        id = json.int("id")
        number = json.int("number")
        title = json.string("title")
        workflow = json.string("workflow")
        state = ActionState(json: json)
        label = json.string("label")
        tone = PullRequestPage.Tone(json: json)
        branch = json.string("branch")
        byline = json.string("byline")
        at = json.double("at")
        duration = json.string("duration")
        url = URL(string: json.string("url"))
        canCancel = json.bool("can_cancel")
        canRerun = json.bool("can_rerun")
    }

    /// The title of the run's own tab.
    var tab: PanelTab { .actionRun(id: id, title: "\(workflow) #\(number)") }
}

/// One run as its tab shows it.
struct ActionRunPage {
    struct Job: Identifiable {
        let id: Int
        let name: String
        let state: ActionState
        let label: String
        let tone: PullRequestPage.Tone
        let duration: String?
        let url: URL?
        let steps: [Step]
        /// What stands under the opened job while it has no steps.
        let noSteps: String?
        let fix: String?
        let canRerun: Bool
        let hasLog: Bool
    }

    struct Step: Identifiable {
        let number: Int
        let name: String
        let state: ActionState
        let tone: PullRequestPage.Tone
        let duration: String?

        var id: Int { number }
    }

    struct Artifact: Identifiable {
        let name: String
        let size: String
        let expired: Bool

        var id: String { name }
    }

    let id: Int
    let number: Int
    let title: String
    let workflow: String
    let file: String
    let event: String
    let url: URL?
    let state: ActionState
    let label: String
    let tone: PullRequestPage.Tone
    let trigger: String
    let at: Double
    let actor: String
    let sha: String
    let branch: String
    let attempt: String?
    let duration: String?
    let jobs: [Job]
    /// What stands under "Jobs" while there are none.
    let noJobs: String?
    let artifacts: [Artifact]
    let canCancel: Bool
    let canRerun: Bool
    let canRerunFailed: Bool

    init(json: JSON) {
        id = json.int("id")
        number = json.int("number")
        title = json.string("title")
        workflow = json.string("workflow")
        file = json.string("file")
        event = json.string("event")
        url = URL(string: json.string("url"))
        state = ActionState(json: json)
        label = json.string("label")
        tone = PullRequestPage.Tone(json: json)
        trigger = json.string("trigger")
        at = json.double("at")
        actor = json.string("actor")
        sha = json.string("sha")
        branch = json.string("branch")
        attempt = json.optionalString("attempt")
        duration = json.optionalString("duration")
        jobs = json.objects("jobs").map { job in
            Job(
                id: job.int("id"), name: job.string("name"), state: ActionState(json: job), label: job.string("label"),
                tone: PullRequestPage.Tone(json: job), duration: job.optionalString("duration"), url: URL(string: job.string("url")),
                steps: job.objects("steps").map { step in
                    Step(
                        number: step.int("number"), name: step.string("name"), state: ActionState(json: step),
                        tone: PullRequestPage.Tone(json: step), duration: step.optionalString("duration"))
                },
                noSteps: job.optionalString("no_steps"), fix: job.optionalString("fix"), canRerun: job.bool("can_rerun"), hasLog: job.bool("has_log"))
        }
        noJobs = json.optionalString("no_jobs")
        artifacts = json.objects("artifacts").map { Artifact(name: $0.string("name"), size: $0.string("size"), expired: $0.bool("expired")) }
        canCancel = json.bool("can_cancel")
        canRerun = json.bool("can_rerun")
        canRerunFailed = json.bool("can_rerun_failed")
    }
}

/// What a finished job printed, by the step that printed it.
struct JobLog {
    struct Line: Identifiable {
        let id: Int
        let text: String
        let kind: Kind
    }

    enum Kind: String {
        case plain, group, error, warning, notice, command, debug
    }

    let steps: [Int: [Line]]
    let truncated: Bool

    init(json: JSON) {
        var steps: [Int: [Line]] = [:]
        for step in json.objects("steps") {
            steps[step.int("number")] = step.objects("lines").enumerated().map { index, line in
                Line(id: index + 1, text: line.string("text"), kind: Kind(rawValue: line.string("kind")) ?? .plain)
            }
        }
        self.steps = steps
        truncated = json.bool("truncated")
    }
}

/// What the Actions tabs show of the folder the thread works in, and what they do. All of it is
/// used on the main thread.
@Observable
final class ActionsPanel {
    @ObservationIgnored weak var store: AppStore?

    private(set) var list: Loaded<ActionsList> = .loading
    private(set) var run: Loaded<ActionRunPage> = .loading
    /// What each job of the run shown printed, by the job.
    private(set) var logs: [Int: Loaded<JobLog>] = [:]
    /// What the last action on a run did, or why it couldn't.
    private(set) var notice: PullRequestNotice?
    /// The list or the run is being read, whose button to read it again turns meanwhile.
    private(set) var readingList = false
    private(set) var readingRun = false
    /// The button whose action runs.
    private(set) var working: String?

    /// The workflow whose runs the list shows, by project.
    private var workflows: [String: Int] = [:]
    @ObservationIgnored private var listKey: String?
    @ObservationIgnored private var runKey: String?

    /// A run of the list still goes, so the list is read again sooner.
    var listRuns: Bool { list.value?.rows.contains { !$0.state.finished } == true }

    func workflow(of target: PanelTarget) -> Int? {
        workflows[target.projectID]
    }

    func choose(_ workflow: Int?, for target: PanelTarget) {
        workflows[target.projectID] = workflow
    }

    /// Asks the server for the latest runs: of a workflow, of the branch the folder has checked
    /// out, in a state ("in_progress", "queued", "success", "failure", "cancelled").
    func loadList(of target: PanelTarget, workflow: Int?, thisBranch: Bool, state: String?) {
        let key = "\(target.key)/\(workflow ?? 0)/\(thisBranch)/\(state ?? "")"
        if listKey != key {
            listKey = key
            list = .loading
        }
        var command = target.request
        command["server_id"] = target.serverID
        command["this_branch"] = thisBranch
        if let workflow { command["workflow"] = workflow }
        if let state { command["state"] = state }
        readingList = true
        store?.core.send("workflow_runs", command, read: ActionsList.init) { [weak self] result in
            guard let self, self.listKey == key else { return }
            self.readingList = false
            switch result {
            case .success(let found): self.list = .ready(found)
            case .failure(let error) where self.list.value == nil: self.list = .failed(error.message)
            case .failure(let error): self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// Asks the server for the run. What is shown of it stays until the answer is there, unless
    /// it is another one.
    func loadRun(_ id: Int, of target: PanelTarget) {
        let key = "\(target.key)/\(id)"
        if runKey != key {
            runKey = key
            run = .loading
            logs = [:]
            notice = nil
        }
        var command = target.request
        command["server_id"] = target.serverID
        command["run_id"] = id
        readingRun = true
        store?.core.send("workflow_run", command, read: { ActionRunPage(json: $0.object("page") ?? [:]) }) { [weak self] result in
            guard let self, self.runKey == key else { return }
            self.readingRun = false
            switch result {
            case .success(let page): self.show(page)
            case .failure(let error) where self.run.value == nil: self.run = .failed(error.message)
            case .failure(let error): self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// A job that runs again has no log yet, and one whose log couldn't be read while it ran can
    /// be read once it finished.
    private func show(_ page: ActionRunPage) {
        run = .ready(page)
        for job in page.jobs {
            guard job.hasLog else {
                logs[job.id] = nil
                continue
            }
            if case .failed = logs[job.id] { logs[job.id] = nil }
        }
    }

    /// Asks the server for what the job printed, once.
    func loadLog(job: Int, of target: PanelTarget) {
        guard logs[job] == nil, let key = runKey else { return }
        logs[job] = .loading
        var command = target.request
        command["server_id"] = target.serverID
        command["job_id"] = job
        store?.core.send("job_log", command, read: JobLog.init) { [weak self] result in
            guard let self, self.runKey == key else { return }
            switch result {
            case .success(let log): self.logs[job] = .ready(log)
            case .failure(let error): self.logs[job] = .failed(error.message)
            }
        }
    }

    /// Cancels or runs again the run: `action` is the protocol's `WorkflowRunAction`. `key` names
    /// the button it came from, which waits meanwhile. `done` is called when it worked.
    func act(_ action: JSON, key: String, run id: Int, of target: PanelTarget, done: (() -> Void)? = nil) {
        guard working == nil else { return }
        working = key
        notice = nil
        var command = target.request
        command["server_id"] = target.serverID
        command["run_id"] = id
        command["action"] = action
        let shown = runKey
        store?.core.send("workflow_run_action", command, read: { answer in
            (answer.string("title"), ActionRunPage(json: answer.object("page") ?? [:]))
        }) { [weak self] result in
            guard let self else { return }
            self.working = nil
            switch result {
            case .success(let (title, page)):
                if self.runKey == shown, self.run.value?.id == page.id { self.show(page) }
                self.say(PullRequestNotice(text: title, failed: false))
                done?()
            case .failure(let error):
                self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// What worked goes away by itself; what failed stays until it is closed.
    private func say(_ notice: PullRequestNotice) {
        self.notice = notice
        guard !notice.failed else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in
            if self?.notice == notice { self?.notice = nil }
        }
    }

    func dismissNotice() {
        notice = nil
    }
}
