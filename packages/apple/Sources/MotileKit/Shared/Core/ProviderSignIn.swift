import Foundation
import Observation

/// A provider of models an OpenCode account can sign in to.
struct SignInProvider: Hashable, Identifiable {
    let id: String
    let name: String
    let signedIn: Bool
    /// The account keeps a sign-in of it to sign out of. One from a variable stays.
    let signsOut: Bool
    let methods: [SignInMethod]

    init(json: JSON) {
        id = json.string("id")
        name = json.string("name")
        signedIn = json.bool("signed_in")
        signsOut = json.bool("signs_out")
        methods = json.objects("methods").map(SignInMethod.init(json:))
    }
}

/// A way to sign in to a provider: with an API key, or on a page.
struct SignInMethod: Hashable, Identifiable {
    let id: String
    let name: String
    let fields: [SignInField]

    init(json: JSON) {
        id = json.string("id")
        name = json.string("name")
        fields = json.objects("fields").map(SignInField.init(json:))
    }
}

struct SignInField: Hashable, Identifiable {
    struct Option: Hashable {
        let value: String
        let name: String
    }

    /// Asked for only while the field `key` holds `value`.
    struct Condition: Hashable {
        let key: String
        let value: String
    }

    let key: String
    let name: String
    let description: String?
    let placeholder: String?
    /// What it holds before the user changes it.
    let value: String
    /// What it is picked from. Empty for one that is typed.
    let options: [Option]
    let secret: Bool
    let required: Bool
    let onlyWhen: Condition?

    var id: String { key }

    init(json: JSON) {
        key = json.string("key")
        name = json.string("name")
        description = json.optionalString("description")
        placeholder = json.optionalString("placeholder")
        value = json.string("value")
        options = json.objects("options").map { Option(value: $0.string("value"), name: $0.string("name")) }
        secret = json.bool("secret")
        required = json.bool("required")
        onlyWhen = json.object("only_when").map { Condition(key: $0.string("key"), value: $0.string("value")) }
    }
}

/// What a way to sign in to a provider asks for, as filled in.
struct ProviderForm: Equatable {
    let provider: SignInProvider
    let method: SignInMethod
    var values: [String: String]

    init(provider: SignInProvider, method: SignInMethod) {
        self.provider = provider
        self.method = method
        values = Dictionary(method.fields.map { ($0.key, $0.value) }, uniquingKeysWith: { first, _ in first })
    }

    var title: String { "Sign In to \(provider.name)" }

    /// Those asked for with the others as they are. One that depends on another isn't while that
    /// one isn't.
    var fields: [SignInField] {
        method.fields.reduce(into: []) { shown, field in
            guard let condition = field.onlyWhen else { return shown.append(field) }
            let asked = shown.contains { $0.key == condition.key } && values[condition.key] == condition.value
            if asked { shown.append(field) }
        }
    }

    var ready: Bool { fields.allSatisfy { !$0.required || !value(of: $0).isEmpty } }

    private func value(of field: SignInField) -> String {
        (values[field.key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var json: JSON {
        let shown = fields.map { ($0.key, value(of: $0)) }
        return ["id": provider.id, "method": method.id, "values": Dictionary(shown, uniquingKeysWith: { first, _ in first })]
    }
}

/// The providers an OpenCode account signs in to, as its server lists them, and adding one: the list
/// of all of them, how to sign in to the one picked, what that asks for, and its page.
@Observable
final class AccountProviders {
    enum Step: Hashable {
        case providers
        case methods(SignInProvider)
        case fields
        case page
    }

    let signIn: AccountSignIn
    /// The steps gone through to add a provider, none while the account itself shows.
    var path: [Step] = []
    /// What the provider picked asks for, from the step of its fields on.
    var form: ProviderForm?
    var query = ""
    /// Nil until the server listed them.
    private(set) var all: [SignInProvider]?
    private(set) var error: String?
    /// The provider being signed out of, by id.
    private(set) var signingOut: String?
    /// Counts the lists asked for, so that only the last one's answer shows.
    @ObservationIgnored private var asked = 0

    init(signIn: AccountSignIn) {
        self.signIn = signIn
    }

    var signedIn: [SignInProvider] { all?.filter(\.signedIn) ?? [] }

    /// Those whose name or id has every word of the search.
    var found: [SignInProvider] {
        let words = query.split(separator: " ")
        return (all ?? []).filter { provider in
            words.allSatisfy { provider.name.localizedStandardContains($0) || provider.id.localizedStandardContains($0) }
        }
    }

    var title: String {
        switch path.last {
        case .providers, nil: "Add a Provider"
        case .methods(let provider): "Sign In to \(provider.name)"
        case .fields, .page: form?.title ?? ""
        }
    }

    // MARK: The list

    /// Lets go of a list that is another folder's.
    func forget() {
        asked += 1
        all = nil
        error = nil
    }

    func load(_ account: AgentAccount, on server: Server, in store: AppStore) {
        list(["type": "sign_in_providers", "account": account.json], on: server, in: store)
    }

    func signOut(of provider: SignInProvider, _ account: AgentAccount, on server: Server, in store: AppStore) {
        guard signingOut == nil else { return }
        signingOut = provider.id
        list(["type": "sign_out_of_provider", "account": account.json, "provider": provider.id], on: server, in: store) { [weak self] in
            self?.signingOut = nil
        }
    }

    private func list(_ request: JSON, on server: Server, in store: AppStore, answered: @escaping () -> Void = {}) {
        asked += 1
        let asked = asked
        error = nil
        store.core.send("request", ["server_id": server.id, "request": request]) { [weak self] result in
            answered()
            guard let self, self.asked == asked else { return }
            switch result {
            case .success(let answer): all = answer.objects("providers").map(SignInProvider.init(json:))
            case .failure(let refusal): error = refusal.message
            }
        }
    }

    // MARK: Adding one

    func add() {
        query = ""
        path = [.providers]
    }

    /// Goes on to how to sign in to the provider, or to what its only way asks for.
    func pick(_ provider: SignInProvider) {
        // A second tap can come before the page of the first shows.
        guard path.last == .providers else { return }
        guard provider.methods.count == 1 else {
            path.append(.methods(provider))
            return
        }
        pick(provider.methods[0], of: provider)
    }

    /// Goes on to what the way to sign in asks for, or to its page, which starts it, when that is nothing.
    func pick(_ method: SignInMethod, of provider: SignInProvider) {
        guard path.last != .fields, path.last != .page else { return }
        let form = ProviderForm(provider: provider, method: method)
        self.form = form
        path.append(form.fields.isEmpty ? .page : .fields)
    }

    func back() {
        guard !path.isEmpty else { return }
        path.removeLast()
    }

    /// Stops the sign-in of a step that was left before it finished.
    func moved(from old: [Step], to new: [Step], in store: AppStore) {
        guard new.count < old.count else { return }
        signIn.leave(in: store)
        signIn.forgetError()
    }

    /// Starts the sign-in with the form as filled in, whose page is the next step if it has one.
    func start(_ account: AgentAccount, on server: Server, in store: AppStore, saved: @escaping (String) -> Void) {
        guard let form, form.ready else { return }
        signIn.start(account, to: form, on: server, in: store) { [weak self] id in
            saved(id)
            self?.added(form, account, as: id, on: server, in: store)
        }
    }

    func finish(_ account: AgentAccount, on server: Server, in store: AppStore, saved: @escaping (String) -> Void) {
        signIn.finish(account, in: store) { [weak self, form] id in
            saved(id)
            self?.added(form, account, as: id, on: server, in: store)
        }
    }

    /// The fields' sign-in goes on on its page.
    func signInMoved(to step: AccountSignIn.Step) {
        guard case .waiting = step, path.last == .fields else { return }
        path.append(.page)
    }

    /// Leaves what `added` was filled in for, unless the user went on to another provider meanwhile.
    private func added(_ added: ProviderForm?, _ account: AgentAccount, as id: String, on server: Server, in store: AppStore) {
        var account = account
        account.id = id
        let same = form?.provider.id == added?.provider.id && form?.method.id == added?.method.id
        if same, path.last == .fields || path.last == .page { path = [] }
        load(account, on: server, in: store)
    }
}
