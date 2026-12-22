import SwiftUI

/// The code Codex's sign-in shows, to enter on its page, with the way to copy it.
struct DeviceCode: View {
    let code: String

    var body: some View {
        HStack(spacing: 10) {
            Text(code)
                .font(.ui(.xxl, weight: .semibold, design: .monospaced))
                .foregroundStyle(Color.themeForeground)
                .textSelection(.enabled)
            CopyButton(help: "Copy the code") { Platform.copy(code) }
        }
        .frame(maxWidth: .infinity)
    }
}

/// What a sign-in that finishes by itself shows while it waits.
struct WaitingForSignIn: View {
    var entersCode = true

    var body: some View {
        HStack(spacing: 8) {
            Spinner(size: .md)
            Text(entersCode ? "Waiting for you to enter the code" : "Waiting for you to sign in")
                .font(.ui(.sm))
        }
        .foregroundStyle(Color.themeMutedForeground)
    }
}

#if os(macOS)
/// Signing an account in: the page to sign in on and the code to paste or to enter there, or who
/// is signed in with the way to sign in again.
struct SignInSteps: View {
    @Bindable var signIn: AccountSignIn
    let signedInAs: String?
    /// Whatever else the code waits for besides being typed.
    var canFinish = true
    /// Once signed in, it offers to sign in again.
    var signsInAgain = true
    let start: () -> Void
    let finish: () -> Void

    var body: some View {
        switch signIn.step {
        case .waiting(_, let url, let end):
            SignInPageSteps(signIn: signIn, url: url, end: end, canFinish: canFinish, finish: finish)
        default:
            HStack(spacing: 10) {
                Text(signedInAs.map { "Signed in as \($0)" } ?? "Not signed in")
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(signedInAs == nil ? Color.themeMutedForeground : Color.themeForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(.horizontal, 4)
                Spacer(minLength: 12)
                if signedInAs == nil || signsInAgain {
                    ActionButton(signedInAs == nil ? "Sign In" : "Sign In Again", pending: signIn.step == .starting, action: start)
                        .disabled(!canFinish)
                }
            }
        }
    }
}

/// The page to sign in on, and what it ends with to paste here or the wait for it.
struct SignInPageSteps: View {
    @Bindable var signIn: AccountSignIn
    let url: URL
    let end: AccountSignIn.PageEnd
    var canFinish = true
    let finish: () -> Void
    @FocusState private var codeFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            CommandBox(command: url.absoluteString, link: url)
            switch end {
            case .enters(let code):
                DeviceCode(code: code)
                    .padding(.vertical, 6)
                WaitingForSignIn()
                    .padding(.horizontal, 4)
            case .nothing:
                WaitingForSignIn(entersCode: false)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 6)
            case .showsCode, .address:
                HStack(spacing: 6) {
                    InputField(end.pastePrompt, text: $signIn.code, monospaced: true, focus: $codeFocused)
                        .onReturn(finish)
                        .onAppear { codeFocused = true }
                    ActionButton("Sign In", variant: .primary, pending: signIn.finishing, action: finish)
                        .disabled(!signIn.canFinish || !canFinish)
                }
            }
        }
    }
}
#else
/// Who an account is signed in as, with the row that pushes the page it signs in on.
struct SignInRows: View {
    @Bindable var signIn: AccountSignIn
    let agent: Agent
    let signedInAs: String?
    /// Whatever else the code waits for besides being typed.
    var canFinish = true
    let start: () -> Void
    let finish: () -> Void

    var body: some View {
        if let signedInAs {
            Text("Signed in as \(signedInAs)")
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        NavigationLink {
            SignInPage(signIn: signIn, agent: agent, canFinish: canFinish, start: start, finish: finish)
        } label: {
            Text(signedInAs == nil ? "Sign In" : "Sign In Again")
                .foregroundStyle(Color.themeForeground)
        }
        .disabled(!canFinish)
    }
}

/// The page an account signs in on: it starts the sign-in, goes back once it is done, and stops
/// it when left before.
struct SignInPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @Bindable var signIn: AccountSignIn
    let agent: Agent
    var canFinish = true
    let start: () -> Void
    let finish: () -> Void

    var body: some View {
        SettingsList {
            SignInSections(signIn: signIn, agent: agent, start: start, finish: finish)
        }
        .scrollDismissesKeyboard(.interactively)
        .bottomButton("Sign In", pending: signIn.finishing, disabled: !signIn.canFinish || !canFinish, shown: signIn.pastesCode, action: finish)
        .navigationTitle("Sign In to \(agent.name)")
        .navigationBarTitleDisplayMode(.inline)
        .glassBackButton()
        .onAppear {
            guard !signIn.pending else { return }
            start()
        }
        .onDisappear { signIn.leave(in: store) }
        .onChange(of: signIn.step) { old, new in
            guard case .waiting = old, case .signedIn = new else { return }
            dismiss()
        }
    }
}

/// Signing in, step by step: the page to sign in on, then the code to paste here or to enter there.
struct SignInSections: View {
    @Bindable var signIn: AccountSignIn
    let agent: Agent
    let start: () -> Void
    let finish: () -> Void
    @State private var copied = false
    @State private var copies = 0
    @FocusState private var codeFocused: Bool

    var body: some View {
        switch signIn.step {
        case .waiting(_, let url, let end):
            page(url)
            switch end {
            case .enters(let code): codeToEnter(code)
            case .showsCode, .address: codeToPaste(end)
            case .nothing: wait(end)
            }
        default:
            if let error = signIn.error {
                Section {
                    Button(action: start) {
                        SettingsActionLabel("Try Again", symbol: .rotateCw)
                    }
                } footer: {
                    Text(error)
                        .foregroundStyle(Color.themeDestructive)
                }
            } else {
                Section {
                    HStack(spacing: 10) {
                        Spinner(size: .md)
                        Text("Starting the sign-in")
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
        }
    }

    private func page(_ url: URL) -> some View {
        Section {
            Link(destination: url) {
                SettingsActionLabel("Open the Page", symbol: .squareArrowOutUpRight)
            }
            Button {
                Platform.copy(url.absoluteString)
                copied = true
                copies += 1
            } label: {
                SettingsActionLabel(copied ? "Copied" : "Copy the Link", symbol: copied ? .check : .copy)
            }
            .task(id: copies) {
                guard copied, (try? await Task.sleep(for: .seconds(1.2))) != nil else { return }
                copied = false
            }
        } header: {
            Text("1. Sign in on the page")
        } footer: {
            let opens = "Opens \(AccountSignIn.page(of: agent)). Copy the link to sign in on another device."
            Text([opens, signIn.notice].compactMap(\.self).joined(separator: "\n\n"))
                .foregroundStyle(Color.themeMutedForeground)
        }
    }

    private func codeToPaste(_ end: AccountSignIn.PageEnd) -> some View {
        Section {
            TextField(end == .address ? "Address" : "Code", text: $signIn.code)
                .font(.system(.body, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($codeFocused)
                .onReturn(finish)
        } header: {
            Text("2. \(end.pastePrompt)")
        } footer: {
            Text(signIn.error ?? (end == .address ? end.caption : "The page shows a code once you sign in."))
                .foregroundStyle(signIn.error == nil ? Color.themeMutedForeground : Color.themeDestructive)
        }
    }

    private func wait(_ end: AccountSignIn.PageEnd) -> some View {
        Section {
            WaitingForSignIn(entersCode: false)
        } footer: {
            Text(signIn.error ?? end.caption)
                .foregroundStyle(signIn.error == nil ? Color.themeMutedForeground : Color.themeDestructive)
        }
    }

    private func codeToEnter(_ code: String) -> some View {
        Section {
            DeviceCode(code: code)
                .padding(.vertical, 4)
        } header: {
            Text("2. Enter this code on the page")
        } footer: {
            if let error = signIn.error {
                Text(error)
                    .foregroundStyle(Color.themeDestructive)
            } else {
                WaitingForSignIn()
            }
        }
    }
}
#endif
