//! The way to the account's other servers on `LINK_ALPN`: dialled when a request needs it, one
//! connection to each, one stream for each request. They are found by key as the clients find a
//! server, with the account's relay; `MOTILE_SERVER_ADDRS` (`key=host:port,…`) gives some of them an
//! address of their own, as the dev stack and a server with `--local` need.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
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
/// How long a request whose connection dropped is sent again, as a server that updates comes back.
const RESEND_WITHIN: Duration = Duration::from_secs(30);
const FIRST_RESEND: Duration = Duration::from_millis(250);
const LAST_RESEND: Duration = Duration::from_secs(2);
/// How long a server known to run calls with an id more than once isn't asked again; it may update.
const ASK_IDS_AGAIN: Duration = Duration::from_secs(60);

pub struct Links {
    /// This server's key.
    me: String,
    endpoint: Endpoint,
    pub access: Arc<Access>,
    addresses: std::sync::Mutex<HashMap<String, SocketAddr>>,
    connections: Mutex<HashMap<String, Connection>>,
    /// Whether each server runs a call with an id only once, and when it was asked.
    keeps_ids: std::sync::Mutex<HashMap<String, (bool, Instant)>>,
}

impl Links {
    pub fn new(me: String, endpoint: Endpoint, access: Arc<Access>) -> Arc<Self> {
        let addresses = std::env::var("MOTILE_SERVER_ADDRS").map(|text| addresses(&text)).unwrap_or_default();
        Arc::new(Self {
            me,
            endpoint,
            access,
            addresses: std::sync::Mutex::new(addresses),
            connections: Mutex::default(),
            keeps_ids: std::sync::Mutex::default(),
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

    /// Sends `request` to `to`, and with `again`, sends it again while the connection drops before
    /// the answer, as when `to` updates, for a while. A request that never left isn't sent again
    /// unless `to` was connected: it is likely off.
    pub async fn request_again(&self, to: &str, request: &LinkRequest, again: bool) -> anyhow::Result<LinkReply> {
        // Also when its connection was closed, as a server that updates closes it.
        let was_connected = self.connections.lock().await.contains_key(to);
        let (mut dropped, mut pause) = (None::<Instant>, FIRST_RESEND);
        loop {
            let failure = match self.open(to, request).await {
                Ok((mut send, mut recv)) => {
                    let _ = send.finish();
                    let failure = match tokio::time::timeout(ANSWER_WITHIN, read_frame(&mut recv)).await {
                        Err(_) => bail!("The other server didn't answer in time."),
                        Ok(Ok(Some(reply))) => return Ok(reply),
                        Ok(Ok(None)) => anyhow!("The other server hung up."),
                        Ok(Err(error)) => error.into(),
                    };
                    if !again {
                        return Err(failure);
                    }
                    failure
                }
                Err(error) if dropped.is_none() && !was_connected => return Err(error),
                Err(error) => error,
            };
            if !again || dropped.get_or_insert_with(Instant::now).elapsed() >= RESEND_WITHIN {
                return Err(failure);
            }
            tracing::debug!(to, "a linked server dropped a request; sending it again: {failure:#}");
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(LAST_RESEND);
        }
    }

    /// Whether `to` runs a call with an id only once, so that one whose answer was lost can be
    /// sent again.
    pub async fn keeps_ids(&self, to: &str) -> bool {
        let known = self.keeps_ids.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(to).copied();
        if let Some((keeps, asked)) = known
            && (keeps || asked.elapsed() < ASK_IDS_AGAIN)
        {
            return keeps;
        }
        let asked = tokio::time::timeout(PING_WITHIN, self.request(to, &LinkRequest::Ids)).await;
        let keeps = matches!(asked, Ok(Ok(LinkReply::Ok)));
        // A server that couldn't be asked, as while it updates, is asked again next time.
        if !matches!(asked, Ok(Ok(_))) {
            return keeps;
        }
        self.keeps_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(to.to_string(), (keeps, Instant::now()));
        keeps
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
        let mut kept = self.connections.lock().await;
        if let Some(connection) = kept.get(to).filter(|connection| !again && connection.close_reason().is_none()) {
            return Ok(connection.clone());
        }
        let id = EndpointId::from_str(to).context("That server's key isn't one.")?;
        let mut address = EndpointAddr::new(id);
        let direct = self.addresses.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(to).copied();
        if let Some(direct) = direct {
            address = address.with_ip_addr(direct);
        }
        let dialled = tokio::time::timeout(DIAL_WITHIN, self.endpoint.connect(address, LINK_ALPN)).await;
        let connection =
            dialled.context("The other server didn't answer.")?.context("The other server can't be reached.")?;
        kept.insert(to.to_string(), connection.clone());
        Ok(connection)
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
