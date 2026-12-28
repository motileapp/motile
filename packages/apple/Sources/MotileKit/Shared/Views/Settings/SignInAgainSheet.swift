import SwiftUI

/// An agent's account to sign in again, from the error of the thread whose agent it stopped.
struct ThreadSignIn: Identifiable {
    let threadID: String
    let accountID: String

    var id: String { "\(threadID)/\(accountID)" }
}

/// Signs an agent's account in again once its sign-in stopped working, and has the thread's agent
/// go on. An agent signs in here, as its account's sheet does, OpenCode to its providers; on a server
/// too old for it, with a command run there.
struct SignInAgainSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let request: ThreadSignIn
    @State private var signIn: AccountSignIn
    @State private var providers: AccountProviders

    init(request: ThreadSignIn) {
        self.request = request
        let signIn = AccountSignIn()
        _signIn = State(initialValue: signIn)
        _providers = State(initialValue: AccountProviders(signIn: signIn))
    }

    private var thread: ThreadInfo? { store.threads[request.threadID] }
    private var server: Server? { thread.flatMap { store.server($0.serverID) } }
    private var account: AgentAccount? { server?.agentAccounts.first { $0.id == request.accountID } }
    private var agentName: String { account?.agent.name ?? "the provider" }
    private var serverName: String { server?.shortName ?? "its server" }

    private var signsInHere: Bool { account.map { server?.signsIn($0.agent) == true } ?? false }
    private var signsInToProviders: Bool { account?.agent == .opencode && signsInHere }
    private var signedIn: Bool {
        if case .signedIn = signIn.step { return true }
        return false
    }
    private var signedInAs: String? {
        if case .signedIn(let who) = signIn.step { return who }
        return nil
    }

    private var error: String? { signsInToProviders ? providers.error : signIn.error }

    private var title: String { "Sign In to \(agentName)" }
    /// The agent, and the account when the agent has several of its own on the server.
    private var accountTitle: String {
        guard let account else { return agentName }
        let accounts = server?.agentAccounts.filter { $0.agent == account.agent && !$0.gateway }.count ?? 0
        return accounts > 1 ? "\(agentName) (\(account.name))" : agentName
    }
    private var message: String {
        "\(accountTitle) on \(serverName) was signed out, so the agent stopped. Sign in again and it goes on where it left off."
    }
    private var caption: String {
        guard signsInHere else { return "Run it in a terminal on \(serverName), then continue." }
        if signedIn { return "Continue has the agent go on where it left off." }
        if !signsInToProviders, let waiting = signIn.waitingCaption { return waiting }
        return "Opens \(AccountSignIn.page(of: account?.agent ?? .claude))."
    }

    var body: some View {
        content
            .signsInToProviders(providers, shown: signsInToProviders, actions: providerActions)
            .onAppear(perform: start)
            .onDisappear { signIn.cancel(in: store) }
    }

    private func start() {
        guard signsInHere, let account, let server, signIn.step == .idle else { return }
        guard !signsInToProviders else { return providers.load(account, on: server, in: store) }
        signIn.start(account, on: server, in: store) { _ in }
    }

    private func finish() {
        guard let account else { return }
        signIn.finish(account, in: store) { _ in }
    }

    private var providerActions: ProviderActions {
        ProviderActions(
            load: { withAccount { providers.load($0, on: $1, in: store) } },
            signOut: { provider in withAccount { providers.signOut(of: provider, $0, on: $1, in: store) } },
            start: { withAccount { providers.start($0, on: $1, in: store) { _ in } } },
            finish: { withAccount { providers.finish($0, on: $1, in: store) { _ in } } }
        )
    }

    private func withAccount(_ act: (AgentAccount, Server) -> Void) {
        guard let account, let server else { return }
        act(account, server)
    }

    private func goOn() {
        close()
        store.continueThread()
    }

    @ViewBuilder private var content: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                Text(title)
                    .font(.ui(.lg, weight: .semibold))
                Text(message)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 6) {
                steps
                Text(error ?? caption)
                    .font(.ui(.xs))
                    .foregroundStyle(error == nil ? Color.themeMutedStrongerForeground : Color.themeDestructive)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
            }
            HStack(spacing: 0) {
                Spacer()
                if signedIn || !signsInHere {
                    ActionButton(signedIn ? "Close" : "Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                        .keyboardShortcut(.cancelAction)
                    ActionButton("Continue", variant: .primary, margin: .beside(leading: 4), action: goOn)
                        .keyboardShortcut(.defaultAction)
                } else {
                    ActionButton("Cancel", variant: .ghost) { close() }
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
        .padding(20)
        .frame(width: 460)
        #else
        NavigationStack(path: $providers.path) {
            SettingsList(endsOnFooter: true) {
                if signsInHere, let account {
                    Section {} header: {
                        Text(message)
                            .textCase(nil)
                    }
                    if signsInToProviders {
                        Section {
                            ProviderRows(providers: providers, actions: providerActions)
                        } footer: {
                            Text(error ?? caption)
                                .foregroundStyle(error == nil ? Color.themeMutedForeground : Color.themeDestructive)
                        }
                    } else if let signedInAs {
                        Section {
                            Label {
                                Text("Signed in as \(signedInAs)")
                                    .foregroundStyle(Color.themeForeground)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            } icon: {
                                Image(.check, size: .md)
                                    .foregroundStyle(Color.themeSuccess)
                            }
                        } footer: {
                            Text(caption)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                    } else {
                        SignInSections(signIn: signIn, agent: account.agent, start: start, finish: finish)
                    }
                } else {
                    Section {
                        if let account {
                            Text(account.signInCommand)
                                .font(.system(.callout, design: .monospaced))
                                .foregroundStyle(Color.themeForeground)
                                .textSelection(.enabled)
                            ShareLink(item: account.signInCommand) {
                                SettingsActionLabel("Share Command", symbol: .share)
                            }
                        }
                    } header: {
                        Text(message)
                            .textCase(nil)
                    } footer: {
                        Text(caption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .bottomButton("Sign In", pending: signIn.finishing, disabled: !signIn.canFinish, shown: !signsInToProviders && signIn.pastesCode, action: finish)
            .providerPages(providers, actions: providerActions)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
                if signedIn || !signsInHere {
                    ToolbarItem(placement: .confirmationAction) {
                        SheetConfirmButton("Continue", action: goOn)
                    }
                }
            }
        }
        .presentationDragIndicator(.visible)
        .interactiveDismissDisabled(signIn.finishing)
        #endif
    }

    @ViewBuilder private var steps: some View {
        #if os(macOS)
        if signsInToProviders {
            ProviderRows(providers: providers, actions: providerActions)
        } else if let signedInAs {
            HStack(spacing: 8) {
                Image(.check, size: .sm)
                    .foregroundStyle(Color.themeSuccess)
                Text("Signed in as \(signedInAs)")
                    .font(.ui(.sm, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .padding(.horizontal, 4)
        } else if signsInHere {
            SignInSteps(signIn: signIn, signedInAs: signedInAs, signsInAgain: false, start: start, finish: finish)
        } else if let account {
            CommandBox(command: account.signInCommand)
        }
        #endif
    }
}
