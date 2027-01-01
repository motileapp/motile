import XCTest

@testable import MotileKit

/// What a server offers the composer.
final class ServerModelsTests: XCTestCase {
    private func server(accounts: [String], models: [String]) -> Server {
        Server(json: [
            "id": "s", "name": "studio", "state": "connected",
            "info": [
                "protocol": 31,
                "agent_accounts": accounts.map { ["id": $0, "agent": "claude", "name": $0] },
                "models": models.map { ["id": $0, "name": $0, "agent": "claude"] },
            ] as JSON,
        ])
    }

    func testADraftKeepsItsModelOnAnotherServerThatRunsIt() {
        let mini = server(accounts: ["claude", "work"], models: ["opus", "sonnet"])
        let book = server(accounts: ["claude", "home"], models: ["haiku", "sonnet"])
        let kept = { (model: String?, account: String?, remembered: String?) in
            book.keeps(model: model, account: account, from: mini, remembered: remembered).map { "\($0.model) \($0.account)" }
        }
        XCTAssertEqual(kept("sonnet", "claude", nil), "sonnet claude")
        XCTAssertEqual(kept("sonnet", "work", "home"), "sonnet home")
        XCTAssertEqual(kept("sonnet", "work", nil), "sonnet claude")
        XCTAssertNil(kept("opus", "claude", nil))
        XCTAssertNil(kept(nil, nil, nil))
        XCTAssertNil(mini.keeps(model: nil, account: nil, from: book, remembered: nil))
        XCTAssertEqual(mini.keeps(model: "sonnet", account: nil, from: book, remembered: nil)?.model, "sonnet")
    }

    private func opencode(providers: [String?], accounts: [String]) -> [ModelChoices] {
        let models = providers.enumerated().map { index, provider in
            ModelInfo(json: ["id": "m\(index)", "name": "m\(index)", "agent": "opencode", "provider": provider as Any], shortNames: nil)
        }
        let kept = accounts.map { AgentAccount(json: ["id": $0, "agent": "opencode", "name": $0]) }
        return kept.flatMap { ModelChoices.of($0, amongSeveral: kept.count > 1, offering: models) }
    }

    func testAnAccountsModelsAreInASectionForEachProvider() {
        let shown = { (choices: [ModelChoices]) in
            choices.map { "\($0.title)|\($0.name ?? "")|\($0.models.map(\.id).joined(separator: ","))" }
        }
        XCTAssertEqual(shown(opencode(providers: ["OpenAI", "OpenAI", "OpenRouter"], accounts: ["home"])), ["OpenAI||m0,m1", "OpenRouter||m2"])
        XCTAssertEqual(
            shown(opencode(providers: ["OpenAI", "OpenRouter"], accounts: ["home", "work"])),
            ["OpenAI|home|m0", "OpenRouter|home|m1", "OpenAI|work|m0", "OpenRouter|work|m1"])
        XCTAssertEqual(shown(opencode(providers: [nil, nil], accounts: ["home"])), ["OpenCode||m0,m1"])
        XCTAssertEqual(shown(opencode(providers: [], accounts: ["home"])), [])
        XCTAssertEqual(Set(opencode(providers: ["OpenAI", "OpenRouter"], accounts: ["home", "work"]).map(\.id)).count, 4)
    }

    func testAnAccountOfMoreThanFifteenModelsOpensAPageThatFindsThemByProvider() {
        let account = { AccountChoices.of(self.opencode(providers: ["OpenCode"] + Array(repeating: "OpenRouter", count: $0), accounts: ["home"]))[0] }
        let found = { (query: String) in account(15).matching(query).map { "\($0.section.title)|\($0.models.count)" } }
        XCTAssertFalse(account(14).opensPage)
        XCTAssertTrue(account(15).opensPage)
        XCTAssertEqual(found("m12"), ["OpenRouter|1"])
        XCTAssertEqual(found(""), ["OpenCode|1", "OpenRouter|15"])
        XCTAssertEqual(found("sonnet"), [])
    }

    func testAnAccountNamesItsProvidersUnlessItsOnlyOneIsItsAgent() {
        let accounts = { (providers: [String?]) in AccountChoices.of(self.opencode(providers: providers, accounts: ["home", "work"])) }
        XCTAssertEqual(accounts(["OpenCode", "OpenRouter"]).map(\.id), ["home", "work"])
        XCTAssertTrue(accounts(["OpenCode", "OpenRouter"])[0].namesProviders)
        XCTAssertTrue(accounts(["OpenRouter"])[0].namesProviders)
        XCTAssertFalse(accounts(["OpenCode"])[0].namesProviders)
        XCTAssertFalse(accounts([nil])[0].namesProviders)
    }

    func testAnAccountWhoseSignInStoppedWorkingAsksToSignInAgain() {
        let account = { (email: String?, again: Bool) in
            AgentAccount(json: ["id": "work", "agent": "claude", "name": "Work", "email": email as Any, "sign_in_again": again])
        }
        let asks = { (account: AgentAccount) in [account.needsSignIn ? "needed" : nil, account.signInWarning, account.signInLabel] }
        XCTAssertEqual(asks(account("a@b.c", false)), [nil, nil, "Sign In Again"])
        XCTAssertEqual(asks(account("a@b.c", true)), ["needed", "Sign in again", "Sign In Again"])
        XCTAssertEqual(asks(account(nil, true)), ["needed", "Sign in again", "Sign In Again"])
        XCTAssertEqual(asks(account(nil, false)), ["needed", "Not signed in", "Sign In"])
    }

    func testASignInOpensItsPage() {
        let signIns = ["providers", "agent_gateway", "mcp_gateway"].map { NeededSignIn(json: ["id": $0, "page": $0]) }
        XCTAssertEqual(signIns.map(\.section), [.accounts, .agentGateway, .mcpGateway])
        XCTAssertEqual(NeededSignIn.summary(of: [signIns[0]]), "1 sign-in stopped working")
        XCTAssertEqual(NeededSignIn.summary(of: signIns), "3 sign-ins stopped working")
    }

    func testWhatSignsAnOpenCodeAccountIn() {
        var account = AgentAccount(agent: .opencode)
        XCTAssertEqual(account.usualFolder, "~/.local/share")
        XCTAssertEqual(account.signInCommand, "opencode auth login")
        account.name = "Personal"
        XCTAssertEqual(account.suggestedFolder(besides: []), "~/.opencode-personal")
        account.folder = "~/.opencode-personal"
        XCTAssertEqual(account.signInCommand, "XDG_DATA_HOME=~/.opencode-personal opencode auth login")
    }

    /// Opus 5.6 took the place of Opus 5.5 in Claude Code, while Antigravity still lists it.
    private var renewed: Server {
        Server(json: [
            "id": "s", "name": "studio", "state": "connected",
            "short_model_names": ["claude-opus-5-5": "Opus 5.5", "claude-opus-5-6": "Opus 5.6"],
            "info": [
                "protocol": 64,
                "agent_accounts": ["antigravity", "claude"].map { ["id": $0, "agent": $0, "name": $0] },
                "models": [
                    ["id": "claude-opus-5-5", "name": "Claude Opus 5.5", "agent": "antigravity", "account": "antigravity"],
                    ["id": "claude-opus-5-6", "name": "Claude Opus 5.6", "agent": "claude", "account": "claude", "efforts": ["low", "high"]],
                ],
            ] as JSON,
        ])
    }

    func testAThreadShowsTheModelItRunsWhenItsServerDoesntListIt() {
        let running = { (id: String?) in self.renewed.running(id, account: "claude", of: .claude, effort: "high") }
        XCTAssertEqual(running("claude-opus-5-6")?.shortName, "Opus 5.6")
        XCTAssertEqual(running("claude-opus-5-5")?.shortName, "Opus 5.5")
        XCTAssertEqual(running("claude-opus-5-5")?.agent, .claude)
        XCTAssertEqual(running("claude-opus-5-5")?.effortChoices, ["high"])
        XCTAssertEqual(running(nil)?.shortName, "Claude Code")
        XCTAssertNil(renewed.running("gpt-6.2-sol", account: "codex", of: .codex, effort: nil))
    }

    func testADraftStaysWithItsAgentWhenItsModelIsOnlyAnothersNow() {
        let model = { (account: String?) in Server.model("claude-opus-5-5", account: account, among: self.renewed.models) }
        XCTAssertEqual(model("claude")?.id, "claude-opus-5-6")
        XCTAssertEqual(model("antigravity")?.id, "claude-opus-5-5")
    }

    func testABotLeavesAModelItsServerDoesntListForOneItDoes() throws {
        let server = renewed
        let account = try XCTUnwrap(server.account("claude", of: .claude))
        let old = BotModelChoice(model: try XCTUnwrap(server.running("claude-opus-5-5", account: "claude", of: .claude, effort: "high")), account: account, label: "")
        let new = BotModelChoice(model: try XCTUnwrap(server.models.last), account: account, label: "")
        let bot = BotInfo(json: ["id": "b", "agent": "claude", "agent_account": "claude", "model": "claude-opus-5-5", "effort": "high"])
        let opened = BotSettingsDraft(bot: bot, choice: old)
        var draft = opened
        draft.choice = new.id
        XCTAssertEqual(draft.change(from: opened, choices: [new])["model"] as? String, "claude-opus-5-6")
        XCTAssertTrue(opened.change(from: opened, choices: [new]).isEmpty)
    }

    func testABotThatMonitorsIsBusyButNotRunning() {
        let bot = BotInfo(json: ["id": "b", "running": false, "monitoring": true])
        XCTAssertTrue(bot.chat.monitoring && !bot.running)
        XCTAssertEqual(bot.resting(at: nil).section, .working)
        XCTAssertEqual(BotInfo(json: ["id": "b"]).resting(at: nil).section, .active)
    }

    func testTheProjectsFolderIsShownFromTheHomeFolder() {
        let folder = { (info: JSON) in Server(json: ["id": "s", "name": "studio", "state": "connected", "info": info]).projectsFolderShown }
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/Users/ada/.motile/projects"]), "~/.motile/projects")
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/srv/projects"]), "/srv/projects")
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/Users/adam/projects"]), "/Users/adam/projects")
        XCTAssertEqual(folder(["home": "/Users/ada"]), "~/projects")
    }
}
