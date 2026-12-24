//! The way to the account's other servers on `LINK_ALPN`: dialled when a request needs it, one
//! connection to each, one stream for each request. They are found by key as the clients find a
//! server, with the account's relay; `MOTILE_SERVER_ADDRS` (`key=host:port,…`) gives some of them an
//! address of their own, as the dev stack and a server with `--local` need.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::link::{LINK_ALPN, LinkReply, LinkRequest};
use tokio::sync::Mutex;

use crate::access::Access;

const DIAL_WITHIN: Duration = Duration::from_secs(10);
/// As long as the longest a tool call over a link waits, a little longer than the agent's own.
const ANSWER_WITHIN: Duration = Duration::from_secs(crate::mcp::TOOL_TIMEOUT_SECS);
/// How long a server has to answer whether it is there.
const PING_WITHIN: Duration = Duration::from_secs(3);

pub struct Links {
    /// This server's key.
    me: String,
    endpoint: Endpoint,
    pub access: Arc<Access>,
    addresses: std::sync::Mutex<HashMap<String, SocketAddr>>,
    lines: std::sync::Mutex<HashMap<String, Arc<Mutex<Line>>>>,
}

/// The connection to one of the servers, locked while it is dialled.
#[derive(Default)]
struct Line {
    connection: Option<Connection>,
    /// When it was last dialled without an answer.
    failed_at: Option<Instant>,
}

impl Links {
    pub fn new(me: String, endpoint: Endpoint, access: Arc<Access>) -> Arc<Self> {
        let addresses = std::env::var("MOTILE_SERVER_ADDRS").map(|text| addresses(&text)).unwrap_or_default();
        Arc::new(Self {
            me,
            endpoint,
            access,
            addresses: std::sync::Mutex::new(addresses),
            lines: std::sync::Mutex::default(),
        })
    }

    pub fn me(&self) -> &str {
        &self.me
    }

    /// Reaches the server at `address`, as `MOTILE_SERVER_ADDRS` would have it.
    pub fn set_address(&self, key: &str, address: SocketAddr) {
        self.addresses.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.to_string(), address);
    }

    /// Sends `request` to `to` and waits for its answer.
    pub async fn request(&self, to: &str, request: &LinkRequest) -> anyhow::Result<LinkReply> {
        let (mut send, recv) = self.open(to, request).await?;
        send.finish()?;
        self.answer(recv).await
    }

    /// Reads the answer to a request.
    pub async fn answer(&self, mut recv: RecvStream) -> anyhow::Result<LinkReply> {
        let answered = tokio::time::timeout(ANSWER_WITHIN, read_frame(&mut recv)).await;
        answered.context("The other server didn't answer in time.")??.context("The other server hung up.")
    }

    /// Whether `to` answers now.
    pub async fn answers(&self, to: &str) -> bool {
        let asked = tokio::time::timeout(PING_WITHIN, self.request(to, &LinkRequest::Ping)).await;
        matches!(asked, Ok(Ok(LinkReply::Ok)))
    }

    /// A stream to `to`, which `request` starts.
    pub async fn open(&self, to: &str, request: &LinkRequest) -> anyhow::Result<(SendStream, RecvStream)> {
        if to == self.me {
            bail!("That is this server.");
        }
        let connection = self.connection(to, false).await?;
        let (mut send, recv) = match connection.open_bi().await {
            Ok(stream) => stream,
            Err(error) => {
                tracing::debug!(to, "the connection to a linked server dropped: {error:#}");
                let connection = self.connection(to, true).await?;
                connection.open_bi().await.context("The other server hung up.")?
            }
        };
        write_frame(&mut send, request).await?;
        Ok((send, recv))
    }

    async fn connection(&self, to: &str, again: bool) -> anyhow::Result<Connection> {
        let line = {
            let mut lines = self.lines.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            lines.entry(to.to_string()).or_default().clone()
        };
        let asked = Instant::now();
        let mut line = line.lock().await;
        let open = line.connection.as_ref().filter(|connection| !again && connection.close_reason().is_none());
        if let Some(connection) = open {
            return Ok(connection.clone());
        }
        // Everyone who waited on a dial that failed hears so, instead of each dialling in turn.
        if line.failed_at.is_some_and(|at| at > asked) {
            bail!("The other server can't be reached.");
        }
        let dialled = self.dial(to).await;
        line.failed_at = dialled.is_err().then(Instant::now);
        line.connection = dialled.as_ref().ok().cloned();
        dialled
    }

    async fn dial(&self, to: &str) -> anyhow::Result<Connection> {
        let id = EndpointId::from_str(to).context("That server's key isn't one.")?;
        let mut address = EndpointAddr::new(id);
        let direct = self.addresses.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(to).copied();
        if let Some(direct) = direct {
            address = address.with_ip_addr(direct);
        }
        let dialled = tokio::time::timeout(DIAL_WITHIN, self.endpoint.connect(address, LINK_ALPN)).await;
        dialled.context("The other server didn't answer.")?.context("The other server can't be reached.")
    }
}

/// The addresses of `key=host:port,…`, by key.
pub fn addresses(text: &str) -> HashMap<String, SocketAddr> {
    let pairs = text.split(',').filter_map(|pair| pair.trim().split_once('='));
    pairs.filter_map(|(key, address)| Some((key.trim().to_string(), address.trim().parse().ok()?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_addresses_are_read_by_key_leaving_out_what_isnt_one() {
        let read = addresses("aa=127.0.0.1:4001, bb=127.0.0.1:4002,=,cc=nowhere,dd");
        assert_eq!(read.len(), 2);
        assert_eq!(read["bb"], "127.0.0.1:4002".parse().unwrap());
    }
}
