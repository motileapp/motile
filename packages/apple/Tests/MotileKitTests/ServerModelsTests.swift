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

    func testWhatSignsAnOpenCodeAccountIn() {
        var account = AgentAccount(agent: .opencode)
        XCTAssertEqual(account.usualFolder, "~/.local/share")
        XCTAssertEqual(account.signInCommand, "opencode auth login")
        account.name = "Personal"
        XCTAssertEqual(account.suggestedFolder(besides: []), "~/.opencode-personal")
        account.folder = "~/.opencode-personal"
        XCTAssertEqual(account.signInCommand, "XDG_DATA_HOME=~/.opencode-personal opencode auth login")
    }

    func testTheProjectsFolderIsShownFromTheHomeFolder() {
        let folder = { (info: JSON) in Server(json: ["id": "s", "name": "studio", "state": "connected", "info": info]).projectsFolderShown }
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/Users/ada/.motile/projects"]), "~/.motile/projects")
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/srv/projects"]), "/srv/projects")
        XCTAssertEqual(folder(["home": "/Users/ada", "projects_folder": "/Users/adam/projects"]), "/Users/adam/projects")
        XCTAssertEqual(folder(["home": "/Users/ada"]), "~/projects")
    }
}
