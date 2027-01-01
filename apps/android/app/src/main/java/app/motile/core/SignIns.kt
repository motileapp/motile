package app.motile.core

/** A sign-in that stopped working, of a server's or the gateway's account or an MCP server, from the core's `sign_ins` event. */
data class NeededSignIn(
    /** Its row in the settings. */
    val id: String,
    val section: SettingsSection,
    /** "Sign in to Claude Code again". */
    val title: String,
    /** "Work · loop@gmail.com · studio", "mcp.linear.app · Gateway". */
    val detail: String,
) {
    constructor(json: JSON) : this(
        json.string("id"),
        when (json.string("page")) {
            "agent_gateway" -> SettingsSection.AgentGateway
            "mcp_gateway" -> SettingsSection.McpGateway
            else -> SettingsSection.Accounts
        },
        json.string("title"), json.string("detail"),
    )
}

/** "1 sign-in stopped working", or null when they all work. */
val List<NeededSignIn>.summary: String?
    get() = when (size) {
        0 -> null
        1 -> "1 sign-in stopped working"
        else -> "$size sign-ins stopped working"
    }

/** Its row in the settings, as a sign-in names it. */
fun AgentAccount.settingsID(server: Server) = "account/${server.id}/$id"

val GatewayAccount.settingsID: String get() = "gateway-account/$id"

val McpServerRow.settingsID: String get() = "mcp-server/$id"

/** Opens the settings at what has to be signed in again, its title lit. */
fun AppStore.open(signIn: NeededSignIn) = openSettingsLit(signIn.section, signIn.id)
