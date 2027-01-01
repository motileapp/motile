import Foundation

/// A sign-in that stopped working, of a server's or the gateway's account or an MCP server, from
/// the core's `sign_ins` event.
struct NeededSignIn: Hashable, Identifiable {
    /// Its row in the settings.
    let id: String
    let section: SettingsSection
    /// Nil for an MCP server.
    let agent: Agent?
    /// The server with the account. Nil for what the gateway signs in to.
    let serverID: String?
    /// "Sign in to Claude Code again".
    let title: String
    /// "Work · loop@gmail.com · studio", "mcp.linear.app · Gateway".
    let detail: String

    init(json: JSON) {
        id = json.string("id")
        section = switch json.string("page") {
        case "agent_gateway": .agentGateway
        case "mcp_gateway": .mcpGateway
        default: .accounts
        }
        agent = json.optionalString("agent").flatMap(Agent.init)
        serverID = json.optionalString("server_id")
        title = json.string("title")
        detail = json.string("detail")
    }

    /// "1 sign-in stopped working".
    static func summary(of signIns: [NeededSignIn]) -> String {
        signIns.count == 1 ? "1 sign-in stopped working" : "\(signIns.count) sign-ins stopped working"
    }
}

extension AgentAccount {
    /// Its row in the settings, as a sign-in names it.
    func settingsID(on server: Server) -> String { "account/\(server.id)/\(id)" }
}

extension GatewayAccount {
    var settingsID: String { "gateway-account/\(id)" }
}

extension McpServerRow {
    var settingsID: String { "mcp-server/\(id)" }
}

extension AppStore {
    /// Opens the settings at what has to be signed in again, its title lit.
    func open(_ signIn: NeededSignIn) {
        openSettingsLit(signIn.section, target: signIn.id)
    }

    /// The account of a server the settings are to scroll to.
    var settingsTargetAccount: NeededSignIn? {
        signIns.first { $0.id == settingsTarget && $0.serverID != nil }
    }
}
