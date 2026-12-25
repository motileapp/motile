//! The iroh endpoint the account's servers and clients connect to. Every stream carries one request:
//! a server's HTTP request or WebSocket, or a client's management command.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use futures_util::StreamExt;
use iroh::endpoint::{Connection, PathEvent, PathEventStream, RecvStream, SendStream, presets};
use iroh::{Endpoint, SecretKey};
use motile_protocol::frame::{read_frame, write_frame, write_frame_packed};
use motile_protocol::gateway_wire::{GatewayReply, GatewayRequest, Manage};
use motile_protocol::identity::DeviceKey;
use motile_protocol::wire::Agent;
use motile_protocol::{GATEWAY_ALPN, GATEWAY_ALPN_PACKED, GATEWAY_ALPN_ZSTD};

use crate::access::{Access, Role};
use crate::gateway::Gateway;
use crate::mcp::passthrough::{self, McpIncoming};
use crate::upstream::Incoming;
use crate::{manage, upstream, websocket};

const REFUSED: u32 = 403;
const RECHECK_ACCESS_EVERY: Duration = Duration::from_secs(30);

pub struct BindOptions {
    /// No relays and no address lookup: reachable only at the addresses it is bound to.
    pub local_only: bool,
    pub port: Option<u16>,
    /// An address the gateway is reachable at that it can't find itself, such as a port forwarded
    /// to it, so devices behind strict NATs reach it directly.
    pub external_addr: Option<SocketAddr>,
}

pub async fn bind(key: &DeviceKey, options: &BindOptions) -> anyhow::Result<Endpoint> {
    let builder = match options.local_only {
        true => Endpoint::builder(presets::Minimal),
        false => Endpoint::builder(presets::N0).relay_mode(motile_protocol::relay::relay_mode(None)),
    };
    let mut builder = builder.secret_key(SecretKey::from_bytes(&key.to_bytes())).alpns(vec![
        GATEWAY_ALPN_PACKED.to_vec(),
        GATEWAY_ALPN_ZSTD.to_vec(),
        GATEWAY_ALPN.to_vec(),
    ]);
    if let Some(port) = options.port {
        builder = builder.bind_addr(format!("0.0.0.0:{port}"))?;
    }
    if let Some(addr) = options.external_addr {
        builder = builder.external_addr(addr);
    }
    builder.bind().await.context("The network endpoint couldn't be opened.")
}

pub async fn run(gateway: Arc<Gateway>, access: Arc<Access>, endpoint: Endpoint) {
    while let Some(incoming) = endpoint.accept().await {
        let gateway = gateway.clone();
        let access = access.clone();
        tokio::spawn(async move {
            let Ok(connection) = incoming.await else { return };
            handle_connection(gateway, access, connection).await;
        });
    }
}

/// Says in the log whether a device's traffic goes straight to it or through a relay, each time
/// that changes.
async fn log_paths(device: String, mut events: PathEventStream) {
    while let Some(event) = events.next().await {
        let PathEvent::Selected { remote_addr, .. } = event else { continue };
        let path = if remote_addr.is_relay() { "relayed" } else { "direct" };
        tracing::info!(device, path, "traffic path");
    }
}

async fn handle_connection(gateway: Arc<Gateway>, access: Arc<Access>, connection: Connection) {
    let device = connection.remote_id().to_string();
    let Some(role) = access.role(&device).await else {
        tracing::warn!(device, "refused a device that isn't of the gateway's account");
        connection.close(REFUSED.into(), b"This device isn't linked to the gateway's account.");
        return;
    };
    tracing::info!(device, ?role, "connected");
    let packs = connection.alpn() == GATEWAY_ALPN_PACKED;
    let compressed = packs || connection.alpn() == GATEWAY_ALPN_ZSTD;
    tokio::spawn(log_paths(device.clone(), connection.path_events()));
    let mut recheck = tokio::time::interval(RECHECK_ACCESS_EVERY);
    loop {
        tokio::select! {
            stream = connection.accept_bi() => {
                let Ok((send, recv)) = stream else { break };
                let gateway = gateway.clone();
                let device = device.clone();
                tokio::spawn(async move {
                    if let Err(error) = handle_stream(gateway, role, device, compressed, packs, send, recv).await {
                        tracing::debug!("stream ended: {error:#}");
                    }
                });
            }
            _ = recheck.tick() => {
                if access.listed(&device).await != Some(role) {
                    tracing::warn!(device, "closed a device that was removed from the account");
                    connection.close(REFUSED.into(), b"This device is no longer linked to the gateway's account.");
                    break;
                }
            }
        }
    }
    tracing::info!(device, "disconnected");
}

async fn handle_stream(
    gateway: Arc<Gateway>,
    role: Role,
    device: String,
    compressed: bool,
    packs: bool,
    mut send: SendStream,
    mut recv: RecvStream,
) -> anyhow::Result<()> {
    let request: GatewayRequest = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
    if let Some(agent) = not_served(&request) {
        let reply = GatewayReply::Error { message: crate::gateway::not_proxied(agent).to_string() };
        write_frame(&mut send, &reply).await?;
        send.finish()?;
        return Ok(());
    }
    let reply = match (request, role) {
        (GatewayRequest::Http { thread, agent, method, path, headers, pin }, Role::Server) => {
            let incoming = Incoming { server: device, thread, agent, method, path, headers, pin, compressed };
            return upstream::serve(gateway, incoming, send, recv).await;
        }
        (GatewayRequest::WebSocket { thread, agent, path, headers, pin }, Role::Server) => {
            let method = "GET".into();
            let incoming = Incoming { server: device, thread, agent, method, path, headers, pin, compressed: false };
            return websocket::serve(gateway, incoming, packs, send, recv).await;
        }
        (GatewayRequest::Mcp { thread, mcp_server, method, headers }, Role::Server) => {
            let incoming = McpIncoming { server: device, thread, mcp_server, method, headers };
            return passthrough::serve(gateway, incoming, send, recv).await;
        }
        (GatewayRequest::McpServers, Role::Server) => {
            GatewayReply::McpServers { mcp_servers: gateway.mcp_servers.given() }
        }
        (GatewayRequest::Pool { agent }, Role::Server) => GatewayReply::Pool { limits: gateway.pool(agent) },
        (GatewayRequest::Accounts, Role::Server) => GatewayReply::Accounts { accounts: gateway.state().accounts },
        (GatewayRequest::UseReset { agent, account, reset }, Role::Server) => {
            let used = async {
                let id =
                    gateway.reset_account(agent, account.as_deref()).context("Your gateway has no such account.")?;
                gateway.use_reset(&id, &reset).await
            };
            match used.await {
                Ok(()) => GatewayReply::Ok,
                Err(error) => GatewayReply::Error { message: motile_protocol::error_text(&error) },
            }
        }
        (GatewayRequest::Manage { command, known }, Role::Client) => {
            let reply = manage::handle(&gateway, command, known).await;
            write_frame_packed(&mut send, &reply, packs).await?;
            send.finish()?;
            return Ok(());
        }
        _ => GatewayReply::Error { message: "This device can't ask the gateway that.".into() },
    };
    write_frame(&mut send, &reply).await?;
    send.finish()?;
    Ok(())
}

/// The agent a request names that the gateway never serves.
fn not_served(request: &GatewayRequest) -> Option<Agent> {
    let agent = match request {
        GatewayRequest::Http { agent, .. }
        | GatewayRequest::WebSocket { agent, .. }
        | GatewayRequest::Pool { agent }
        | GatewayRequest::UseReset { agent, .. }
        | GatewayRequest::Manage { command: Manage::SignIn { agent }, .. } => agent,
        _ => return None,
    };
    matches!(agent, Agent::Antigravity | Agent::OpenCode).then_some(*agent)
}
