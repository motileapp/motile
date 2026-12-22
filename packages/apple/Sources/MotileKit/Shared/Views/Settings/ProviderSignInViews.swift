import SwiftUI

/// What the views of an account's providers have its sheet do, with the account as its form has it.
struct ProviderActions {
    let load: () -> Void
    let signOut: (SignInProvider) -> Void
    let start: () -> Void
    let finish: () -> Void
}

private enum ProviderText {
    static let none = "Not signed in. OpenCode's free models work without it."
    static let search = "Search providers"
    static let noneFound = "No provider matches"
    static let signedIn = "Signed in"
}

extension View {
    /// Keeps the steps of adding a provider and its sign-in together, and on the Mac shows them in a
    /// modal over this one.
    func signsInToProviders(_ providers: AccountProviders, shown: Bool, actions: ProviderActions) -> some View {
        modifier(ProviderSteps(providers: providers, shown: shown, actions: actions))
    }
}

private struct ProviderSteps: ViewModifier {
    @Environment(AppStore.self) private var store
    let providers: AccountProviders
    let shown: Bool
    let actions: ProviderActions

    func body(content: Content) -> some View {
        content
            .onChange(of: providers.path) { old, new in providers.moved(from: old, to: new, in: store) }
            .onChange(of: providers.signIn.step) { _, step in providers.signInMoved(to: step) }
            #if os(macOS)
            .modal(isPresented: Binding { shown && !providers.path.isEmpty } set: { if !$0 { providers.path = [] } }) {
                ProviderSheet(providers: providers, actions: actions)
            }
            #endif
    }
}

#if os(macOS)
/// The providers an account is signed in to, with the ways to sign out of one and to add another.
struct ProviderRows: View {
    private static let rowHeight: CGFloat = 40

    let providers: AccountProviders
    var canFinish = true
    let actions: ProviderActions

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(spacing: 0) {
                ThemeDivider()
                if providers.all == nil {
                    line { unlisted }
                } else if providers.signedIn.isEmpty {
                    line {
                        Text(ProviderText.none)
                            .font(.ui(.sm))
                            .foregroundStyle(Color.themeMutedForeground)
                            .padding(.horizontal, 4)
                    }
                } else {
                    ForEach(providers.signedIn) { provider in line { row(provider) } }
                }
            }
            ActionButton("Add a Provider", icon: .plus, size: .small) { providers.add() }
                .disabled(!canFinish)
        }
    }

    /// A row of the list, over the line that parts it from what is under it.
    private func line(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(spacing: 0) {
            content()
                .frame(maxWidth: .infinity, minHeight: Self.rowHeight, alignment: .leading)
            ThemeDivider()
        }
    }

    @ViewBuilder private var unlisted: some View {
        if providers.error != nil {
            ActionButton("Try Again", icon: .rotateCw, size: .small, action: actions.load)
        } else {
            Spinner(size: .md)
                .foregroundStyle(Color.themeMutedForeground)
                .padding(.horizontal, 4)
        }
    }

    private func row(_ provider: SignInProvider) -> some View {
        HStack(spacing: 10) {
            Text(provider.name)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .padding(.horizontal, 4)
            Spacer(minLength: 12)
            if provider.signsOut {
                ActionButton("Sign Out", size: .small, pending: providers.signingOut == provider.id) { actions.signOut(provider) }
                    .disabled(providers.signingOut != nil && providers.signingOut != provider.id)
            }
        }
    }
}

/// Adding a provider, a step at a time: the provider, how to sign in to it, what that asks for and
/// its page.
private struct ProviderSheet: View {
    @Environment(\.closeModal) private var close
    @Bindable var providers: AccountProviders
    let actions: ProviderActions

    private var signIn: AccountSignIn { providers.signIn }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(providers.title)
                .font(.ui(.lg, weight: .semibold))
            content
            HStack(spacing: 0) {
                Spacer()
                buttons
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    @ViewBuilder private var content: some View {
        switch providers.path.last {
        case .providers:
            ProviderPicker(providers: providers, load: actions.load)
        case .methods(let provider):
            MethodPicker(provider: provider) { providers.pick($0, of: provider) }
        case .fields:
            fields
                .onAppear { ReachedFields.focusFirst() }
        case .page:
            page
                .onAppear {
                    guard !signIn.pending else { return }
                    actions.start()
                }
        case nil:
            EmptyView()
        }
    }

    @ViewBuilder private var buttons: some View {
        switch providers.path.last {
        case .providers, nil:
            ActionButton("Cancel", variant: .ghost) { close() }
                .keyboardShortcut(.cancelAction)
        case .methods:
            back()
        case .fields:
            back(beside: true)
            ActionButton("Sign In", variant: .primary, pending: signIn.step == .starting, margin: .beside(leading: 4), action: actions.start)
                .keyboardShortcut(.defaultAction)
                .disabled(!ready)
        case .page:
            back(beside: failed)
            if failed {
                ActionButton("Try Again", variant: .primary, margin: .beside(leading: 4), action: actions.start)
                    .keyboardShortcut(.defaultAction)
            }
        }
    }

    private func back(beside: Bool = false) -> some View {
        ActionButton("Back", variant: .ghost, margin: .beside(trailing: beside ? 4 : 0)) { providers.back() }
    }

    private var ready: Bool { providers.form?.ready ?? false }
    private var failed: Bool { !signIn.pending && signIn.error != nil }

    private var fields: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(providers.form?.fields ?? []) { field in
                FormField(field.name, caption: field.description) { line(field) }
            }
            .onReturn(submitting: ready, actions.start)
            if let error = signIn.error { note(error, failed: true) }
        }
    }

    @ViewBuilder private func line(_ field: SignInField) -> some View {
        let value = providers.value(of: field)
        if field.options.isEmpty {
            InputField(field.placeholder ?? "", text: value, monospaced: field.secret, secure: field.secret)
        } else {
            Select(field.options.map(\.name), selected: field.options.firstIndex { $0.value == value.wrappedValue }) {
                value.wrappedValue = field.options[$0].value
            }
        }
    }

    private var page: some View {
        VStack(alignment: .leading, spacing: 6) {
            if case .waiting(_, let url, let end) = signIn.step {
                SignInPageSteps(signIn: signIn, url: url, end: end, finish: actions.finish)
            } else if signIn.step == .starting {
                HStack(spacing: 8) {
                    Spinner(size: .md)
                    Text("Starting the sign-in")
                        .font(.ui(.sm))
                }
                .foregroundStyle(Color.themeMutedForeground)
            }
            if let caption = signIn.error ?? signIn.waitingCaption { note(caption, failed: signIn.error != nil) }
            if signIn.pending, let notice = signIn.notice { note(notice, failed: false) }
        }
    }

    private func note(_ text: String, failed: Bool) -> some View {
        Text(text)
            .font(.ui(.xs))
            .foregroundStyle(failed ? Color.themeDestructive : Color.themeMutedStrongerForeground)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 4)
    }
}

/// Every provider the server lists, under a search whose arrow keys go through them.
private struct ProviderPicker: View {
    private static let height: CGFloat = 320

    @Bindable var providers: AccountProviders
    let load: () -> Void
    @State private var navigator = Navigator()
    @State private var scrollTarget: String?
    @FocusState private var searching: Bool

    var body: some View {
        let found = providers.found
        let items = found.map(Self.item)
        VStack(spacing: 8) {
            SearchField(text: $providers.query, prompt: ProviderText.search, focus: $searching)
                .onLineNavigate { key, mode in navigate(key, mode: mode, found: found, items: items) }
                .onChange(of: providers.query) { navigator.highlightFirst(providers.found.map(Self.item)) }
                .onAppear { searching = true }
            list(found, items: items)
                .frame(maxWidth: .infinity)
                .frame(height: Self.height)
                .box(in: RoundedRectangle(cornerRadius: DropdownList.radius, style: .continuous), bordered: true)
        }
    }

    @ViewBuilder private func list(_ found: [SignInProvider], items: [NavItem]) -> some View {
        if providers.all == nil {
            if let error = providers.error {
                VStack(spacing: 10) {
                    Text(error)
                        .font(.ui(.sm))
                        .foregroundStyle(Color.themeDestructive)
                        .multilineTextAlignment(.center)
                    ActionButton("Try Again", icon: .rotateCw, action: load)
                }
                .padding(20)
            } else {
                Spinner()
                    .foregroundStyle(Color.themeMutedForeground)
            }
        } else if found.isEmpty {
            Text(ProviderText.noneFound)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
        } else {
            rows(found, items: items)
        }
    }

    private func rows(_ found: [SignInProvider], items: [NavItem]) -> some View {
        ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(Array(found.enumerated()), id: \.element.id) { index, provider in
                        HStack(spacing: DropdownList.gap) {
                            Text(provider.name)
                                .lineLimit(1)
                            Spacer(minLength: 8)
                            if provider.signedIn {
                                Chip(ProviderText.signedIn, muted: true)
                                    .fixedSize()
                            }
                        }
                        .dropdownRow()
                        .dropdownItem(index, navigator: $navigator, items: items) { providers.pick(provider) }
                        .disabled(provider.methods.isEmpty)
                    }
                }
                .padding(DropdownList.edges)
            }
            .onChange(of: scrollTarget) { _, target in
                guard let target else { return }
                scrollTarget = nil
                scroller.scrollTo(target)
            }
        }
    }

    private static func item(_ provider: SignInProvider) -> NavItem {
        NavItem(provider.name, enabled: !provider.methods.isEmpty)
    }

    private func navigate(_ key: NavKey, mode: NavMode, found: [SignInProvider], items: [NavItem]) -> Bool {
        switch navigator.key(key, items: items, mode: mode) {
        case .moved:
            scrollTarget = navigator.highlighted.map { found[$0].id }
        case .activate(let index):
            guard found.indices.contains(index) else { return false }
            providers.pick(found[index])
        case .close, .into, .out, .ignored:
            return false
        }
        return true
    }
}

private struct MethodPicker: View {
    let provider: SignInProvider
    let pick: (SignInMethod) -> Void
    @State private var navigator = Navigator()

    var body: some View {
        let items = provider.methods.map { NavItem($0.name) }
        VStack(spacing: 0) {
            ForEach(Array(provider.methods.enumerated()), id: \.element.id) { index, method in
                HStack(spacing: DropdownList.gap) {
                    Text(method.name)
                    Spacer(minLength: 8)
                    Image(.chevronRight, size: .sm)
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                }
                .dropdownRow()
                .dropdownItem(index, navigator: $navigator, items: items) { pick(method) }
            }
        }
        .padding(DropdownList.edges)
        .box(in: RoundedRectangle(cornerRadius: DropdownList.radius, style: .continuous), bordered: true)
    }
}
#else
/// The providers an account is signed in to, with the ways to sign out of one and to add another.
struct ProviderRows: View {
    let providers: AccountProviders
    var canFinish = true
    let actions: ProviderActions

    var body: some View {
        if providers.all != nil {
            if providers.signedIn.isEmpty {
                Text(ProviderText.none)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            ForEach(providers.signedIn) { provider in
                LabeledContent {
                    if provider.signsOut {
                        ActionButton("Sign Out", pending: providers.signingOut == provider.id) { actions.signOut(provider) }
                            .disabled(providers.signingOut != nil && providers.signingOut != provider.id)
                    }
                } label: {
                    Text(provider.name)
                        .foregroundStyle(Color.themeForeground)
                }
            }
        } else if providers.error != nil {
            SettingsActionButton("Try Again", symbol: .rotateCw, action: actions.load)
        } else {
            Spinner(size: .md)
                .foregroundStyle(Color.themeMutedForeground)
        }
        SettingsActionButton("Add a Provider", symbol: .plus) { providers.add() }
            .disabled(!canFinish)
    }
}

extension View {
    /// The pages of adding a provider, for a stack whose path is the providers'.
    func providerPages(_ providers: AccountProviders, canFinish: Bool = true, actions: ProviderActions) -> some View {
        navigationDestination(for: AccountProviders.Step.self) { step in
            Group {
                switch step {
                case .providers: ProviderListPage(providers: providers, load: actions.load)
                case .methods(let provider): ProviderMethodsPage(providers: providers, provider: provider)
                case .fields: ProviderFieldsPage(providers: providers, start: actions.start)
                case .page: ProviderSignInPage(providers: providers, canFinish: canFinish, actions: actions)
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .glassBackButton()
        }
    }
}

/// Every provider the server lists, over a search.
private struct ProviderListPage: View {
    @Bindable var providers: AccountProviders
    let load: () -> Void

    var body: some View {
        SettingsList {
            if providers.all == nil {
                unlisted
            } else {
                let found = providers.found
                Section {
                    ForEach(found) { row($0) }
                    if found.isEmpty {
                        Text(ProviderText.noneFound)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .bottomSearch(text: $providers.query, prompt: ProviderText.search)
        .autocorrectionDisabled()
        .navigationTitle("Add a Provider")
    }

    @ViewBuilder private var unlisted: some View {
        if let error = providers.error {
            Section {
                SettingsActionButton("Try Again", symbol: .rotateCw, action: load)
            } footer: {
                Text(error)
                    .foregroundStyle(Color.themeDestructive)
            }
        } else {
            Section {
                Spinner(size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
                    .frame(maxWidth: .infinity)
            }
        }
    }

    private func row(_ provider: SignInProvider) -> some View {
        SettingsRowButton { providers.pick(provider) } label: {
            HStack(spacing: 8) {
                Text(provider.name)
                    .foregroundStyle(Color.themeForeground)
                Spacer()
                if provider.signedIn {
                    Chip(ProviderText.signedIn, muted: true)
                        .fixedSize()
                }
                Image(.chevronRight, size: .sm)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
        }
        .disabled(provider.methods.isEmpty)
    }
}

private struct ProviderMethodsPage: View {
    let providers: AccountProviders
    let provider: SignInProvider

    var body: some View {
        SettingsList {
            Section {
                ForEach(provider.methods) { method in
                    SettingsRowButton { providers.pick(method, of: provider) } label: {
                        HStack(spacing: 8) {
                            Text(method.name)
                                .foregroundStyle(Color.themeForeground)
                            Spacer()
                            Image(.chevronRight, size: .sm)
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                        }
                    }
                }
            }
        }
        .navigationTitle("Sign In to \(provider.name)")
    }
}

private struct ProviderFieldsPage: View {
    let providers: AccountProviders
    let start: () -> Void

    private var signIn: AccountSignIn { providers.signIn }
    private var ready: Bool { providers.form?.ready ?? false }

    var body: some View {
        let fields = providers.form?.fields ?? []
        SettingsList {
            ForEach(fields) { field in
                Section {
                    line(field)
                        .onReturn(submitting: ready, last: field.id == fields.last?.id, start)
                } header: {
                    Text(field.name)
                } footer: {
                    if let description = field.description {
                        Text(description)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
            if let error = signIn.error {
                Section {} footer: {
                    Text(error)
                        .foregroundStyle(Color.themeDestructive)
                }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .bottomButton("Sign In", pending: signIn.step == .starting, disabled: !ready, action: start)
        .navigationTitle(providers.form?.title ?? "")
    }

    @ViewBuilder private func line(_ field: SignInField) -> some View {
        let value = providers.value(of: field)
        Group {
            if !field.options.isEmpty {
                Picker(field.name, selection: value) {
                    if !field.options.contains(where: { $0.value == value.wrappedValue }) {
                        Text("Choose").tag(value.wrappedValue)
                    }
                    ForEach(field.options, id: \.value) { Text($0.name).tag($0.value) }
                }
            } else if field.secret {
                SecureField(field.placeholder ?? "", text: value)
            } else {
                TextField(field.placeholder ?? "", text: value)
            }
        }
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
    }
}

/// The page a provider is signed in to on, which starts the sign-in unless its fields' did.
private struct ProviderSignInPage: View {
    let providers: AccountProviders
    let canFinish: Bool
    let actions: ProviderActions

    private var signIn: AccountSignIn { providers.signIn }

    var body: some View {
        SettingsList {
            SignInSections(signIn: signIn, agent: .opencode, start: actions.start, finish: actions.finish)
        }
        .scrollDismissesKeyboard(.interactively)
        .bottomButton("Sign In", pending: signIn.finishing, disabled: !signIn.canFinish || !canFinish, shown: signIn.pastesCode, action: actions.finish)
        .navigationTitle(providers.form?.title ?? "")
        .onAppear {
            guard !signIn.pending else { return }
            actions.start()
        }
    }
}
#endif

extension AccountProviders {
    /// What the form holds in the field, to show and to change.
    fileprivate func value(of field: SignInField) -> Binding<String> {
        Binding { self.form?.values[field.key] ?? "" } set: { self.form?.values[field.key] = $0 }
    }
}
