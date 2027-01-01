import SwiftUI

/// What the Gateway page says, on both clients.
enum GatewayText {
    static let absent = "Runs on a machine that is always on"
    /// What each page of the gateway says it does with it.
    static let agentCaption = "Holds your Claude Code and Codex accounts. Every server's Gateway accounts use them."
    static let mcpCaption = "Signs in to each MCP server once. Every agent on every server and account gets its tools."
    /// What an account's switch says on a phone, where it has a row of its own.
    static let inRotation = "In rotation"
    static let rotation = "The gateway can use this account"
    /// How many requests "Capture the next" captures.
    static let captureNext = 20
    /// How many threads the capture menu offers.
    static let captureThreads = 12

    /// What the gateway runs, as its add sheet says.
    static let image = "ghcr.io/motileapp/motile-gateway:latest"

    /// How the user updates the gateway, which Motile can't: it runs where they deployed it.
    static let updateHow = "Motile can't update a gateway you deployed. Redeploy it with the newest image:"
    static let upToDate = "Your gateway is up to date."

    static func releaseNotes(_ latest: String) -> URL? {
        URL(string: "https://github.com/motileapp/motile/releases/tag/v\(latest)")
    }

    static func accounts(of agent: Agent) -> String { "\(agent.name) Accounts" }
    static func addAccount(of agent: Agent) -> String { "Add \(agent.name) Account" }
}

extension GatewayState {
    /// Its version, and whether a newer one is out: "v0.1.267 · v0.1.300 is available".
    func versionText(latest: String?) -> String? {
        guard let version else { return nil }
        guard let latest else { return "v\(version)" }
        guard behind(latest) else { return "v\(version) · Up to date" }
        return "v\(version) · v\(latest) is available"
    }
}

extension GatewayAccount.Status {
    var tone: Color? {
        switch self {
        case .signInAgain: .themeWarning
        case .resting: .themePending
        case .ready, .off: nil
        }
    }
}

extension GatewayState {
    /// The page's search targets for each agent's accounts.
    static func accountsID(of agent: Agent) -> String {
        agent == .claude ? "gateway-accounts" : "gateway-accounts-\(agent.rawValue)"
    }
}

/// An account's agent and name, and under it how it stands, who is signed in, its plan and the threads
/// on it.
struct GatewayAccountLabel: View {
    @Environment(\.settingsItemLit) private var lit
    let account: GatewayAccount

    /// The badges stand beside the name and keep their width: the name is cut short instead.
    /// "Next" keeps its place while it is hidden, so that it never moves what is around it.
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                AgentIcon(agent: account.agent, size: .md)
                name
                chips(on: Self.titleLine)
                    .fixedSize(horizontal: true, vertical: false)
            }
            description
        }
    }

    private var name: some View {
        Text(account.name)
            .font(Self.titleFont)
            .foundTitle(lit)
            .lineLimit(1)
    }

    /// The badges, standing past the line above and below so that they never make it taller.
    private func chips(on line: CGFloat) -> some View {
        HStack(spacing: 6) {
            if let status = account.statusText {
                Chip(status, tone: account.status.tone, muted: account.status.tone == nil, compact: true)
            }
            Chip("Next", tone: .themePrimary, compact: true)
                .opacity(account.next ? 1 : 0)
                .accessibilityHidden(!account.next)
        }
        .onLine(line)
    }

    @ViewBuilder private var description: some View {
        if let description = account.description {
            Text(description)
                .font(Self.descriptionFont)
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(1)
        }
    }

    #if os(macOS)
    private static let titleFont = Font.ui(.sm, weight: .medium)
    private static let descriptionFont = Font.ui(.xs)
    private static let titleLine = PlatformFont.ui(.sm, weight: .medium).textLineHeight
    #else
    private static let titleFont = Font.body
    private static let descriptionFont = Font.footnote
    private static let titleLine = UIFont.preferredFont(forTextStyle: .body).textLineHeight
    #endif
}

/// What to do with an account: rename it, set its priority among its agent's `count`, sign it in
/// again, remove it.
struct GatewayAccountActions: View {
    @Environment(AppStore.self) private var store
    let account: GatewayAccount
    let count: Int
    let rename: () -> Void
    let remove: () -> Void

    var body: some View {
        MenuItem("Rename Account", symbol: .pencil, action: rename)
        Menu {
            ForEach(1...max(count, account.priority + 1), id: \.self) { number in
                Toggle("Priority \(number)", isOn: Binding { account.priority == number - 1 } set: { _ in
                    store.setGatewayAccountPriority(account, to: number - 1)
                })
            }
        } label: {
            Label(account.priorityText, symbol: .listFilter)
        }
        MenuItem("Sign In Again", symbol: .circleUser) { store.startGatewaySignIn(account.agent, again: account.id) }
        Divider()
        MenuItem("Remove Account", symbol: .trash2, role: .destructive, action: remove)
    }
}

/// The threads whose every request the gateway can capture: the active ones of the account's servers.
struct GatewayCaptureThreads: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        let threads = store.listedThreads.filter { !store.isRemoved($0.serverID) }.prefix(GatewayText.captureThreads)
        if threads.isEmpty {
            Text("No thread is working")
        }
        ForEach(threads) { thread in
            Button(thread.title) { store.setGatewayCapture(.thread(server: thread.serverID, thread: thread.id)) }
        }
    }
}

/// A request the gateway passed on: when, for which thread, how long it took and how it ended, what
/// it carried, and why it failed.
struct GatewayLogRowView: View {
    let row: GatewayLogRow

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                #if os(macOS)
                HStack(spacing: 8) {
                    time
                    place.frame(maxWidth: .infinity, alignment: .leading)
                    latency
                    status
                }
                #else
                HStack(spacing: 8) {
                    time
                    latency.frame(maxWidth: .infinity, alignment: .leading)
                    status
                }
                place
                #endif
                Text(dotted: row.details)
                    .font(.ui(.xs, design: .monospaced))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
                if let error = row.error {
                    Text(error)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeWarning)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if row.captured {
                Image(.chevronRight, size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .contentShape(Rectangle())
    }

    private var time: some View {
        Text(row.time)
            .font(.ui(.xs))
            .monospacedDigit()
            .foregroundStyle(Color.themeMutedForeground)
    }

    private var place: some View {
        Text(dotted: "\(row.server) · \(row.thread)")
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
    }

    private var latency: some View {
        Text(row.latency)
            .font(.ui(.xs))
            .monospacedDigit()
            .foregroundStyle(Color.themeMutedForeground)
    }

    private var status: some View {
        Chip("\(row.status)", tone: row.ok ? nil : .themeWarning, monospaced: true)
    }
}

extension GatewayLog {
    /// Said where the log has no rows.
    var emptyText: String? {
        guard rows.isEmpty, !loading else { return nil }
        if let error { return error }
        return errorsOnly ? "No errors" : "No requests yet"
    }
}

/// How to run a new gateway and the command that links it to the account. It watches the account,
/// and closes once a gateway other than `replacing` joins it.
struct GatewayAddSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    @State private var enroll: Loaded<GatewayEnroll> = .loading
    @State private var pending = false
    @State private var replacing: String?

    init(replacing: String?) {
        _replacing = State(initialValue: replacing)
    }

    private var joined: Bool { store.gateway.exists && store.gateway.key != replacing }
    private var title: String { replacing == nil ? "Add Gateway" : "Replace Your Gateway" }

    var body: some View {
        content
            .onAppear {
                store.watchAccount(true)
                makeCode()
            }
            .onDisappear { store.watchAccount(false) }
            .onChange(of: joined) {
                guard joined else { return }
                close()
            }
    }

    private func makeCode() {
        guard !pending else { return }
        pending = true
        store.addGateway { result in
            pending = false
            switch result {
            case .success(let made): enroll = .ready(made)
            case .failure(let error): enroll = .failed(error.message)
            }
        }
    }

    /// How long the code still works while the gateway is awaited, or the way to a new one.
    private var status: some View {
        TimelineView(.periodic(from: Time.nextSecond, by: 1)) { context in
            status(at: context.date)
        }
    }

    @ViewBuilder private func status(at date: Date) -> some View {
        if let enroll = enroll.value {
            if enroll.isExpired(at: date) {
                HStack(spacing: 10) {
                    Text("The code has expired")
                        .font(.ui(.sm))
                        .foregroundStyle(Color.themeMutedForeground)
                    ActionButton("New Code", pending: pending) { makeCode() }
                }
            } else {
                HStack(spacing: 8) {
                    Spinner(size: .md)
                    Text(replacing == nil ? "Waiting for your gateway" : "Waiting for your new gateway")
                        .font(.ui(.sm))
                    Text(enroll.timeLeft(at: date))
                        .font(.ui(.xs))
                        .monospacedDigit()
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                .foregroundStyle(Color.themeMutedForeground)
            }
        }
    }

    private var failure: String? {
        guard case .failed(let message) = enroll else { return nil }
        return message
    }

    #if os(macOS)
    private var content: some View {
        ViewThatFits(in: .vertical) {
            form
            ScrollView { form }
        }
        .frame(width: 540)
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .font(.ui(.lg, weight: .semibold))
            if let enroll = enroll.value {
                steps(enroll)
            } else if let failure {
                Text(failure)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeDestructive)
                    .fixedSize(horizontal: false, vertical: true)
                ActionButton("Try Again", pending: pending) { makeCode() }
            } else {
                Spinner()
                    .foregroundStyle(Color.themeMutedForeground)
                    .frame(maxWidth: .infinity, minHeight: 120)
            }
            HStack {
                Spacer()
                ActionButton("Cancel", variant: .ghost) { close() }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .padding(20)
    }

    private func steps(_ enroll: GatewayEnroll) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(enroll.steps.enumerated()), id: \.offset) { index, step in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(index + 1).")
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                            .frame(width: 16, alignment: .leading)
                        Text(step)
                            .foregroundStyle(Color.themeMutedForeground)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .font(.ui(.sm))
                }
            }
            CommandBox(command: enroll.command, spans: enroll.spans)
            status.padding(.horizontal, 4)
        }
    }
    #else
    private var content: some View {
        NavigationStack {
            SettingsList {
                Section {
                    if enroll.value != nil {
                        status
                    } else if failure == nil {
                        Spinner(size: .xl)
                            .foregroundStyle(Color.themeMutedForeground)
                            .frame(maxWidth: .infinity)
                    } else {
                        Button("Try Again") { makeCode() }
                            .disabled(pending)
                    }
                } footer: {
                    if let failure {
                        Text(failure).foregroundStyle(Color.themeDestructive)
                    }
                }
                if let enroll = enroll.value {
                    Section("Steps") {
                        ForEach(Array(enroll.steps.enumerated()), id: \.offset) { index, step in
                            HStack(alignment: .firstTextBaseline, spacing: 12) {
                                Text("\(index + 1)")
                                    .monospacedDigit()
                                    .foregroundStyle(Color.themeMutedForeground)
                                Text(step)
                                    .foregroundStyle(Color.themeForeground)
                            }
                        }
                    }
                    Section("Command") {
                        CommandBox(command: enroll.command, spans: enroll.spans)
                            .listRowInsets(EdgeInsets())
                            .listRowBackground(Color.clear)
                    }
                }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
            }
        }
        .presentationDragIndicator(.visible)
    }
    #endif
}

/// How to update the gateway to `latest`. Motile can't: the user deployed it, where Motile doesn't
/// reach, so this says how, as the add sheet said how to run it.
struct GatewayUpdateSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let latest: String

    private var upToDate: Bool { !store.gateway.behind(latest) }

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Update Your Gateway")
                .font(.ui(.lg, weight: .semibold))
            Text(upToDate ? GatewayText.upToDate : GatewayText.updateHow)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
            if !upToDate {
                CommandBox(command: GatewayText.image)
            }
            HStack {
                if let notes = GatewayText.releaseNotes(latest) {
                    ActionButton("What's New in v\(latest)", icon: .squareArrowOutUpRight, variant: .ghost) { Platform.open(notes) }
                }
                Spacer()
                ActionButton("Done", variant: .primary) { close() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 540)
    }
    #else
    var body: some View {
        NavigationStack {
            SettingsList {
                Section {
                    Text(upToDate ? GatewayText.upToDate : GatewayText.updateHow)
                        .foregroundStyle(Color.themeForeground)
                }
                if !upToDate {
                    Section {
                        CommandBox(command: GatewayText.image)
                            .listRowInsets(EdgeInsets())
                            .listRowBackground(Color.clear)
                    }
                }
                if let notes = GatewayText.releaseNotes(latest) {
                    Section {
                        Button { Platform.open(notes) } label: {
                            SettingsActionLabel("What's New in v\(latest)", symbol: .squareArrowOutUpRight)
                        }
                    }
                }
            }
            .navigationTitle("Update Your Gateway")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
            }
        }
        .presentationDetents([.medium])
        .presentationDragIndicator(.visible)
    }
    #endif
}

/// An account's sign-in on the gateway, as the core says it goes: Claude's page shows a code to paste
/// here, Codex's takes the code shown here and adds the account once the user approves it. Closing
/// it drops the sign-in.
struct GatewaySignInSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    @State private var code = ""
    @FocusState private var codeFocused: Bool

    private var canFinish: Bool {
        guard let signIn = store.gateway.signIn else { return false }
        return signIn.needsCode && !signIn.waiting && !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func finish() {
        guard canFinish else { return }
        store.finishGatewaySignIn(code: code)
    }

    /// Codex's sign-in is over once it fails, and starts again; Claude's waits for another code.
    private func startsAgain(_ signIn: GatewaySignIn) -> Bool {
        signIn.error != nil && !signIn.needsCode
    }

    private func userCode(_ userCode: String) -> some View {
        HStack(spacing: 10) {
            Text(userCode)
                .font(.ui(.xxl, weight: .semibold, design: .monospaced))
                .foregroundStyle(Color.themeForeground)
                .textSelection(.enabled)
            CopyButton(help: "Copy the code") { Platform.copy(userCode) }
        }
        .frame(maxWidth: .infinity)
    }

    private var waiting: some View {
        HStack(spacing: 8) {
            Spinner(size: .md)
            Text("Waiting for you to approve it")
                .font(.ui(.sm))
        }
        .foregroundStyle(Color.themeMutedForeground)
    }

    /// What to do, the link, and the code: the same on every system.
    @ViewBuilder private func steps(_ signIn: GatewaySignIn) -> some View {
        Text(signIn.text)
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForeground)
            .fixedSize(horizontal: false, vertical: true)
        if let url = signIn.url {
            CommandBox(command: url.absoluteString, link: url)
        }
        if let user = signIn.userCode {
            userCode(user).padding(.vertical, 6)
        }
        if signIn.needsCode {
            HStack(spacing: 6) {
                InputField("Paste the code", text: $code, monospaced: true, focus: $codeFocused)
                    .onReturn(finish)
                    .onAppear { codeFocused = true }
                ActionButton("Sign In", variant: .primary, pending: signIn.waiting, action: finish)
                    .disabled(!canFinish && !signIn.waiting)
            }
        } else if signIn.waiting && signIn.error == nil {
            waiting
        }
        if let error = signIn.error {
            Text(error)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeDestructive)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let signIn = store.gateway.signIn {
                VStack(alignment: .leading, spacing: 2) {
                    Text(signIn.title)
                        .font(.ui(.lg, weight: .semibold))
                    if let account = signIn.account {
                        Text(account)
                            .font(.ui(.sm))
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
                steps(signIn)
                HStack(spacing: 0) {
                    Spacer()
                    ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: startsAgain(signIn) ? 4 : 0)) { close() }
                        .keyboardShortcut(.cancelAction)
                    if startsAgain(signIn) {
                        ActionButton("Start Again", variant: .primary, pending: store.gatewaySignInStarting != nil, margin: .beside(leading: 4)) {
                            store.startGatewaySignIn(signIn.agent, again: signIn.again)
                        }
                    }
                }
            }
        }
        .padding(20)
        .frame(width: 460)
    }
    #else
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let signIn = store.gateway.signIn {
                        steps(signIn)
                        if startsAgain(signIn) {
                            ActionButton("Start Again", variant: .primary, pending: store.gatewaySignInStarting != nil, fills: true) {
                                store.startGatewaySignIn(signIn.agent, again: signIn.again)
                            }
                        }
                    }
                }
                .padding(20)
            }
            .navigationTitle(store.gateway.signIn?.title ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
                if let signIn = store.gateway.signIn, let account = signIn.account {
                    ToolbarItem(placement: .principal) { title(signIn.title, account: account) }
                }
            }
        }
        .presentationDragIndicator(.visible)
    }

    private func title(_ title: String, account: String) -> some View {
        VStack(spacing: 1) {
            Text(title)
                .font(.ui(.lg, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
            Text(account)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
        }
        .lineLimit(1)
    }
    #endif
}

/// A captured request in full: its request or its response, each its headers then its body, in
/// the code view, which draws only the lines on screen.
struct GatewayCapturedSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let entry: Int
    @State private var captured: Loaded<GatewayCaptured?> = .loading
    @State private var response = false

    private var tabs: some View {
        Segmented([("Request", false), ("Response", true)], selection: $response)
    }

    @ViewBuilder private var document: some View {
        switch captured {
        case .loading:
            Spinner()
                .foregroundStyle(Color.themeMutedForeground)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed(let message):
            note(message, color: .themeDestructive)
        case .ready(nil):
            note("Your gateway no longer has this request", color: .themeMutedForeground)
        case .ready(let captured?):
            CodePane(document: response ? captured.response : captured.request)
        }
    }

    private func note(_ text: String, color: Color) -> some View {
        Text(text)
            .font(.ui(.sm))
            .foregroundStyle(color)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder private var summary: some View {
        if let row = captured.value??.row {
            Text(dotted: row.summary)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(1)
        }
    }

    private func load() {
        store.loadGatewayCaptured(entry) { result in
            switch result {
            case .success(let request): captured = .ready(request)
            case .failure(let error): captured = .failed(error.message)
            }
        }
    }

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Text("Captured Request")
                    .font(.ui(.lg, weight: .semibold))
                Spacer()
                tabs
            }
            summary
            document
                .frame(height: 560)
                .clipShape(RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
                .overlay { RoundedRectangle(cornerRadius: Radius.md, style: .continuous).strokeBorder(Color.themeBorder, lineWidth: 1) }
            HStack {
                Spacer()
                ActionButton("Done", variant: .primary) { close() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 820)
        .onAppear(perform: load)
    }
    #else
    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 10) {
                tabs
                summary
                document
            }
            .padding(.top, 8)
            .padding(.horizontal, 16)
            .background(Color.themeBackground.ignoresSafeArea())
            .navigationTitle("Captured Request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
            }
        }
        .presentationDragIndicator(.visible)
        .onAppear(perform: load)
    }
    #endif
}
