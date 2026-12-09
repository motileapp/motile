//! The iroh endpoint the account's servers and clients connect to. Every stream carries one request:
//! a server's HTTP request or WebSocket, or a client's management command.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use futures_util::StreamExt;
use iroh::endpoint::{Connection, PathEvent, PathEventStream, RecvStream, SendStream, presets};
use iroh::{Endpoint, SecretKey};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::gateway_wire::{GatewayReply, GatewayRequest, Manage};
use motile_protocol::identity::DeviceKey;
use motile_protocol::wire::Agent;
use motile_protocol::{GATEWAY_ALPN, GATEWAY_ALPN_RESUME, GATEWAY_ALPN_ZSTD};

use crate::access::{Access, Role};
use crate::gateway::Gateway;
use crate::kept::Response;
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
        false => Endpoint::builder(presets::N0),
    };
    let mut builder = builder.secret_key(SecretKey::from_bytes(&key.to_bytes())).alpns(vec![
        GATEWAY_ALPN_RESUME.to_vec(),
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
    let resumes = connection.alpn() == GATEWAY_ALPN_RESUME;
    let compressed = resumes || connection.alpn() == GATEWAY_ALPN_ZSTD;
    tokio::spawn(log_paths(device.clone(), connection.path_events()));
    let mut recheck = tokio::time::interval(RECHECK_ACCESS_EVERY);
    loop {
        tokio::select! {
            stream = connection.accept_bi() => {
                let Ok((send, recv)) = stream else { break };
                let gateway = gateway.clone();
                let device = device.clone();
                tokio::spawn(async move {
                    let way = Way { role, device, compressed, resumes };
                    if let Err(error) = handle_stream(gateway, way, send, recv).await {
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

/// How a device's connection came: who it is and what its streams can do.
struct Way {
    role: Role,
    device: String,
    compressed: bool,
    resumes: bool,
}

async fn handle_stream(
    gateway: Arc<Gateway>,
    way: Way,
    mut send: SendStream,
    mut recv: RecvStream,
) -> anyhow::Result<()> {
    let request: GatewayRequest = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
    let (request, kept_as) = match request {
        GatewayRequest::Resumable { stream, request } if way.resumes => (*request, Some(stream)),
        request => (request, None),
    };
    let Way { role, device, compressed, resumes } = way;
    let reply = match (request, role) {
        (request, _) if names_antigravity(&request) => {
            GatewayReply::Error { message: crate::gateway::NOT_PROXIED.to_string() }
        }
        (GatewayRequest::Http { thread, agent, method, path, headers, pin }, Role::Server) => {
            let incoming = Incoming { server: device.clone(), thread, agent, method, path, headers, pin, compressed };
            let Some(response) = respond(&gateway, &device, kept_as.as_deref(), send) else { return Ok(()) };
            let served = upstream::serve(gateway.clone(), incoming, &response, recv).await;
            response.finish(served.as_ref().err().map(motile_protocol::error_text));
            return served;
        }
        (GatewayRequest::WebSocket { thread, agent, path, headers, pin }, Role::Server) => {
            let method = "GET".into();
            let incoming = Incoming { server: device, thread, agent, method, path, headers, pin, compressed: false };
            return websocket::serve(gateway, incoming, send, recv, kept_as).await;
        }
        (GatewayRequest::Mcp { thread, mcp_server, method, headers }, Role::Server) => {
            let incoming = McpIncoming { server: device.clone(), thread, mcp_server, method, headers };
            let Some(response) = respond(&gateway, &device, kept_as.as_deref(), send) else { return Ok(()) };
            let served = passthrough::serve(gateway.clone(), incoming, &response, recv).await;
            response.finish(served.as_ref().err().map(motile_protocol::error_text));
            return served;
        }
        (GatewayRequest::Carry { streams }, Role::Server) if resumes => {
            GatewayReply::Carried { streams: gateway.kept.carry(&device, streams) }
        }
        (GatewayRequest::Abandon { stream }, Role::Server) if resumes => {
            gateway.kept.abandon(&device, &stream);
            GatewayReply::Ok
        }
        (GatewayRequest::Resume { stream, from }, Role::Server) if resumes => {
            let resumed = gateway.kept.response(&device, &stream).and_then(|response| {
                let owner = response.resume(from)?;
                Some((response, owner))
            });
            match resumed {
                Some((response, owner)) => {
                    response.serve(send, owner, from).await;
                    return Ok(());
                }
                None => GatewayReply::Error { message: "This response is no longer kept.".into() },
            }
        }
        (GatewayRequest::ResumeSocket { stream, from }, Role::Server) if resumes => {
            match gateway.kept.socket(&device, &stream) {
                Some(socket) => {
                    socket.resume(send, recv, from).await;
                    return Ok(());
                }
                None => GatewayReply::Error { message: "This WebSocket is no longer kept.".into() },
            }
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
        (GatewayRequest::Manage { command }, Role::Client) => manage::handle(&gateway, command).await,
        _ => GatewayReply::Error { message: "This device can't ask the gateway that.".into() },
    };
    write_frame(&mut send, &reply).await?;
    send.finish()?;
    Ok(())
}

/// Where an HTTP request's answer goes: written out to `send` as it comes, and kept to be taken up
/// again when the request is resumable. `None` when the server already has a request of its name.
fn respond(gateway: &Arc<Gateway>, device: &str, kept_as: Option<&str>, mut send: SendStream) -> Option<Arc<Response>> {
    let (response, owner) = Response::new(kept_as.is_some());
    if let Some(name) = kept_as
        && !gateway.kept.keep_response(device, name, response.clone())
    {
        tokio::spawn(async move {
            let message = "Your server sent two requests of one name.".to_string();
            let _ = write_frame(&mut send, &GatewayReply::Error { message }).await;
            let _ = send.finish();
        });
        return None;
    }
    tokio::spawn(response.clone().serve(send, owner, 0));
    Some(response)
}

fn names_antigravity(request: &GatewayRequest) -> bool {
    let agent = match request {
        GatewayRequest::Http { agent, .. }
        | GatewayRequest::WebSocket { agent, .. }
        | GatewayRequest::Pool { agent }
        | GatewayRequest::UseReset { agent, .. }
        | GatewayRequest::Manage { command: Manage::SignIn { agent } } => agent,
        _ => return false,
    };
    *agent == Agent::Antigravity
}
