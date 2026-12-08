import SwiftUI

/// The repository's latest runs of GitHub Actions, the newest first, to open one in a tab of its own.
struct ActionsListSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    @AppStorage("actions.thisBranch") private var thisBranch = false
    @AppStorage("actions.state") private var state = ""
    @State private var search = ""
    @State private var asked = 0

    private static let states = [
        ("", "All"), ("in_progress", "In Progress"), ("queued", "Queued"), ("success", "Success"), ("failure", "Failure"),
        ("cancelled", "Cancelled"),
    ]

    private struct Trigger: Equatable {
        let target: PanelTarget
        let workflow: Int?
        let thisBranch: Bool
        let state: String
        let asked: Int
    }

    var body: some View {
        let actions = store.rightPanel.actions
        let workflow = actions.workflow(of: target)
        VStack(spacing: 0) {
            PanelBar(leadsWithButton: true) { bar(workflow) }
            if let notice = actions.notice {
                PullRequestNoticeBar(notice: notice, dismiss: actions.dismissNotice)
            }
            if let reason = store.actionsUnavailable {
                PanelMessage(text: reason)
            } else {
                content
                    .panelTask(id: Trigger(target: target, workflow: workflow, thisBranch: thisBranch, state: state, asked: asked)) {
                        while !Task.isCancelled {
                            actions.loadList(of: target, workflow: workflow, thisBranch: thisBranch, state: state.isEmpty ? nil : state)
                            try? await Task.sleep(for: .seconds(actions.listRuns ? 10 : 30))
                        }
                    }
            }
        }
    }

    @ViewBuilder
    private func bar(_ workflow: Int?) -> some View {
        let actions = store.rightPanel.actions
        let workflows = actions.list.value?.workflows ?? []
        ActionMenu(workflows.first { $0.id == workflow }?.name ?? "All Workflows", help: "Which workflow's runs to show") {
            Toggle("All Workflows", isOn: Binding { workflow == nil } set: { _ in actions.choose(nil, for: target) })
            ForEach(workflows) { choice in
                Toggle(choice.name, isOn: Binding { workflow == choice.id } set: { _ in actions.choose(choice.id, for: target) })
            }
        }
        Spacer(minLength: 4)
        InputField("Search", text: $search, icon: .search, clearable: true)
            .frame(maxWidth: 180)
        HStack(spacing: 0) {
            ActionMenu(icon: .listFilter, help: "Which runs to show", margin: .beside(trailing: panelBarGap)) {
                Toggle("This Branch", isOn: $thisBranch)
                Divider()
                ForEach(Self.states, id: \.0) { choice in
                    Toggle(choice.1, isOn: Binding { state == choice.0 } set: { _ in state = choice.0 })
                }
            }
            ActionButton(icon: .rotateCw, help: "Read the runs again", pending: actions.readingList) { asked += 1 }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch store.rightPanel.actions.list {
        case .loading:
            PanelLoading()
        case .failed(let message):
            PanelMessage(text: message, failed: true)
        case .ready(let list):
            let shown = filtered(list.rows)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    Text(list.branch.map { "\(list.total) on \($0)" } ?? list.total)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .padding(.horizontal, 10)
                        .padding(.bottom, 4)
                    if shown.isEmpty {
                        Text(search.isEmpty ? "No workflow runs." : "None match “\(search)”.")
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 40)
                    }
                    ForEach(shown) { row in
                        ActionRunListRow(row: row, target: target) { asked += 1 }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.top, 10 - panelRowMargin.top)
                .padding(.bottom, panelEndRoom - panelRowMargin.bottom)
            }
        }
    }

    private func filtered(_ rows: [ActionRunRow]) -> [ActionRunRow] {
        let words = search.trimmingCharacters(in: .whitespaces).lowercased()
        guard !words.isEmpty else { return rows }
        return rows.filter { "\($0.title) \($0.byline) \($0.branch)".lowercased().contains(words) }
    }
}

private struct ActionRunListRow: View {
    @Environment(AppStore.self) private var store
    let row: ActionRunRow
    let target: PanelTarget
    /// Called once an action on the run worked, to read the list again.
    let acted: () -> Void

    var body: some View {
        let actions = store.rightPanel.actions
        Button {
            store.rightPanel.open(row.tab)
        } label: {
            HStack(alignment: .top, spacing: 10) {
                ActionStateIcon(state: row.state, tone: row.tone)
                    .frame(height: scaled(18))
                    .tooltip(row.label)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(row.title)
                            .font(.ui(.sm, weight: .medium))
                            .foregroundStyle(Color.themeForeground)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        Spacer(minLength: 4)
                        BranchName(name: row.branch, selectable: false)
                            .frame(maxWidth: 140, alignment: .trailing)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                    Group {
                        Text(row.byline)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        HStack(spacing: 0) {
                            RunFact(symbol: .timer, text: row.duration)
                            Spacer(minLength: 24)
                            RunFact(symbol: .calendar, text: ActionsTime.ago(row.at))
                        }
                        .padding(.top, 3)
                    }
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .contextMenu {
            if row.canCancel {
                Button("Cancel Run") { actions.act(["kind": "cancel"], key: "list", run: row.id, of: target, done: acted) }
            }
            if row.canRerun {
                Button("Run Again") { actions.act(["kind": "rerun"], key: "list", run: row.id, of: target, done: acted) }
            }
            if let url = row.url {
                Divider()
                Button("Open on GitHub") { Platform.open(url) }
                Button("Copy Link") { Platform.copy(url.absoluteString) }
            }
        }
    }
}

/// When a run started or how long it took, after its symbol.
private struct RunFact: View {
    let symbol: Symbol
    let text: String

    var body: some View {
        HStack(spacing: 4) {
            Image(symbol, size: .xs)
            Text(text)
                .lineLimit(1)
        }
        .fixedSize()
    }
}

enum ActionsTime {
    /// "5m ago", or "just now".
    static func ago(_ at: Double) -> String {
        let ago = Time.ago(at)
        return ago == "now" ? "just now" : "\(ago) ago"
    }
}

/// Where a run, a job or a step is, in its colour: a slow spinner while it runs.
struct ActionStateIcon: View {
    let state: ActionState
    let tone: PullRequestPage.Tone
    var size: IconSize = .md

    var body: some View {
        if state == .running {
            Spinner(size: size, slow: true)
                .foregroundStyle(tone.color)
        } else {
            Image(state.symbol, size: size)
                .foregroundStyle(tone == .neutral ? Color.themeMutedStrongerForeground : tone.color)
        }
    }
}

/// One run of GitHub Actions: where it stands, its jobs with their steps, what each step printed,
/// and what it kept.
struct ActionRunSurface: View {
    @Environment(AppStore.self) private var store
    let target: PanelTarget
    let id: Int
    @State private var asked = 0

    var body: some View {
        let actions = store.rightPanel.actions
        let page = actions.run.value.flatMap { $0.id == id ? $0 : nil }
        VStack(spacing: 0) {
            PanelBar { bar(page) }
            if let notice = actions.notice {
                PullRequestNoticeBar(notice: notice, dismiss: actions.dismissNotice)
            }
            if let reason = store.actionsUnavailable {
                PanelMessage(text: reason)
            } else {
                content(page)
                    .panelTask(id: PanelTrigger(target: target, path: String(id), version: store.workspaceVersion, asked: asked)) {
                        while !Task.isCancelled {
                            actions.loadRun(id, of: target)
                            let finished = actions.run.value?.state.finished ?? false
                            try? await Task.sleep(for: .seconds(finished ? 60 : 10))
                        }
                    }
            }
        }
    }

    @ViewBuilder
    private func bar(_ page: ActionRunPage?) -> some View {
        let actions = store.rightPanel.actions
        if let page {
            ActionStateIcon(state: page.state, tone: page.tone, size: .sm)
            Text(verbatim: "#\(page.number)")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .monospacedDigit()
                .padding(.leading, 2)
        } else {
            Text("Run")
                .font(.ui(.xs, weight: .medium))
                .foregroundStyle(Color.themeForeground)
        }
        Spacer(minLength: 4)
        HStack(spacing: 0) {
            if let page, page.canCancel {
                ActionButton("Cancel", variant: .danger, pending: actions.working == "cancel", margin: .beside(trailing: 6)) {
                    actions.act(["kind": "cancel"], key: "cancel", run: id, of: target)
                }
                .disabled(actions.working != nil)
            }
            if let page, page.canRerun {
                ActionMenu("Run Again", pending: actions.working == "rerun", margin: .beside(trailing: 6)) {
                    Button("All Jobs") { actions.act(["kind": "rerun"], key: "rerun", run: id, of: target) }
                    if page.canRerunFailed {
                        Button("Failed Jobs") { actions.act(["kind": "rerun_failed"], key: "rerun", run: id, of: target) }
                    }
                }
                .disabled(actions.working != nil)
            }
            if let url = page?.url {
                ActionButton(icon: .squareArrowOutUpRight, help: "Open on GitHub", margin: .beside(trailing: panelBarGap)) { Platform.open(url) }
            }
            ActionButton(icon: .rotateCw, help: "Read the run again", pending: actions.readingRun) { asked += 1 }
        }
    }

    @ViewBuilder
    private func content(_ page: ActionRunPage?) -> some View {
        switch store.rightPanel.actions.run {
        case .failed(let message) where page == nil:
            PanelMessage(text: message, failed: true)
        default:
            if let page {
                ActionRunPageView(page: page, target: target)
            } else {
                PanelLoading()
            }
        }
    }
}

private struct ActionRunPageView: View {
    @Environment(AppStore.self) private var store
    let page: ActionRunPage
    let target: PanelTarget
    @State private var openJobs: Set<Int> = []
    @State private var openSteps: Set<StepKey> = []
    /// The jobs and steps that start open have been opened.
    @State private var opened = false

    private struct StepKey: Hashable {
        let job: Int
        let step: Int
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                header
                    .padding(.bottom, 16)
                facts
                    .padding(.bottom, 20)
                title("Jobs")
                if let noJobs = page.noJobs {
                    Text(noJobs)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedForeground)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ForEach(page.jobs) { job in
                    jobRow(job)
                    if openJobs.contains(job.id) {
                        if let noSteps = job.noSteps {
                            logNote(noSteps)
                        }
                        ForEach(job.steps) { step in
                            stepRow(step, of: job)
                            if job.hasLog, openSteps.contains(StepKey(job: job.id, step: step.number)) {
                                log(of: step, in: job)
                            }
                        }
                    }
                }
                if !page.artifacts.isEmpty {
                    title("Artifacts")
                        .padding(.top, 20)
                    ForEach(page.artifacts) { artifact in
                        artifactRow(artifact)
                    }
                }
            }
            .padding([.horizontal, .top], 14)
            .padding(.bottom, panelEndRoom)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear(perform: openFailures)
    }

    /// A failed job starts open on the step that failed, as GitHub shows it.
    private func openFailures() {
        guard !opened else { return }
        opened = true
        for job in page.jobs where job.state == .failure || job.state == .timedOut {
            openJobs.insert(job.id)
            for step in job.steps where step.state == .failure || step.state == .timedOut {
                openSteps.insert(StepKey(job: job.id, step: step.number))
            }
        }
    }

    // MARK: Header

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(page.title)
                .font(.ui(.lg, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Chip(page.label, picture: AnyView(ActionStateIcon(state: page.state, tone: page.tone, size: .sm)), tone: page.tone.color)
                Text("\(page.trigger) \(ActionsTime.ago(page.at)) by \(page.actor)")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 6) {
                BranchName(name: page.branch)
                Chip(page.sha, icon: .gitCommitHorizontal, monospaced: true)
                    .textSelection(.enabled)
                Text([page.file, "on: \(page.event)", page.attempt].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .lineLimit(1)
            }
        }
    }

    private var facts: some View {
        HStack(alignment: .top, spacing: 0) {
            fact("Status", page.label, color: page.tone == .neutral ? Color.themeForeground : page.tone.color)
            fact("Total duration", page.duration ?? "–")
            fact("Artifacts", String(page.artifacts.count))
        }
        .padding(.vertical, 12)
        .box(in: RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
    }

    private func fact(_ name: String, _ value: String, color: Color = Color.themeForeground) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(name)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
            Text(value)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(color)
                .monospacedDigit()
        }
        .padding(.horizontal, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func title(_ text: String) -> some View {
        Text(text)
            .font(.ui(.sm, weight: .semibold))
            .foregroundStyle(Color.themeForeground)
            .padding(.bottom, 6)
    }

    // MARK: Jobs

    private func jobRow(_ job: ActionRunPage.Job) -> some View {
        let actions = store.rightPanel.actions
        let open = openJobs.contains(job.id)
        return Button {
            if open { openJobs.remove(job.id) } else { openJobs.insert(job.id) }
        } label: {
            HStack(spacing: 8) {
                Chevron(open: open)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                ActionStateIcon(state: job.state, tone: job.tone)
                    .tooltip(job.label)
                Text(job.name)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 6)
                if let fix = job.fix {
                    ActionButton("Fix", help: "Have the agent fix it", variant: .link, size: .small) { store.handOff(fix) }
                }
                if let duration = job.duration {
                    Text(duration)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .monospacedDigit()
                }
            }
            .padding(.horizontal, 8)
            .frame(minHeight: pressable(32))
            .padding(panelRowMargin)
        }
        .buttonStyle(.highlight(inset: panelRowMargin))
        .contextMenu {
            if job.canRerun {
                Button("Run Job Again") {
                    actions.act(["kind": "rerun_job", "job_id": job.id], key: "rerun", run: page.id, of: target)
                }
            }
            if let url = job.url {
                Button("Open on GitHub") { Platform.open(url) }
            }
        }
    }

    @ViewBuilder
    private func stepRow(_ step: ActionRunPage.Step, of job: ActionRunPage.Job) -> some View {
        let key = StepKey(job: job.id, step: step.number)
        let open = openSteps.contains(key)
        let label = HStack(spacing: 8) {
            Chevron(open: open)
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .opacity(job.hasLog ? 1 : 0)
            ActionStateIcon(state: step.state, tone: step.tone, size: .sm)
            Text(verbatim: "\(step.number)")
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .monospacedDigit()
            Text(step.name)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 6)
            if let duration = step.duration {
                Text(duration)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .monospacedDigit()
            }
        }
        .padding(.leading, 30)
        .padding(.trailing, 8)
        .frame(minHeight: pressable(26))
        .padding(panelRowMargin)
        if job.hasLog {
            Button {
                if open {
                    openSteps.remove(key)
                } else {
                    openSteps.insert(key)
                }
            } label: {
                label
            }
            .buttonStyle(.highlight(inset: panelRowMargin))
        } else {
            label
        }
    }

    // MARK: Logs

    @ViewBuilder
    private func log(of step: ActionRunPage.Step, in job: ActionRunPage.Job) -> some View {
        let actions = store.rightPanel.actions
        Group {
            switch actions.logs[job.id] {
            case .ready(let log):
                let lines = log.steps[step.number] ?? []
                if log.truncated, step.number == job.steps.first?.number {
                    logNote("Only the end of this log is shown.")
                }
                if lines.isEmpty {
                    logNote("This step printed nothing.")
                }
                ForEach(lines) { line in
                    LogLineRow(line: line, first: line.id == 1, last: line.id == lines.count)
                }
            case .failed(let message):
                logNote(message)
            case .loading, nil:
                Spinner(size: ControlSize.small.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 56)
                    .padding(.vertical, 6)
            }
        }
        .task { actions.loadLog(job: job.id, of: target) }
    }

    private func logNote(_ text: String) -> some View {
        Text(text)
            .font(.ui(.xs))
            .foregroundStyle(Color.themeMutedForeground)
            .padding(.leading, 56)
            .padding(.vertical, 4)
    }

    private func artifactRow(_ artifact: ActionRunPage.Artifact) -> some View {
        HStack(spacing: 8) {
            Image(.file, size: .sm)
                .foregroundStyle(Color.themeMutedForeground)
            Text(artifact.name)
                .font(.ui(.xs))
                .foregroundStyle(artifact.expired ? Color.themeMutedForeground : Color.themeForeground)
                .lineLimit(1)
            Spacer(minLength: 6)
            Text(artifact.expired ? "Expired" : artifact.size)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedStrongerForeground)
        }
        .padding(.horizontal, 8)
        .frame(minHeight: pressable(26))
    }
}

/// One line a step printed, after its number.
private struct LogLineRow: View {
    /// The room above the log's first line and under its last.
    private static let edge: CGFloat = 8
    let line: JobLog.Line
    let first: Bool
    let last: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(verbatim: "\(line.id)")
                .foregroundStyle(Color.themeMutedStrongestForeground)
                .frame(minWidth: 26, alignment: .trailing)
            Text(line.text)
                .fontWeight(line.kind == .group ? .semibold : .regular)
                .foregroundStyle(color)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(Font(Theme.codeFont))
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 22)
        .padding(.trailing, 8)
        .padding(.vertical, 1)
        .padding(.top, first ? Self.edge : 0)
        .padding(.bottom, last ? Self.edge : 0)
        .background(
            UnevenRoundedRectangle(
                topLeadingRadius: first ? Radius.md : 0, bottomLeadingRadius: last ? Radius.md : 0,
                bottomTrailingRadius: last ? Radius.md : 0, topTrailingRadius: first ? Radius.md : 0, style: .continuous
            )
            .fill(Color.themeBackgroundSecondary))
    }

    private var color: Color {
        switch line.kind {
        case .error: Color.themeDestructive
        case .warning: Color.themeWarning
        case .notice: Color.themePrimary
        case .command, .debug: Color.themeMutedForeground
        case .plain, .group: Color.themeForeground
        }
    }
}
