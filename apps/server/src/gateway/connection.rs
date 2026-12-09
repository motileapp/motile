//! One agent's connection to the gateway's listener: its requests read whole, each passed on to the
//! gateway on a stream of its own, and the answers written back a piece at a time. Every wait is
//! one that can stop without losing a byte, so that the connection can park wherever it is: what
//! the agent sent that wasn't taken, what wasn't written to it yet, and how far the gateway's
//! answer went.

use std::collections::VecDeque;
use std::future::Future;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iroh::endpoint::{RecvStream, SendStream};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::gateway_wire::{GatewayReply, GatewayRequest, MCP_APPROVED, MCP_NEEDS_APPROVAL, WsMessage};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;

use super::http1::{self, Framing, Request};
use super::listener::{Carried, GatewayListener, Stage, Status, lock};
use super::websocket::{self, Event, Inbound};
use super::{
    Can, MAX_HTTP_REQUEST, MAX_MCP_REQUEST, NO_GATEWAY, Way, ZSTD_LEVEL, agent_and_path, mcp_server_of, passed,
    passed_back, refusal, refused_call, thread_of,
};

const CHUNK: usize = 64 * 1024;
/// Past this much not yet written to the agent, the gateway's answer waits.
const UNWRITTEN_AT_MOST: usize = 256 * 1024;
/// How many of the gateway's messages on a WebSocket go by before the server says it took them.
const DELIVERED_EVERY: u64 = 32;
const MAX_FRAME: usize = 64 * 1024 * 1024;
/// How long a last answer before the connection closes has to be written.
const FINISHES_WITHIN: Duration = Duration::from_secs(5);
const HEAD_WITHIN: Duration = Duration::from_secs(120);
/// What the agent sends while it waits for an answer is kept up to this much, to be read next.
const READ_AHEAD_AT_MOST: usize = 64 * 1024;
/// A stream the gateway couldn't keep is asked to be kept again this much later, going on meanwhile.
const CARRY_AGAIN_AFTER: Duration = Duration::from_millis(100);
/// How long the gateway is asked to take a stream up again, short of how long it keeps one.
const RESUME_WITHIN: Duration = Duration::from_secs(100);
const RESUME_AGAIN_AFTER: [Duration; 2] = [Duration::from_millis(250), Duration::from_secs(8)];
/// How many times in a row a stream that broke off is taken up again.
const BREAKS_AT_MOST: u32 = 3;
/// How long a request that started coming may stop coming once the listener fences, before it is
/// handed over as far as it came.
const PARTIAL_PARKS_AFTER: Duration = Duration::from_secs(2);
/// How long a WebSocket that closed waits for the gateway to close it too, before it is abandoned.
const CLOSES_WITHIN: Duration = Duration::from_secs(5);
/// How long one try to abandon a stream waits for the gateway.
const ABANDON_TRIED_WITHIN: Duration = Duration::from_secs(10);

/// A connection the listener hands over, or takes up again.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Parked {
    pub fd: RawFd,
    /// What the agent sent that wasn't taken yet: the start of a request, or of WebSocket frames.
    pub replay: Vec<u8>,
    /// What wasn't written to the agent yet.
    #[serde(default)]
    pub unwritten: Vec<u8>,
    #[serde(default)]
    pub midway: Option<Midway>,
}

impl Parked {
    pub(super) fn fresh() -> Self {
        Self { fd: -1, replay: Vec::new(), unwritten: Vec::new(), midway: None }
    }
}

/// Where a connection was in what the gateway answers.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Midway {
    Response {
        stream: String,
        thread: String,
        /// How much of the body was taken.
        from: u64,
        /// How the body goes, once its head was written to the agent.
        framing: Option<Framing>,
        keep_alive: bool,
        /// It answers a `HEAD` request, so it has no body.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bodiless: bool,
        /// The MCP call it answers, until the gateway says whether it needs the user's approval.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<McpCall>,
    },
    Socket {
        stream: String,
        thread: String,
        inbound: Inbound,
        /// How many of the gateway's messages were taken.
        taken: u64,
        /// How many of the server's messages the gateway said it took, which `unacked` follow.
        acked: u64,
        unacked: Vec<WsMessage>,
    },
}

impl Midway {
    fn stream(&self) -> &str {
        match self {
            Midway::Response { stream, .. } | Midway::Socket { stream, .. } => stream,
        }
    }
}

/// An agent's call of a gateway's MCP server, which may need the user's approval.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct McpCall {
    mcp_server: String,
    method: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl McpCall {
    fn request(&self, thread: &str) -> GatewayRequest {
        GatewayRequest::Mcp {
            thread: thread.to_string(),
            mcp_server: self.mcp_server.clone(),
            method: self.method.clone(),
            headers: self.headers.clone(),
        }
    }
}

enum Next {
    Read,
    Handle(Request),
    Answer(Answer),
    Socket(Socket),
    Resume(Midway),
    /// Asks the user to approve the MCP call, and sends it again approved.
    Approve {
        thread: String,
        call: McpCall,
        keep_alive: bool,
    },
    Park(Option<Midway>),
    /// Writes what is left, then closes.
    Finish,
    Close,
}

/// The gateway's answer to one request, as it comes.
struct Answer {
    /// The name the gateway keeps it by, when it can be carried.
    stream: Option<String>,
    thread: String,
    recv: RecvStream,
    keep_alive: bool,
    bodiless: bool,
    /// The gateway's frames before the body: its head.
    frames: Vec<u8>,
    head_read: bool,
    framing: Option<Framing>,
    from: u64,
    ended: bool,
    call: Option<McpCall>,
    /// The gateway says the call needs the user's approval.
    asks: bool,
}

/// A WebSocket bridged to the gateway, message by message.
struct Socket {
    stream: Option<String>,
    thread: String,
    send: SendStream,
    recv: RecvStream,
    frames: Vec<u8>,
    inbound: Inbound,
    taken: u64,
    told: u64,
    acked: u64,
    unacked: VecDeque<WsMessage>,
    closing: bool,
}

impl Socket {
    fn midway(self) -> Midway {
        let Socket { stream, thread, inbound, taken, acked, unacked, .. } = self;
        let stream = stream.unwrap_or_default();
        Midway::Socket { stream, thread, inbound, taken, acked, unacked: unacked.into() }
    }

    /// Sends the agent's message on, keeping it until the gateway says it took it.
    async fn forward(&mut self, message: WsMessage) -> anyhow::Result<()> {
        if self.stream.is_none() {
            return Ok(write_frame(&mut self.send, &message).await?);
        }
        // Kept first: should the stream break off midway, it is sent again once taken up.
        self.unacked.push_back(message);
        let message = self.unacked.back().expect("just kept");
        Ok(write_frame(&mut self.send, message).await?)
    }

    fn acknowledged(&mut self, count: u64) {
        while self.acked < count && self.unacked.pop_front().is_some() {
            self.acked += 1;
        }
    }
}

pub(super) struct Connection {
    listener: Arc<GatewayListener>,
    status: Arc<Mutex<Status>>,
    stage: watch::Receiver<Stage>,
    stream: TcpStream,
    read: Vec<u8>,
    unwritten: Vec<u8>,
    /// The gateway's streams that broke off in a row, each taken up again.
    breaks: u32,
    /// `100 Continue` was written for the request being read.
    continued: bool,
}

impl Connection {
    pub(super) fn new(
        listener: Arc<GatewayListener>,
        status: Arc<Mutex<Status>>,
        stream: TcpStream,
        parked: &Parked,
    ) -> Self {
        let stage = listener.stage.subscribe();
        let (read, unwritten) = (parked.replay.clone(), parked.unwritten.clone());
        Self { listener, status, stage, stream, read, unwritten, breaks: 0, continued: false }
    }

    fn set_status(&self, status: Status) {
        *lock(&self.status) = status;
    }

    fn stage(&self) -> Stage {
        *self.stage.borrow()
    }

    /// Serves the connection until it closes, or parks with where it was.
    pub(super) async fn run(mut self, midway: Option<Midway>) -> Option<(OwnedFd, Parked)> {
        let mut next = match midway {
            Some(midway) => Next::Resume(midway),
            None => Next::Read,
        };
        loop {
            next = match next {
                Next::Read => self.read_request().await,
                Next::Handle(request) => self.handle(request).await,
                Next::Answer(answer) => self.answer(answer).await,
                Next::Socket(socket) => self.socket(socket).await,
                Next::Resume(midway) => self.resume(midway).await,
                Next::Approve { thread, call, keep_alive } => self.approve(thread, call, keep_alive).await,
                Next::Park(midway) => return self.park(midway),
                Next::Finish => {
                    self.set_status(Status::Settling);
                    let _ = tokio::time::timeout(FINISHES_WITHIN, self.stream.write_all(&self.unwritten)).await;
                    return None;
                }
                Next::Close => return None,
            }
        }
    }

    fn park(self, midway: Option<Midway>) -> Option<(OwnedFd, Parked)> {
        let Self { stream, read, unwritten, .. } = self;
        match stream.into_std() {
            Ok(stream) => {
                let fd = OwnedFd::from(stream);
                Some((fd, Parked { fd: -1, replay: read, unwritten, midway }))
            }
            Err(error) => {
                tracing::warn!("couldn't keep a connection to hand over: {error}");
                None
            }
        }
    }

    /// Reads the next request, writing what is left of the last answer meanwhile.
    async fn read_request(&mut self) -> Next {
        let mut came = Instant::now();
        let mut fenced_at: Option<Instant> = None;
        loop {
            // Between two requests, or once a request stopped coming or took too long: one that
            // comes goes on, so that what is handed over stays small.
            let fenced = self.stage() != Stage::Open;
            fenced_at = if fenced { Some(fenced_at.unwrap_or_else(Instant::now)) } else { None };
            let parks_at = came.min(fenced_at.unwrap_or(came)) + PARTIAL_PARKS_AFTER;
            let partial = !self.read.is_empty();
            if fenced && (!partial || Instant::now() >= parks_at) {
                return Next::Park(None);
            }
            self.set_status(if partial { Status::Settling } else { Status::Reading });
            match http1::take_request(&self.read, MAX_HTTP_REQUEST) {
                // The last answer is written out before the next request is taken.
                Ok(Some(_)) if !self.unwritten.is_empty() => {}
                Ok(Some((request, used))) => {
                    self.read.drain(..used);
                    self.continued = false;
                    return Next::Handle(request);
                }
                Ok(None) if self.read.len() > 2 * MAX_HTTP_REQUEST + http1::MAX_HEAD => {
                    self.unwritten.extend(refusal(413, "The request is too large.", false));
                    return Next::Finish;
                }
                Ok(None) => {
                    if !self.continued && http1::expects_continue(&self.read) {
                        self.unwritten.extend_from_slice(b"HTTP/1.1 100 Continue\r\n\r\n");
                        self.continued = true;
                    }
                }
                Err(error) => {
                    self.unwritten.extend(refusal(400, &format!("{error:#}"), false));
                    return Next::Finish;
                }
            }
            let (mut reader, mut writer) = self.stream.split();
            tokio::select! {
                read = reader.read_buf(&mut self.read), if self.unwritten.is_empty() => match read {
                    Ok(0) | Err(_) => return Next::Close,
                    Ok(_) => came = Instant::now(),
                },
                written = writer.write(&self.unwritten), if !self.unwritten.is_empty() => match written {
                    Ok(0) | Err(_) => return Next::Close,
                    Ok(written) => drop(self.unwritten.drain(..written)),
                },
                () = tokio::time::sleep_until(parks_at), if fenced && partial => {}
                _ = self.stage.changed() => {}
            }
        }
    }

    async fn handle(&mut self, request: Request) -> Next {
        self.set_status(Status::Settling);
        self.breaks = 0;
        let keep_alive = request.keep_alive;
        let refuse = |this: &mut Self, status: u16, message: &str| {
            this.unwritten.extend(refusal(status, message, keep_alive));
            if keep_alive { Next::Read } else { Next::Finish }
        };
        let way = self.listener.way.clone();
        let Some(thread) = thread_of(&way.tokens, &way.own, &request) else {
            return refuse(self, 401, "This token isn't one of your server's threads.");
        };
        if !way.tunnel.has_gateway() {
            return refuse(self, 503, NO_GATEWAY);
        }
        let handled = match mcp_server_of(request.path()) {
            Some(mcp_server) => self.mcp(&way, thread, mcp_server, request).await,
            None => {
                let Some((agent, path)) = agent_and_path(&request.target) else {
                    return refuse(self, 404, "Call /claude, /codex or /mcp.");
                };
                let pin = way.tunnel.pin_of(&thread);
                let headers = passed(&request.headers);
                let upgrading = request.header("upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
                match upgrading {
                    true => {
                        let Some(key) = request.header("sec-websocket-key").map(str::to_string) else {
                            return refuse(self, 400, "The WebSocket has no key.");
                        };
                        let asked = GatewayRequest::WebSocket { thread: thread.clone(), agent, path, headers, pin };
                        self.open_socket(&way, thread, asked, &key, keep_alive).await
                    }
                    false => {
                        let method = request.method.clone();
                        let bodiless = method == "HEAD";
                        let asked = GatewayRequest::Http { thread: thread.clone(), agent, method, path, headers, pin };
                        ask(&way, asked, request.body, true).await.map(|(stream, recv)| {
                            let mut answer = Answer::new(stream, thread, recv, keep_alive);
                            answer.bodiless = bodiless;
                            Next::Answer(answer)
                        })
                    }
                }
            }
        };
        handled.unwrap_or_else(|error| refuse(self, 502, &motile_protocol::error_text(&error)))
    }

    /// An agent's request to the gateway's MCP server `mcp_server`.
    async fn mcp(&mut self, way: &Way, thread: String, mcp_server: String, request: Request) -> anyhow::Result<Next> {
        if request.body.len() > MAX_MCP_REQUEST {
            bail!("The request is too large.");
        }
        let headers = passed(&request.headers);
        let call = McpCall { mcp_server, method: request.method, headers, body: request.body };
        let (stream, recv) = ask(way, call.request(&thread), call.body.clone(), false).await?;
        let mut answer = Answer::new(stream, thread, recv, request.keep_alive);
        answer.bodiless = call.method == "HEAD";
        answer.call = Some(call);
        Ok(Next::Answer(answer))
    }

    /// A call that waits for the user's approval is asked of the user in the thread, and sent again
    /// approved, or refused.
    async fn approve(&mut self, thread: String, mut call: McpCall, keep_alive: bool) -> Next {
        self.set_status(Status::Busy);
        let way = self.listener.way.clone();
        let Some(hub) = way.hub.upgrade() else { return Next::Close };
        let message: serde_json::Value = serde_json::from_slice(&call.body).unwrap_or_default();
        let tool = message["params"]["name"].as_str().unwrap_or_default();
        let arguments = &message["params"]["arguments"];
        let input = if arguments.is_object() { arguments.to_string() } else { "{}".to_string() };
        let name = format!("mcp__{}__{tool}", call.mcp_server);
        let approved = match hub.ask_for_mcp_call(&thread, name, input).await {
            Some((id, answered)) => match self.unless_hung_up(answered).await {
                Some(answer) => answer.is_ok_and(|(allowed, _)| allowed),
                None => {
                    hub.withdraw_ask(&thread, &id).await;
                    return Next::Close;
                }
            },
            None => false,
        };
        if !approved {
            self.unwritten.extend(refused_call(&message, keep_alive));
            return if keep_alive { Next::Read } else { Next::Finish };
        }
        call.headers.push((MCP_APPROVED.to_string(), "1".to_string()));
        match ask(&way, call.request(&thread), call.body, false).await {
            Ok((stream, recv)) => Next::Answer(Answer::new(stream, thread, recv, keep_alive)),
            Err(error) => {
                self.unwritten.extend(refusal(502, &motile_protocol::error_text(&error), keep_alive));
                if keep_alive { Next::Read } else { Next::Finish }
            }
        }
    }

    /// Waits for `until`, reading what the agent sends meanwhile. `None` when the agent hung up.
    async fn unless_hung_up<T>(&mut self, until: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(until);
        loop {
            let listening = self.read.len() < READ_AHEAD_AT_MOST;
            tokio::select! {
                done = &mut until => return Some(done),
                read = self.stream.read_buf(&mut self.read), if listening => match read {
                    Ok(0) | Err(_) => return None,
                    Ok(_) => {}
                },
            }
        }
    }

    fn answer_with(&mut self, way: &Way, mut answer: Answer, head: GatewayReply) -> Next {
        match answer.take_head(way, head, &mut self.unwritten) {
            Ok(()) => Next::Answer(answer),
            Err(_) => Next::Close,
        }
    }

    /// Writes the gateway's answer out as it comes, stopping between two pieces of it to be
    /// carried once the listener pauses.
    async fn answer(&mut self, mut answer: Answer) -> Next {
        self.set_status(if answer.stream.is_some() { Status::Carriable } else { Status::Busy });
        let mut carry_again: Option<Instant> = None;
        loop {
            // What is left is written as the next request is read, or before the connection closes.
            if answer.asks {
                let Answer { thread, call, keep_alive, .. } = answer;
                let Some(call) = call else { return Next::Close };
                return Next::Approve { thread, call, keep_alive };
            }
            if answer.ended {
                let reusable = answer.keep_alive && answer.framing != Some(Framing::UntilClose);
                return if reusable { Next::Read } else { Next::Finish };
            }
            if let Some(stream) = answer.stream.clone()
                && carry_again.is_none()
                && self.stage() == Stage::Pausing
            {
                match self.pause(stream).await {
                    Some(_) => return Next::Park(Some(answer.midway())),
                    None => {
                        self.set_status(Status::Carriable);
                        carry_again = Some(Instant::now() + CARRY_AGAIN_AFTER);
                        continue;
                    }
                }
            }
            let room = !answer.ended && self.unwritten.len() < UNWRITTEN_AT_MOST;
            let listening = self.read.len() < READ_AHEAD_AT_MOST;
            let (mut reader, mut writer) = self.stream.split();
            tokio::select! {
                written = writer.write(&self.unwritten), if !self.unwritten.is_empty() => match written {
                    Ok(0) | Err(_) => return self.abandon(answer.stream, Next::Close),
                    Ok(written) => drop(self.unwritten.drain(..written)),
                },
                read = reader.read_buf(&mut self.read), if listening => match read {
                    Ok(0) | Err(_) => return self.abandon(answer.stream, Next::Close),
                    Ok(_) => {}
                },
                chunk = answer.recv.read_chunk(CHUNK), if room => {
                    let taken = match chunk {
                        Ok(Some(bytes)) => {
                            self.breaks = 0;
                            answer.take(&self.listener.way, &bytes, &mut self.unwritten)
                        }
                        Ok(None) => answer.end(&mut self.unwritten),
                        Err(error) => return self.answer_broke_off(answer, error.into()),
                    };
                    if let Err(error) = taken {
                        tracing::debug!("an answer from the gateway broke off: {error:#}");
                        return self.abandon(answer.stream, Next::Finish);
                    }
                },
                () = tokio::time::sleep_until(carry_again.unwrap_or_else(Instant::now)), if carry_again.is_some() => {
                    carry_again = None;
                }
                _ = self.stage.changed() => {}
            }
        }
    }

    /// The gateway's stream broke off: a resumable answer is taken up where it was, as the gateway
    /// may have kept it going. Otherwise the agent sees it end before its end.
    fn answer_broke_off(&mut self, answer: Answer, error: anyhow::Error) -> Next {
        tracing::debug!("an answer from the gateway broke off: {error:#}");
        if answer.stream.is_some() && self.breaks < BREAKS_AT_MOST {
            self.breaks += 1;
            return Next::Resume(answer.midway());
        }
        if answer.framing.is_none() {
            self.unwritten.extend(refusal(502, &motile_protocol::error_text(&error), false));
        }
        self.abandon(answer.stream, Next::Finish)
    }

    /// Tells the gateway the server gave up on `stream`, so that its request stops even while
    /// carried or just taken up, then goes on with `next`.
    fn abandon(&self, stream: Option<String>, next: Next) -> Next {
        let Some(stream) = stream else { return next };
        let way = self.listener.way.clone();
        tokio::spawn(async move {
            let asked = GatewayRequest::Abandon { stream };
            let told = retrying(|| async {
                let tried = tokio::time::timeout(ABANDON_TRIED_WITHIN, async {
                    let (mut send, mut recv) = way.tunnel.open(&asked).await?;
                    send.finish()?;
                    read_head(&mut recv).await
                });
                match tried.await.context("Your gateway didn't answer in time.")?? {
                    GatewayReply::Ok => Ok(()),
                    GatewayReply::Error { message } => Err(Refused(message).into()),
                    other => Err(Refused(format!("Your gateway answered {other:?}.")).into()),
                }
            });
            if let Err(error) = told.await {
                tracing::debug!("couldn't tell the gateway an answer is no longer wanted: {error:#}");
            }
        });
        next
    }

    /// Waits for the gateway to keep the stream going without this connection. `None` when it
    /// can't, or the update was given up: the connection goes on.
    async fn pause(&mut self, stream: String) -> Option<Carried> {
        let (decide, decided) = oneshot::channel();
        self.set_status(Status::Paused { stream, decide: Some(decide) });
        tokio::select! {
            // Once carried, the gateway no longer writes to this stream, even if the update was given up.
            biased;
            decided = decided => decided.ok().flatten(),
            _ = self.stage.wait_for(|stage| *stage != Stage::Pausing) => None,
        }
    }

    async fn open_socket(
        &mut self,
        way: &Way,
        thread: String,
        asked: GatewayRequest,
        key: &str,
        keep_alive: bool,
    ) -> anyhow::Result<Next> {
        let (send, mut recv, _, stream) = open(way, asked).await?;
        let Some(reply) = self.unless_hung_up(read_head(&mut recv)).await else {
            return Ok(self.abandon(stream, Next::Close));
        };
        let reply = reply?;
        let headers = match reply {
            GatewayReply::WebSocketOpen { headers, account } => {
                way.tunnel.answered(&thread, account);
                headers
            }
            head @ GatewayReply::HttpHead { .. } => {
                return Ok(self.answer_with(way, Answer::new(None, thread, recv, keep_alive), head));
            }
            GatewayReply::Error { message } => bail!(message),
            other => bail!("Your gateway answered {other:?}."),
        };
        let mut head = format!(
            "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n",
            websocket::accept(key)
        );
        for (name, value) in passed_back(headers) {
            if !value.contains(['\r', '\n']) && !name.contains(['\r', '\n', ':']) {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        head.push_str("\r\n");
        self.unwritten.extend_from_slice(head.as_bytes());
        Ok(Next::Socket(Socket {
            stream,
            thread,
            send,
            recv,
            frames: Vec::new(),
            inbound: Inbound::default(),
            taken: 0,
            told: 0,
            acked: 0,
            unacked: VecDeque::new(),
            closing: false,
        }))
    }

    /// Passes the agent's messages to the gateway and the gateway's to the agent, stopping between
    /// two of them to be carried once the listener pauses.
    async fn socket(&mut self, mut socket: Socket) -> Next {
        self.set_status(if socket.stream.is_some() { Status::Carriable } else { Status::Busy });
        let mut carry_again: Option<Instant> = None;
        loop {
            if let Err(error) = self.take_agents(&mut socket).await {
                return self.socket_broke_off(socket, error);
            }
            if socket.closing {
                return self.closed(socket).await;
            }
            if socket.stream.is_some() && carry_again.is_none() && self.stage() == Stage::Pausing {
                match self.pause(socket.stream.clone().unwrap_or_default()).await {
                    Some(carried) => {
                        if let Some(received) = carried.received {
                            socket.acknowledged(received);
                        }
                        return Next::Park(Some(socket.midway()));
                    }
                    None => {
                        self.set_status(Status::Carriable);
                        carry_again = Some(Instant::now() + CARRY_AGAIN_AFTER);
                        continue;
                    }
                }
            }
            let room = self.unwritten.len() < UNWRITTEN_AT_MOST;
            let (mut reader, mut writer) = self.stream.split();
            tokio::select! {
                written = writer.write(&self.unwritten), if !self.unwritten.is_empty() => match written {
                    Ok(0) | Err(_) => return self.abandon(socket.stream, Next::Close),
                    Ok(written) => drop(self.unwritten.drain(..written)),
                },
                read = reader.read_buf(&mut self.read) => match read {
                    Ok(0) | Err(_) => return self.abandon(socket.stream, Next::Close),
                    Ok(_) => {}
                },
                chunk = socket.recv.read_chunk(CHUNK), if room => {
                    let taken = match chunk {
                        Ok(Some(bytes)) => {
                            self.breaks = 0;
                            socket.frames.extend_from_slice(&bytes);
                            self.take_gateways(&mut socket).await
                        }
                        Ok(None) => {
                            websocket::close(1000, "", &mut self.unwritten);
                            socket.closing = true;
                            Ok(())
                        }
                        Err(error) => Err(error.into()),
                    };
                    if let Err(error) = taken {
                        return self.socket_broke_off(socket, error);
                    }
                },
                () = tokio::time::sleep_until(carry_again.unwrap_or_else(Instant::now)), if carry_again.is_some() => {
                    carry_again = None;
                }
                _ = self.stage.changed() => {}
            }
        }
    }

    /// Waits for the gateway to end its side, so that the Close reaches it, or abandons the socket.
    async fn closed(&mut self, mut socket: Socket) -> Next {
        self.set_status(Status::Settling);
        let _ = socket.send.finish();
        let ended = tokio::time::timeout(CLOSES_WITHIN, async {
            loop {
                match socket.recv.read_chunk(CHUNK).await {
                    Ok(Some(_)) => {}
                    Ok(None) => return true,
                    Err(_) => return false,
                }
            }
        });
        if ended.await.unwrap_or(false) {
            return Next::Finish;
        }
        self.abandon(socket.stream, Next::Finish)
    }

    /// The gateway's side broke off: a resumable WebSocket is taken up where it was, as the gateway
    /// may have kept it open. Otherwise it closes.
    fn socket_broke_off(&mut self, socket: Socket, error: anyhow::Error) -> Next {
        tracing::debug!("a WebSocket to the gateway broke off: {error:#}");
        if socket.stream.is_some() && self.breaks < BREAKS_AT_MOST {
            self.breaks += 1;
            return Next::Resume(socket.midway());
        }
        websocket::close(1011, "The gateway lost the WebSocket.", &mut self.unwritten);
        self.abandon(socket.stream, Next::Finish)
    }

    /// Answers the agent's pings and passes its messages on.
    async fn take_agents(&mut self, socket: &mut Socket) -> anyhow::Result<()> {
        while !socket.closing {
            let event = match socket.inbound.next(&mut self.read) {
                Ok(Some(event)) => event,
                Ok(None) => return Ok(()),
                Err(error) => {
                    tracing::debug!("an agent sent what isn't a WebSocket frame: {error:#}");
                    websocket::close(1002, "", &mut self.unwritten);
                    socket.closing = true;
                    return Ok(());
                }
            };
            match event {
                Event::Ping(payload) => websocket::pong(&payload, &mut self.unwritten),
                Event::Text(text) => socket.forward(WsMessage::Text { text }).await?,
                Event::Binary(data) => socket.forward(WsMessage::Binary { data: BASE64.encode(data) }).await?,
                Event::Close(code, reason) => {
                    let code = if code == 1005 { 1000 } else { code };
                    socket.forward(WsMessage::Close { code, reason: reason.clone() }).await?;
                    websocket::close(code, &reason, &mut self.unwritten);
                    socket.closing = true;
                }
            }
        }
        Ok(())
    }

    /// Writes the gateway's messages out to the agent, and says how many it took.
    async fn take_gateways(&mut self, socket: &mut Socket) -> anyhow::Result<()> {
        while let Some(message) = take_frame::<WsMessage>(&mut socket.frames)? {
            match message {
                WsMessage::Delivered { count } => {
                    socket.acknowledged(count);
                    continue;
                }
                WsMessage::Text { text } => websocket::frame(websocket::TEXT, text.as_bytes(), &mut self.unwritten),
                WsMessage::Binary { data } => {
                    let data = BASE64.decode(data).context("The gateway's message isn't base64.")?;
                    websocket::frame(websocket::BINARY, &data, &mut self.unwritten);
                }
                WsMessage::Close { code, reason } => {
                    websocket::close(code, &reason, &mut self.unwritten);
                    socket.closing = true;
                }
            }
            socket.taken += 1;
            if socket.closing {
                break;
            }
        }
        if socket.stream.is_some() && socket.taken >= socket.told + DELIVERED_EVERY {
            write_frame(&mut socket.send, &WsMessage::Delivered { count: socket.taken }).await?;
            socket.told = socket.taken;
        }
        Ok(())
    }

    /// Takes up what the gateway kept going while the server updated, or while it waited to.
    async fn resume(&mut self, midway: Midway) -> Next {
        self.set_status(Status::Settling);
        let way = self.listener.way.clone();
        let name = Some(midway.stream().to_string());
        if self.breaks > 0 {
            let wait = RESUME_AGAIN_AFTER[0] * 2u32.pow(self.breaks - 1);
            if self.unless_hung_up(tokio::time::sleep(wait)).await.is_none() {
                return self.abandon(name, Next::Close);
            }
        }
        match midway {
            Midway::Response { stream, thread, from, framing, keep_alive, bodiless, call } => {
                let asked = GatewayRequest::Resume { stream: stream.clone(), from };
                let resumed = retrying(|| async {
                    let (mut send, recv) = way.tunnel.open(&asked).await?;
                    send.finish()?;
                    anyhow::Ok(recv)
                });
                let Some(resumed) = self.unless_hung_up(resumed).await else { return self.abandon(name, Next::Close) };
                match resumed {
                    Ok(recv) => {
                        let mut answer = Answer::new(Some(stream), thread, recv, keep_alive);
                        answer.framing = framing;
                        answer.bodiless = bodiless;
                        answer.from = from;
                        answer.call = call;
                        Next::Answer(answer)
                    }
                    Err(error) => {
                        tracing::warn!("couldn't take up an answer from the gateway: {error:#}");
                        if framing.is_some() {
                            return self.abandon(name, Next::Close);
                        }
                        self.unwritten.extend(refusal(502, &motile_protocol::error_text(&error), false));
                        self.abandon(name, Next::Finish)
                    }
                }
            }
            Midway::Socket { stream, thread, inbound, taken, acked, unacked } => {
                let asked = GatewayRequest::ResumeSocket { stream: stream.clone(), from: taken };
                // The messages the gateway didn't take are sent again on each try.
                let reopened = retrying(|| async {
                    let (mut send, mut recv) = way.tunnel.open(&asked).await?;
                    let received = match read_head(&mut recv).await? {
                        GatewayReply::SocketResumed { received } => received,
                        GatewayReply::Error { message } => return Err(Refused(message).into()),
                        other => return Err(Refused(format!("Your gateway answered {other:?}.")).into()),
                    };
                    for message in unacked.iter().skip(received.saturating_sub(acked) as usize) {
                        write_frame(&mut send, message).await?;
                    }
                    Ok((send, recv, received))
                });
                let Some(reopened) = self.unless_hung_up(reopened).await else {
                    return self.abandon(name, Next::Close);
                };
                match reopened {
                    Ok((send, recv, received)) => {
                        let mut socket = Socket {
                            stream: Some(stream),
                            thread,
                            send,
                            recv,
                            frames: Vec::new(),
                            inbound,
                            taken,
                            told: taken,
                            acked,
                            unacked: unacked.into(),
                            closing: false,
                        };
                        socket.acknowledged(received);
                        Next::Socket(socket)
                    }
                    Err(error) => {
                        tracing::warn!("couldn't take up a WebSocket from the gateway: {error:#}");
                        websocket::close(1011, "The gateway lost the WebSocket.", &mut self.unwritten);
                        self.abandon(name, Next::Finish)
                    }
                }
            }
        }
    }
}

impl Answer {
    fn midway(self) -> Midway {
        let Answer { stream, thread, from, framing, keep_alive, bodiless, call, .. } = self;
        let stream = stream.unwrap_or_default();
        Midway::Response { stream, thread, from, framing, keep_alive, bodiless, call }
    }

    fn new(stream: Option<String>, thread: String, recv: RecvStream, keep_alive: bool) -> Self {
        Self {
            stream,
            thread,
            recv,
            keep_alive,
            bodiless: false,
            frames: Vec::new(),
            head_read: false,
            framing: None,
            from: 0,
            ended: false,
            call: None,
            asks: false,
        }
    }

    /// Takes what came of the answer: its head, then its body.
    fn take(&mut self, way: &Way, bytes: &[u8], out: &mut Vec<u8>) -> anyhow::Result<()> {
        if self.head_read {
            self.from += bytes.len() as u64;
            self.framing.unwrap_or(Framing::Empty).encode(bytes, out);
            return Ok(());
        }
        self.frames.extend_from_slice(bytes);
        let Some(head) = take_frame::<GatewayReply>(&mut self.frames)? else { return Ok(()) };
        self.take_head(way, head, out)?;
        let body = std::mem::take(&mut self.frames);
        match body.is_empty() {
            true => Ok(()),
            false => self.take(way, &body, out),
        }
    }

    /// Writes the head out, unless it was before the answer was carried.
    fn take_head(&mut self, way: &Way, head: GatewayReply, out: &mut Vec<u8>) -> anyhow::Result<()> {
        self.head_read = true;
        if self.framing.is_some() {
            if let GatewayReply::Error { message } = head {
                bail!(message);
            }
            return Ok(());
        }
        let asks = |headers: &[(String, String)]| {
            headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(MCP_NEEDS_APPROVAL))
        };
        match head {
            GatewayReply::HttpHead { headers, .. } if self.call.is_some() && asks(&headers) => {
                self.asks = true;
                self.framing = Some(Framing::Empty);
            }
            GatewayReply::HttpHead { status, headers, account } => {
                way.tunnel.answered(&self.thread, account);
                way.tunnel.note_limit(&self.thread, status, &headers);
                let framing = Framing::of(status, self.keep_alive, self.bodiless);
                http1::head(status, &passed_back(headers), framing, self.keep_alive, out);
                self.framing = Some(framing);
            }
            GatewayReply::Error { message } => {
                out.extend(refusal(502, &message, self.keep_alive));
                self.framing = Some(Framing::Empty);
            }
            other => bail!("Your gateway answered {other:?}."),
        }
        Ok(())
    }

    fn end(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        if !self.head_read {
            if self.framing.is_some() {
                bail!("Your gateway hung up.");
            }
            out.extend(refusal(502, "Your gateway hung up.", self.keep_alive));
            self.framing = Some(Framing::Empty);
        }
        self.framing.unwrap_or(Framing::Empty).end(out);
        self.ended = true;
        Ok(())
    }
}

/// Opens a stream to the gateway with `request`, resumable under a name of its own where the
/// gateway resumes.
async fn open(way: &Way, request: GatewayRequest) -> anyhow::Result<(SendStream, RecvStream, Can, Option<String>)> {
    let name = uuid::Uuid::new_v4().simple().to_string();
    let resumable = |can: Can| match can.resumes {
        true => GatewayRequest::Resumable { stream: name.clone(), request: Box::new(request) },
        false => request,
    };
    let (send, recv, can) = way.tunnel.open_with(resumable).await?;
    Ok((send, recv, can, can.resumes.then_some(name)))
}

/// Sends `request` with its body, compressed where the gateway takes it so and `compress` says,
/// and answers with the name the gateway keeps it by and the stream its answer comes on.
async fn ask(
    way: &Way,
    request: GatewayRequest,
    body: Vec<u8>,
    compress: bool,
) -> anyhow::Result<(Option<String>, RecvStream)> {
    let (mut send, recv, can, stream) = open(way, request).await?;
    let body = match compress && can.compresses {
        true => tokio::task::spawn_blocking(move || zstd::bulk::compress(&body, ZSTD_LEVEL)).await??,
        false => body,
    };
    send.write_all(&body).await?;
    send.finish()?;
    Ok((stream, recv))
}

/// The gateway refused to take a stream up again, which trying again won't change.
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Tries `attempt` until it works, the gateway refuses, or the gateway no longer keeps the stream.
async fn retrying<T, F, Tried>(mut attempt: F) -> anyhow::Result<T>
where
    F: FnMut() -> Tried,
    Tried: Future<Output = anyhow::Result<T>>,
{
    let until = Instant::now() + RESUME_WITHIN;
    let [mut wait, longest] = RESUME_AGAIN_AFTER;
    loop {
        let tried = tokio::time::timeout_at(until, attempt()).await;
        match tried.unwrap_or_else(|_| Err(anyhow::anyhow!("Your gateway didn't answer in time."))) {
            Ok(done) => return Ok(done),
            Err(error) if error.is::<Refused>() || Instant::now() + wait >= until => return Err(error),
            Err(error) => tracing::debug!("couldn't reach the gateway to take a stream up again: {error:#}"),
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(longest);
    }
}

async fn read_head(recv: &mut RecvStream) -> anyhow::Result<GatewayReply> {
    let head = tokio::time::timeout(HEAD_WITHIN, read_frame(recv)).await.context("Your gateway didn't answer.")?;
    head?.context("Your gateway hung up.")
}

/// The first whole frame in `frames`, which is taken out of it.
fn take_frame<T: DeserializeOwned>(frames: &mut Vec<u8>) -> anyhow::Result<Option<T>> {
    let Some(length) = frames.get(..4) else { return Ok(None) };
    let length = u32::from_be_bytes(length.try_into().expect("four bytes")) as usize;
    if length > MAX_FRAME {
        bail!("The gateway's message is too large.");
    }
    let Some(body) = frames.get(4..4 + length) else { return Ok(None) };
    let value = serde_json::from_slice(body).context("The gateway's message can't be read.")?;
    frames.drain(..4 + length);
    Ok(Some(value))
}
