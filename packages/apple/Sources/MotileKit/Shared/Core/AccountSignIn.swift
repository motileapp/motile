import Foundation
import Observation

/// Signing an account in from its sheet: its server runs the CLI's sign-in and the user signs in
/// on the page it links to. Claude Code's page shows a code to paste here; Codex's takes the code
/// shown here, and the sign-in finishes by itself once it was entered. An OpenCode provider's ends
/// either way or its own, or needs no page. Signing in saves the account too.
@Observable
final class AccountSignIn {
    enum Step: Equatable {
        case idle
        case starting
        case waiting(id: String, url: URL, end: PageEnd)
        case signedIn(String)
    }

    /// What the page of a sign-in ends with.
    enum PageEnd: Equatable {
        /// The code shown here was entered on it.
        case enters(String)
        case showsCode
        /// An address that may not open.
        case address
        case nothing

        init(link: JSON) {
            if let code = link.optionalString("code") {
                self = .enters(code)
                return
            }
            self = switch link.string("ends_with") {
            case "address": .address
            case "nothing": .nothing
            default: .showsCode
            }
        }

        /// What it ends with isn't pasted here: the server learns of it.
        var finishesItself: Bool {
            switch self {
            case .enters, .nothing: true
            case .showsCode, .address: false
            }
        }

        /// The code to enter on the page is copied here before it opens.
        var showsCodeFirst: Bool {
            guard case .enters = self else { return false }
            return true
        }

        /// What to do on the page.
        var caption: String {
            switch self {
            case .enters: "Sign in on the page and enter the code shown here."
            case .showsCode: "Sign in on the page, then paste the code it shows."
            case .address: "Sign in on the page. If it ends on one that doesn't open, paste that page's address."
            case .nothing: "Sign in on the page. This finishes by itself."
            }
        }

        var pastePrompt: String { self == .address ? "Paste the address" : "Paste the code" }
    }

    private(set) var step = Step.idle
    private(set) var finishing = false
    private(set) var error: String?
    /// What the provider has the user know before they sign in on its page.
    private(set) var notice: String?
    var code = ""
    @ObservationIgnored private var serverID = ""
    /// Who signed in before this sign-in, who still is if it fails.
    @ObservationIgnored private var before = Step.idle
    /// Counts the sign-ins started and stopped, so that an answer for one before is let go.
    @ObservationIgnored private var attempt = 0

    /// What to do on the page while the sign-in waits.
    var waitingCaption: String? {
        guard case .waiting(_, _, let end) = step else { return nil }
        return end.caption
    }

    /// Whose page a sign-in of the agent opens.
    static func page(of agent: Agent) -> String {
        switch agent {
        case .claude: "Claude's sign-in page"
        case .codex: "OpenAI's sign-in page"
        case .antigravity: "Google's sign-in page"
        case .opencode: "the provider's sign-in page"
        }
    }

    /// It started and hasn't finished yet.
    var pending: Bool {
        switch step {
        case .starting, .waiting: true
        default: false
        }
    }

    /// It waits for what the page ends with to be pasted here.
    var pastesCode: Bool {
        guard case .waiting(_, _, let end) = step else { return false }
        return !end.finishesItself
    }

    var canFinish: Bool {
        guard !finishing else { return false }
        if case .waiting(_, _, let end) = step, end.finishesItself { return true }
        return !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Starts the sign-in, an OpenCode account's to the provider `form` is filled in for; one that
    /// finishes by itself saves `account` and hands `saved` its id.
    func start(
        _ account: AgentAccount, to form: ProviderForm? = nil, on server: Server, in store: AppStore, saved: @escaping (String) -> Void
    ) {
        guard step != .starting else { return }
        let signedIn = step
        cancel(in: store)
        if case .signedIn = signedIn { before = signedIn }
        serverID = server.id
        step = .starting
        error = nil
        attempt += 1
        let attempt = attempt
        var request: JSON = ["type": "start_sign_in", "account": account.json]
        if let form { request["provider"] = form.json }
        store.core.send("request", ["server_id": server.id, "request": request]) { [weak self] result in
            guard let self else { return }
            guard self.attempt == attempt else {
                if case .success(let answer) = result { left(answer, on: server, in: store, saved: saved) }
                return
            }
            switch result {
            case .success(let answer) where answer.string("type") == "signed_in":
                finished(answer, account, saved: saved)
            case .success(let answer):
                guard let url = URL(string: answer.string("url")) else { return fail("\(account.agent.name) didn't give a page to sign in on.") }
                let end = PageEnd(link: answer)
                step = .waiting(id: answer.string("id"), url: url, end: end)
                notice = answer.optionalString("notice")
                if notice == nil, !end.showsCodeFirst { Platform.open(url) }
                if end.finishesItself { finish(account, in: store, saved: saved) }
                if end == .address { watch(account, in: store, saved: saved) }
            case .failure(let refusal):
                fail(refusal.message)
            }
        }
    }

    /// What came of a sign-in that was left while it started: its page isn't waited for, but an
    /// account it saved is.
    private func left(_ answer: JSON, on server: Server, in store: AppStore, saved: (String) -> Void) {
        guard answer.string("type") == "signed_in" else { return stop(answer.string("id"), on: server.id, in: store) }
        saved(answer.string("account"))
    }

    /// Hands what was pasted to the sign-in, or waits for one that finishes by itself, and saves
    /// `account` with it; `saved` gets the saved account's id.
    func finish(_ account: AgentAccount, in store: AppStore, saved: @escaping (String) -> Void) {
        guard case .waiting(let id, _, let end) = step, canFinish else { return }
        finishing = true
        error = nil
        let code = code.trimmingCharacters(in: .whitespacesAndNewlines)
        let request: JSON = ["type": "finish_sign_in", "id": id, "code": code, "account": account.json]
        store.core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            guard let self, case .waiting(id, _, _) = step else { return }
            finishing = false
            switch result {
            case .failure(let refusal) where end.finishesItself && refusal.message.contains(Self.stillWaiting):
                finish(account, in: store, saved: saved)
            case .success(let answer):
                finished(answer, account, saved: saved)
            case .failure(let refusal):
                refused(refusal.message)
            }
        }
    }

    /// Waits for a page whose address opens after all, as in a browser on the server itself, while
    /// it can still be pasted.
    private func watch(_ account: AgentAccount, in store: AppStore, saved: @escaping (String) -> Void) {
        guard case .waiting(let id, _, .address) = step else { return }
        let request: JSON = ["type": "finish_sign_in", "id": id, "code": "", "account": account.json]
        store.core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            guard let self, case .waiting(id, _, _) = step else { return }
            switch result {
            case .success(let answer):
                finished(answer, account, saved: saved)
            case .failure(let refusal) where refusal.message.contains(Self.stillWaiting):
                watch(account, in: store, saved: saved)
            case .failure(let refusal):
                guard !finishing, refusal.message.hasSuffix(Self.over) else { return }
                refused(refusal.message)
            }
        }
    }

    private func finished(_ answer: JSON, _ account: AgentAccount, saved: (String) -> Void) {
        code = ""
        finishing = false
        error = nil
        saved(answer.string("account"))
        step = .signedIn(AgentAccount.who(email: answer.optionalString("email"), plan: answer.optionalString("plan")) ?? account.agent.name)
    }

    /// What the server says while a sign-in that finishes by itself waits, which is asked again.
    private static let stillWaiting = " is still waiting"
    /// How it ends what it says of a sign-in that is over.
    private static let over = "Sign in again."

    /// A sign-in that is over says so; one refused for the account it would save waits for the
    /// code again.
    private func refused(_ message: String) {
        guard message.hasSuffix(Self.over) else {
            error = message
            return
        }
        code = ""
        fail(message)
    }

    /// Stops a sign-in that waits for its code, as closing the sheet or changing the folder does.
    func cancel(in store: AppStore) {
        if case .waiting(let id, _, _) = step {
            stop(id, on: serverID, in: store)
        }
        attempt += 1
        step = .idle
        before = .idle
        finishing = false
        code = ""
        error = nil
        notice = nil
    }

    /// Stops a sign-in that hasn't finished, as going back from its page does: who was signed in
    /// before still is.
    func leave(in store: AppStore) {
        guard pending else { return }
        let signedIn = before
        cancel(in: store)
        step = signedIn
    }

    private func stop(_ id: String, on serverID: String, in store: AppStore) {
        store.core.send("request", ["server_id": serverID, "request": ["type": "cancel_sign_in", "id": id]])
    }

    func forgetError() {
        error = nil
    }

    private func fail(_ message: String) {
        step = before
        error = message
    }
}
