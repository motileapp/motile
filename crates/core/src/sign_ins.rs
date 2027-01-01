//! The accounts and the MCP servers that have to be signed in again, for the dot on the way to the
//! settings and the rows at their top that open each one.

use motile_protocol::auth_api::Device;
use motile_protocol::gateway_wire::{AccountStatus, GatewayAccount, McpServer, McpStatus};
use motile_protocol::wire::{Agent, AgentAccount};
use serde::Serialize;

use crate::mcp_servers::host;
use crate::usage::agent_name;

const DEFAULT_NAME: &str = "Default";

/// The settings' page that signs it in.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SignInPage {
    Providers,
    AgentGateway,
    McpGateway,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SignIn {
    /// Names its row in the settings: `account/<server>/<account>`, `gateway-account/<account>` or
    /// `mcp-server/<MCP server>`.
    pub id: String,
    pub page: SignInPage,
    /// None for an MCP server.
    pub agent: Option<Agent>,
    /// The server with the account. None for what the gateway signs in to.
    pub server_id: Option<String>,
    /// "Sign in to Claude Code again".
    pub title: String,
    /// "Work · loop@gmail.com · studio", "mcp.linear.app · Gateway".
    pub detail: String,
}

/// The servers' accounts in the servers' order, then the gateway's that take threads, then its MCP
/// servers that are on, newest first as their page lists them.
pub fn needed<'a>(
    servers: impl Iterator<Item = (&'a Device, &'a [AgentAccount])>,
    gateways: &[GatewayAccount],
    mcp_servers: &[McpServer],
) -> Vec<SignIn> {
    let on_servers = servers.flat_map(|(server, accounts)| {
        accounts.iter().filter(|account| account.sign_in_again && !account.gateway).map(|account| SignIn {
            id: format!("account/{}/{}", server.public_key, account.id),
            page: SignInPage::Providers,
            agent: Some(account.agent),
            server_id: Some(server.public_key.clone()),
            title: title(agent_name(account.agent)),
            detail: detail(&account.name, account.email.as_deref(), &server.name),
        })
    });
    let on_gateway = gateways
        .iter()
        .filter(|account| account.enabled && account.status == AccountStatus::SignInAgain)
        .map(|account| SignIn {
            id: format!("gateway-account/{}", account.id),
            page: SignInPage::AgentGateway,
            agent: Some(account.agent),
            server_id: None,
            title: title(agent_name(account.agent)),
            detail: detail(&account.name, account.email.as_deref(), "Gateway"),
        });
    let to_mcp_servers = mcp_servers
        .iter()
        .rev()
        .filter(|mcp_server| mcp_server.enabled && mcp_server.status == McpStatus::SignInAgain)
        .map(|mcp_server| SignIn {
            id: format!("mcp-server/{}", mcp_server.id),
            page: SignInPage::McpGateway,
            agent: None,
            server_id: None,
            title: title(&mcp_server.name),
            detail: format!("{} · Gateway", host(&mcp_server.url)),
        });
    on_servers.chain(on_gateway).chain(to_mcp_servers).collect()
}

fn title(name: &str) -> String {
    format!("Sign in to {name} again")
}

fn detail(name: &str, email: Option<&str>, place: &str) -> String {
    let named = Some(name).filter(|name| email.is_none() || (*name != DEFAULT_NAME && Some(*name) != email));
    [named, email, Some(place)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use motile_protocol::auth_api::DeviceKind;
    use serde_json::json;

    use super::*;

    fn account(id: &str, name: &str, email: Option<&str>, sign_in_again: bool) -> AgentAccount {
        let account = json!({
            "id": id, "agent": "claude", "name": name, "folder": "", "email": email, "sign_in_again": sign_in_again,
        });
        serde_json::from_value(account).unwrap()
    }

    fn gateway_account(id: &str, enabled: bool, status: AccountStatus) -> GatewayAccount {
        let account = json!({
            "id": id, "agent": "codex", "name": "loop@b.c", "email": "loop@b.c", "plan": null, "priority": 0,
            "enabled": enabled, "status": status, "windows": [], "reset_credits": 0, "threads": 0, "next": false,
        });
        serde_json::from_value(account).unwrap()
    }

    fn mcp_server(id: &str, name: &str, enabled: bool, status: McpStatus) -> McpServer {
        let mcp_server = json!({
            "id": id, "slug": id, "name": name, "url": format!("https://mcp.{id}.app/mcp"), "enabled": enabled,
            "auth": "sign_in", "status": status, "tools": [], "icon": null,
        });
        serde_json::from_value(mcp_server).unwrap()
    }

    #[test]
    fn only_what_stopped_working_is_listed_each_with_where_it_is() {
        let studio = Device {
            public_key: "s1".into(),
            kind: DeviceKind::Server,
            name: "studio".into(),
            platform: "macos".into(),
            created_at: 0.0,
            sometimes_off: false,
            icon: None,
        };
        let pinned = AgentAccount { gateway: true, ..account("pinned", "Pinned", None, true) };
        let accounts = [
            account("claude", "Default", Some("me@b.c"), true),
            account("fine", "Fine", Some("fine@b.c"), false),
            account("work", "Work", Some("work@b.c"), true),
            account("gone", "Default", None, true),
            pinned,
        ];
        let gateways = [
            gateway_account("dead", true, AccountStatus::SignInAgain),
            gateway_account("off", false, AccountStatus::SignInAgain),
            gateway_account("ready", true, AccountStatus::Ready),
        ];
        let mcp_servers = [
            mcp_server("linear", "Linear", true, McpStatus::SignInAgain),
            mcp_server("notion", "Notion", true, McpStatus::SignInAgain),
            mcp_server("off", "Off", false, McpStatus::SignInAgain),
            mcp_server("down", "Down", true, McpStatus::Failing { error: "No answer".into() }),
            mcp_server("ready", "Ready", true, McpStatus::Ready),
        ];
        let listed = needed([(&studio, &accounts[..])].into_iter(), &gateways, &mcp_servers);
        let shown: Vec<_> = listed
            .iter()
            .map(|sign_in| (sign_in.id.as_str(), sign_in.title.as_str(), sign_in.detail.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("account/s1/claude", "Sign in to Claude Code again", "me@b.c · studio"),
                ("account/s1/work", "Sign in to Claude Code again", "Work · work@b.c · studio"),
                ("account/s1/gone", "Sign in to Claude Code again", "Default · studio"),
                ("gateway-account/dead", "Sign in to Codex again", "loop@b.c · Gateway"),
                ("mcp-server/notion", "Sign in to Notion again", "mcp.notion.app · Gateway"),
                ("mcp-server/linear", "Sign in to Linear again", "mcp.linear.app · Gateway"),
            ]
        );
    }
}
