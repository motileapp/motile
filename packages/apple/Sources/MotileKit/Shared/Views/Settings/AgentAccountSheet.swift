import SwiftUI

/// An account the settings add or change, on its server.
struct EditedAccount: Identifiable {
    let server: Server
    let account: AgentAccount
    /// Opened to sign the account in, which starts at once.
    var signsIn = false

    var id: String { "\(server.id)/\(account.id)" }
}

/// An account of an agent to add or change: its name, the folder its sign-in is kept in, and the
/// variables its agent is given, with the way to sign it in.
struct AgentAccountSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let server: Server
    private let opened: AgentAccount
    private let startsSignIn: Bool
    @State private var account: AgentAccount
    @State private var signIn: AccountSignIn
    @State private var providers: AccountProviders
    /// The account as signing in saved it, until something else changes.
    @State private var savedBySignIn: AgentAccount?
    @State private var variables: [EditedVariable]
    @State private var saving = false
    @State private var suggestedFolder = ""
    @State private var copied = false
    @State private var copies = 0

    init(server: Server, account: AgentAccount, signsIn: Bool = false) {
        self.server = server
        opened = account
        startsSignIn = signsIn
        let signIn = AccountSignIn()
        _signIn = State(initialValue: signIn)
        _providers = State(initialValue: AccountProviders(signIn: signIn))
        _account = State(initialValue: account)
        _variables = State(initialValue: account.variables.map { EditedVariable(variable: $0) })
    }

    private var installed: [Agent] { Agent.allCases.filter { server.agents[$0] != nil } }
    private var isNew: Bool { account.id.isEmpty }
    private var title: String {
        #if os(macOS)
        isNew ? "New Account on \(server.shortName)" : "\(account.agent.name) Account on \(server.shortName)"
        #else
        isNew ? "New Account" : "\(account.agent.name) Account"
        #endif
    }
    private var canSave: Bool { !account.name.trimmingCharacters(in: .whitespaces).isEmpty }
    /// Signing in saved everything the form has, so there is nothing left to save or to throw away.
    private var savedAsIs: Bool { savedBySignIn == edited }
    private var canSubmit: Bool { savedAsIs || (canSave && !saving) }

    /// The account as the form has it.
    private var edited: AgentAccount {
        var edited = account
        edited.variables = variables.map(\.variable).filter { !$0.name.trimmingCharacters(in: .whitespaces).isEmpty }
        if edited.agent != .codex { edited.sharesSessions = false }
        return edited
    }

    /// The agent signs in here, unless the server is too old for it: then with a command.
    private var signsInHere: Bool { server.signsIn(account.agent) }
    /// It signs in to the providers it lists, not to one of its own.
    private var signsInToProviders: Bool { account.agent == .opencode && signsInHere }
    private var folderCaption: String {
        "Where its sign-in is kept, as \(account.folderVariable). Empty for \(account.usualFolder)."
    }
    /// Who is signed in to the folder the form has, as far as is known.
    private var signedInAs: String? {
        if case .signedIn(let who) = signIn.step { return who }
        return account.folder == opened.folder ? opened.signedInAs : nil
    }

    private var signInCaption: String {
        if !signsInToProviders, let waiting = signIn.waitingCaption { return waiting }
        if savedAsIs { return "Signing in saved the account." }
        return "Opens \(AccountSignIn.page(of: account.agent)). Signing in saves the account on \(server.shortName)."
    }

    var body: some View {
        content
            .signsInToProviders(providers, shown: signsInToProviders, actions: providerActions)
            .task(id: providersKey) { await listProviders() }
            .onChange(of: account.name) { suggestFolder() }
            .onChange(of: account.agent) {
                signIn.cancel(in: store)
                suggestFolder()
            }
            .onChange(of: account.folder) { signIn.cancel(in: store) }
            .onAppear {
                guard startsSignIn, signsInHere, signIn.step == .idle else { return }
                guard !signsInToProviders else { return providers.add() }
                startSignIn()
            }
            .onDisappear { signIn.cancel(in: store) }
    }

    private func startSignIn() {
        let starting = edited
        signIn.start(starting, on: server, in: store) { id in saved(starting, as: id) }
    }

    private func finishSignIn() {
        let finishing = edited
        signIn.finish(finishing, in: store) { id in saved(finishing, as: id) }
    }

    private var providerActions: ProviderActions {
        ProviderActions(
            load: { providers.load(edited, on: server, in: store) },
            signOut: { providers.signOut(of: $0, edited, on: server, in: store) },
            start: {
                let starting = edited
                providers.start(starting, on: server, in: store) { id in saved(starting, as: id) }
            },
            finish: {
                let finishing = edited
                providers.finish(finishing, on: server, in: store) { id in saved(finishing, as: id) }
            }
        )
    }

    /// What says which sign-ins the providers' list is about, nil where there is none.
    private var providersKey: String? { signsInToProviders ? account.folder : nil }

    /// Lists the providers of the folder the form has, once it stands still.
    private func listProviders() async {
        guard signsInToProviders else { return }
        let first = providers.all == nil && providers.error == nil && account.folder == opened.folder
        providers.forget()
        if !first {
            guard (try? await Task.sleep(for: .milliseconds(400))) != nil else { return }
        }
        providers.load(edited, on: server, in: store)
    }

    private func saved(_ saved: AgentAccount, as id: String) {
        account.id = id
        var kept = saved
        kept.id = id
        savedBySignIn = kept
    }

    @ViewBuilder private var content: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 14) {
            Text(title)
                .font(.ui(.lg, weight: .semibold))
            form
            HStack(spacing: 0) {
                Spacer()
                if savedAsIs {
                    ActionButton("Done", variant: .primary) { close() }
                        .keyboardShortcut(.defaultAction)
                } else {
                    ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                        .keyboardShortcut(.cancelAction)
                    ActionButton("Save", variant: .primary, pending: saving, margin: .beside(leading: 4)) { save() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canSave)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
        #else
        NavigationStack(path: $providers.path) {
            SettingsList { listForm }
                .scrollDismissesKeyboard(.interactively)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
                    ToolbarItem(placement: .confirmationAction) {
                        if saving {
                            Spinner(size: .xl)
                        } else if savedAsIs {
                            Button("Done") { close() }
                        } else {
                            Button("Save") { save() }
                                .disabled(!canSave)
                        }
                    }
                }
                .providerPages(providers, canFinish: canSave, actions: providerActions)
        }
        .presentationDragIndicator(.visible)
        .interactiveDismissDisabled(saving || signIn.finishing)
        #endif
    }

    #if os(iOS)
    @ViewBuilder private var listForm: some View {
        if isNew && installed.count > 1 {
            Section {
                Picker("Agent", selection: $account.agent) {
                    ForEach(installed, id: \.self) { Text($0.name).tag($0) }
                }
            }
        }
        Section("Name") {
            TextField("Personal", text: $account.name)
                .onReturn(submitting: canSubmit, last: false, submit)
        }
        Section {
            TextField(account.usualFolder, text: $account.folder)
                .font(.system(.body, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onReturn(submitting: canSubmit, last: variables.isEmpty, submit)
        } header: {
            Text("Folder")
        } footer: {
            Text(folderCaption)
                .foregroundStyle(Color.themeMutedForeground)
        }
        if account.agent == .codex {
            Section {
                Toggle("Share sessions with \(account.usualFolder)", isOn: $account.sharesSessions)
            } footer: {
                Text("The folder keeps only the sign-in. Threads move between the two and go on where they were.")
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        Section {
            ForEach($variables) { $edited in
                listVariableRow($edited)
            }
            .onDelete { variables.remove(atOffsets: $0) }
            Button {
                variables.append(EditedVariable(variable: AgentAccount.Variable(name: "", value: "", sensitive: true)))
            } label: {
                SettingsActionLabel("Add Variable", symbol: .plus)
            }
        } header: {
            Text("Variables")
        } footer: {
            Text("Given to its agent: an API key or a router. A sensitive value stays on \(server.shortName) and is never shown again.")
                .foregroundStyle(Color.themeMutedForeground)
        }
        if signsInToProviders {
            listProvidersSection
        } else if signsInHere {
            listSignIn
        } else {
            listSignInCommand
        }
    }

    private var listSignIn: some View {
        Section {
            SignInRows(signIn: signIn, agent: account.agent, signedInAs: signedInAs, canFinish: canSave, start: startSignIn, finish: finishSignIn)
        } header: {
            Text("Sign In")
        } footer: {
            Text(signIn.error ?? signInCaption)
                .foregroundStyle(signIn.error == nil ? Color.themeMutedForeground : Color.themeDestructive)
        }
    }

    private var listProvidersSection: some View {
        Section {
            ProviderRows(providers: providers, canFinish: canSave, actions: providerActions)
        } header: {
            Text("Sign In")
        } footer: {
            Text(providers.error ?? signInCaption)
                .foregroundStyle(providers.error == nil ? Color.themeMutedForeground : Color.themeDestructive)
        }
    }

    @ViewBuilder private var listSignInCommand: some View {
        Section {
            Text(account.signInCommand)
                .font(.system(.callout, design: .monospaced))
                .foregroundStyle(Color.themeForeground)
                .textSelection(.enabled)
            Button {
                Platform.copy(account.signInCommand)
                copied = true
                copies += 1
            } label: {
                SettingsActionLabel(copied ? "Copied" : "Copy Command", symbol: copied ? .check : .copy)
            }
            .task(id: copies) {
                guard copied, (try? await Task.sleep(for: .seconds(1.2))) != nil else { return }
                copied = false
            }
            ShareLink(item: account.signInCommand) {
                SettingsActionLabel("Share Command", symbol: .share)
            }
        } header: {
            Text("Sign In")
        } footer: {
            Text("Run it in a terminal on \(server.shortName). Who is signed in shows in the list once the agent says.")
                .foregroundStyle(Color.themeMutedForeground)
        }
    }

    /// A variable's name and value, with whether the value is sensitive. A swipe takes it out.
    private func listVariableRow(_ edited: Binding<EditedVariable>) -> some View {
        let variable = edited.wrappedValue.variable
        let kept = variable.sensitive && account.variables.contains { $0.name == variable.name && $0.sensitive }
        return HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                TextField("NAME", text: edited.variable.name)
                    .font(.system(.footnote, design: .monospaced, weight: .medium))
                    .foregroundStyle(Color.themeMutedForeground)
                    .onReturn(submitting: canSubmit, last: false, submit)
                ZStack(alignment: .leading) {
                    SecureField(kept ? "••••••••" : "value", text: edited.variable.value)
                        .shown(variable.sensitive)
                    TextField("value", text: edited.variable.value)
                        .shown(!variable.sensitive)
                }
                .font(.system(.subheadline, design: .monospaced))
                .onReturn(submitting: canSubmit, last: edited.wrappedValue.id == variables.last?.id, submit)
            }
            ActionButton(
                icon: variable.sensitive ? .eyeOff : .eye, help: variable.sensitive ? "Sensitive: hidden and kept on \(server.shortName)" : "Shown: mark it sensitive",
                selected: variable.sensitive
            ) {
                edited.wrappedValue.variable.sensitive.toggle()
            }
        }
        .padding(.vertical, 2)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
    }
    #endif

    #if os(macOS)

    private var form: some View {
        VStack(alignment: .leading, spacing: Platform.scale > 1 ? 28 : 14) {
            if isNew && installed.count > 1 {
                Segmented(installed.map { ($0.name, $0) }, selection: $account.agent)
            }
            FormField("Name") {
                InputField("Personal", text: $account.name)
                    .onReturn(submitting: canSubmit, submit)
            }
            FormField("Folder", caption: folderCaption) {
                InputField(account.usualFolder, text: $account.folder, monospaced: true)
                    .onReturn(submitting: canSubmit, submit)
            }
            if account.agent == .codex {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Share sessions with \(account.usualFolder)")
                            .font(.ui(.sm, weight: .medium))
                        Text("The folder keeps only the sign-in. Threads move between the two and go on where they were.")
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.horizontal, 4)
                    Spacer(minLength: 12)
                    Switch(isOn: $account.sharesSessions)
                }
            }
            FormField("Variables", caption: "Given to its agent: an API key or a router. A sensitive value stays on \(server.shortName) and is never shown again.") {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach($variables) { $edited in
                        variableRow($edited)
                    }
                    .onReturn(submitting: canSubmit, submit)
                    ActionButton("Add Variable", icon: .plus, size: .small) {
                        variables.append(EditedVariable(variable: AgentAccount.Variable(name: "", value: "", sensitive: true)))
                    }
                }
            }
            signInField
        }
    }

    /// How the account is signed in: on its server, with its folder.
    @ViewBuilder private var signInField: some View {
        if signsInToProviders {
            FormField("Sign In", caption: signInCaption, failure: providers.error) {
                ProviderRows(providers: providers, canFinish: canSave, actions: providerActions)
                    .padding(.top, 2)
            }
        } else if signsInHere {
            FormField("Sign In", caption: signInCaption, failure: signIn.error) { signInSteps }
        } else {
            FormField("Sign In", caption: "Run it in a terminal on \(server.shortName). Who is signed in shows in the list once the agent says.") {
                CommandBox(command: account.signInCommand)
            }
        }
    }

    private var signInSteps: some View {
        SignInSteps(signIn: signIn, signedInAs: signedInAs, canFinish: canSave, start: startSignIn, finish: finishSignIn)
    }

    /// A variable's name and value, with whether the value is sensitive and the way to take it out.
    private func variableRow(_ edited: Binding<EditedVariable>) -> some View {
        let variable = edited.wrappedValue.variable
        let kept = variable.sensitive && account.variables.contains { $0.name == variable.name && $0.sensitive }
        return HStack(spacing: 6) {
            InputField("NAME", text: edited.variable.name, size: .small, monospaced: true)
                .frame(width: 150)
            InputField(kept ? "••••••••" : "value", text: edited.variable.value, size: .small, monospaced: true, secure: variable.sensitive)
            HStack(spacing: 0) {
                ActionButton(
                    icon: variable.sensitive ? .eyeOff : .eye, help: variable.sensitive ? "Sensitive: hidden and kept on \(server.shortName)" : "Shown: mark it sensitive",
                    size: .small, selected: variable.sensitive, margin: .beside(trailing: 4)
                ) {
                    edited.wrappedValue.variable.sensitive.toggle()
                }
                ActionButton(icon: .x, help: "Remove the variable", size: .small, margin: .beside(leading: 4)) {
                    variables.removeAll { $0.id == edited.wrappedValue.id }
                }
            }
        }
    }

    #endif

    /// Fills a new account's folder from its name until the folder is typed by hand.
    private func suggestFolder() {
        guard isNew, signIn.step == .idle, account.folder.isEmpty || account.folder == suggestedFolder else { return }
        suggestedFolder = account.suggestedFolder(besides: server.agentAccounts)
        account.folder = suggestedFolder
    }

    /// What Return in the form's lines does: what its default button does.
    private func submit() {
        savedAsIs ? close() : save()
    }

    private func save() {
        saving = true
        store.saveAgentAccount(edited, on: server) { kept in
            saving = false
            if kept { close() }
        }
    }
}

/// A variable as the account's sheet edits it.
private struct EditedVariable: Identifiable {
    let id = UUID()
    var variable: AgentAccount.Variable
}

#if os(iOS)
extension View {
    /// Keeps its place in the layout while hidden, so that swapping it for another doesn't move what is around it.
    fileprivate func shown(_ shown: Bool) -> some View {
        opacity(shown ? 1 : 0)
            .allowsHitTesting(shown)
            .accessibilityHidden(!shown)
    }
}
#endif
