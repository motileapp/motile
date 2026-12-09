//! What the gateway answers a server with: an HTTP response, or the backend's side of a WebSocket.
//! The upstream request writes into it and one of the server's streams at a time writes it out.
//! When the server updates in place it carries its resumable requests (`Carry`): the gateway lets
//! go of their streams and keeps them going on their own for a while, and the server's next program
//! takes each up where the last one left off. Any other end of the server's stream cancels the
//! request upstream at once.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iroh::endpoint::{RecvStream, SendStream};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::gateway_wire::{CarriedStream, GatewayReply, WsMessage};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

/// How long a carried request goes on with no server to take it up.
pub const KEPT_FOR: Duration = Duration::from_secs(120);
/// How much of a resumable response is kept to be written out again; past it the response can no
/// longer be carried.
const MAX_KEPT: usize = 64 * 1024 * 1024;
/// How much of what a WebSocket's server hasn't said it passed on is kept.
const MAX_UNDELIVERED: usize = 64 * 1024 * 1024;
/// How much of a response is written in one go.
const WRITE_AT_MOST: usize = 64 * 1024;
/// How often the requests that ended and the carried ones nobody took up are forgotten.
const SWEEP_EVERY: Duration = Duration::from_secs(10);
/// Ends a server's stream that another took over, so that it isn't taken for the answer's end.
const TAKEN_OVER: u32 = 1;

type Key = (String, String);

/// The account's resumable requests, by the server that sent them and its name for them.
pub struct Kept {
    streams: Mutex<HashMap<Key, Stream>>,
}

#[derive(Clone)]
enum Stream {
    Response(Arc<Response>),
    Socket(Arc<Socket>),
}

impl Stream {
    fn finished(&self) -> bool {
        match self {
            Stream::Response(response) => response.state().owner.finished(),
            Stream::Socket(socket) => socket.state().owner.finished(),
        }
    }
}

impl Kept {
    pub fn new() -> Arc<Self> {
        let kept = Arc::new(Self { streams: Mutex::default() });
        let weak = Arc::downgrade(&kept);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(SWEEP_EVERY).await;
                let Some(kept) = weak.upgrade() else { return };
                kept.streams().retain(|_, stream| !stream.finished());
            }
        });
        kept
    }

    fn streams(&self) -> MutexGuard<'_, HashMap<Key, Stream>> {
        self.streams.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn key(server: &str, name: &str) -> Key {
        (server.to_string(), name.to_string())
    }

    /// Keeps `response` under `name`; `false` when the server already has a request of that name.
    pub fn keep_response(&self, server: &str, name: &str, response: Arc<Response>) -> bool {
        self.keep(server, name, Stream::Response(response))
    }

    pub fn keep_socket(&self, server: &str, name: &str, socket: Arc<Socket>) -> bool {
        self.keep(server, name, Stream::Socket(socket))
    }

    fn keep(&self, server: &str, name: &str, stream: Stream) -> bool {
        let mut streams = self.streams();
        let key = Self::key(server, name);
        if streams.contains_key(&key) {
            return false;
        }
        streams.insert(key, stream);
        true
    }

    pub fn response(&self, server: &str, name: &str) -> Option<Arc<Response>> {
        match self.streams().get(&Self::key(server, name)) {
            Some(Stream::Response(response)) => Some(response.clone()),
            _ => None,
        }
    }

    pub fn socket(&self, server: &str, name: &str) -> Option<Arc<Socket>> {
        match self.streams().get(&Self::key(server, name)) {
            Some(Stream::Socket(socket)) => Some(socket.clone()),
            _ => None,
        }
    }

    /// The servers and names of the requests kept.
    pub fn names(&self) -> Vec<(String, String)> {
        self.streams().keys().cloned().collect()
    }

    /// Stops the server's request of `name`, which it gave up on.
    pub fn abandon(&self, server: &str, name: &str) {
        let stream = self.streams().get(&Self::key(server, name)).cloned();
        match stream {
            Some(Stream::Response(response)) => {
                response.state().owner.abandon();
                response.notify();
            }
            Some(Stream::Socket(socket)) => {
                let mut state = socket.state();
                state.owner.abandon();
                if let Some(taking) = state.taking.take() {
                    taking.abort();
                }
                drop(state);
                socket.notify();
            }
            None => {}
        }
    }

    /// Lets go of the server's streams of `names` and keeps each request going on its own.
    pub fn carry(&self, server: &str, names: Vec<String>) -> Vec<CarriedStream> {
        names
            .into_iter()
            .map(|name| {
                let stream = self.streams().get(&Self::key(server, &name)).cloned();
                let (kept, received) = match stream {
                    Some(Stream::Response(response)) => (response.carry(), None),
                    Some(Stream::Socket(socket)) => match socket.carry() {
                        Some(received) => (true, Some(received)),
                        None => (false, None),
                    },
                    None => (false, None),
                };
                CarriedStream { stream: name, kept, received }
            })
            .collect()
    }
}

/// Which of the server's streams writes a request's answer out. Each that takes it up gets a number
/// of its own, and stops once another takes over.
#[derive(Default)]
struct Owner {
    current: Option<u64>,
    taken: u64,
    /// Carried: nobody owns it, and it goes on until then.
    held_until: Option<Instant>,
    /// Until when it was held, when the owner took it up from being carried.
    taken_up: Option<Instant>,
    /// Its stream ended without being carried: the request stops.
    cancelled: bool,
    /// When the upstream request ended. What its server hasn't read yet may still be carried.
    done_at: Option<Instant>,
}

impl Owner {
    fn take(&mut self) -> u64 {
        // One that takes over from an owner that took it up keeps how long it was held.
        if self.held() {
            self.taken_up = self.held_until;
        } else if self.current.is_none() {
            self.taken_up = None;
        }
        self.taken += 1;
        self.current = Some(self.taken);
        self.held_until = None;
        self.taken
    }

    fn owns(&self, number: u64) -> bool {
        self.current == Some(number)
    }

    /// The owner `number` wrote everything out.
    fn release(&mut self, number: u64) {
        if self.owns(number) {
            self.current = None;
        }
    }

    /// The owner `number` let go before the end, without the stream being carried. One that took
    /// it up after an update leaves it held for as long as it was, for the server to take up again
    /// should its connection have broken: a server that gives up on it says so (`abandon`).
    fn leave(&mut self, number: u64) {
        if !self.owns(number) {
            return;
        }
        self.current = None;
        match self.taken_up.take() {
            Some(until) => self.held_until = Some(until),
            None => self.cancelled = true,
        }
    }

    fn abandon(&mut self) {
        self.current = None;
        self.held_until = None;
        self.taken_up = None;
        self.cancelled = true;
    }

    fn done(&mut self) {
        self.done_at = Some(Instant::now());
    }

    fn is_done(&self) -> bool {
        self.done_at.is_some()
    }

    fn held(&self) -> bool {
        self.held_until.is_some_and(|until| Instant::now() < until)
    }

    fn done_lately(&self) -> bool {
        self.done_at.is_some_and(|at| at.elapsed() < KEPT_FOR)
    }

    /// The upstream request is to go on.
    fn wanted(&self) -> bool {
        !self.cancelled && (self.current.is_some() || self.held())
    }

    fn carriable(&self) -> bool {
        !self.cancelled && (self.current.is_some() || self.held() || self.done_lately())
    }

    fn carry(&mut self) {
        self.current = None;
        self.held_until = Some(Instant::now() + KEPT_FOR);
    }

    /// Nobody writes it out, nor will.
    fn finished(&self) -> bool {
        !self.carriable() && self.current.is_none()
    }
}

/// Waits until `wanted` says the request is no longer wanted.
async fn until_unwanted(changed: &watch::Sender<()>, wanted: impl Fn() -> (bool, Option<Instant>)) {
    let mut changes = changed.subscribe();
    loop {
        changes.mark_unchanged();
        let (still, held_until) = wanted();
        if !still {
            return;
        }
        match held_until {
            Some(until) => {
                tokio::select! {
                    _ = changes.changed() => {}
                    _ = tokio::time::sleep_until(until.into()) => {}
                }
            }
            None => {
                let _ = changes.changed().await;
            }
        }
    }
}

/// An HTTP request's answer: its head, then its body as it comes.
pub struct Response {
    resumable: bool,
    state: Mutex<ResponseState>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct ResponseState {
    head: Option<GatewayReply>,
    body: Vec<u8>,
    /// Where `body` starts in the whole, once its start was let go of.
    base: u64,
    /// How far the owner wrote out, as far as nothing has to be written again.
    written: u64,
    /// The request's body was read in full, so the request goes on without the server's stream.
    read_whole: bool,
    /// Too much of it to keep: written out once, never carried.
    too_long: bool,
    owner: Owner,
}

impl Response {
    /// The response, already owned by the stream that sent the request.
    pub fn new(resumable: bool) -> (Arc<Self>, u64) {
        let response = Arc::new(Self { resumable, state: Mutex::default(), changed: watch::Sender::new(()) });
        let owner = response.state().owner.take();
        (response, owner)
    }

    fn state(&self) -> MutexGuard<'_, ResponseState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self) {
        self.changed.send_replace(());
    }

    /// The request's body is read: from now on it can be carried.
    pub fn read_whole(&self) {
        self.state().read_whole = true;
    }

    pub fn head(&self, head: GatewayReply) {
        self.state().head = Some(head);
        self.notify();
    }

    /// Adds to the body. `false` once nobody wants it: the request stops.
    pub fn write(&self, bytes: &[u8]) -> bool {
        let wanted = {
            let mut state = self.state();
            state.body.extend_from_slice(bytes);
            // A carried response stays whole: the server it was carried for takes it up.
            if state.body.len() > MAX_KEPT && state.owner.current.is_some() {
                state.too_long = true;
            }
            if !self.resumable || state.too_long {
                let written = (state.written - state.base) as usize;
                state.body.drain(..written);
                state.base = state.written;
            }
            state.owner.wanted()
        };
        self.notify();
        wanted
    }

    /// The body ended. Before its head, the request failed with `failure`.
    pub fn finish(&self, failure: Option<String>) {
        {
            let mut state = self.state();
            if state.head.is_none() {
                let message = failure.unwrap_or_else(|| "Your gateway couldn't answer.".to_string());
                state.head = Some(GatewayReply::Error { message });
            }
            state.owner.done();
        }
        self.notify();
    }

    /// Resolves once nobody wants the response any more, which stops the request.
    pub async fn unwanted(&self) {
        until_unwanted(&self.changed, || {
            let state = self.state();
            (state.owner.wanted(), state.owner.held_until)
        })
        .await;
    }

    /// Lets go of the current owner and keeps the request going. `false` when it can't be carried.
    fn carry(&self) -> bool {
        let carried = {
            let mut state = self.state();
            let carriable = self.resumable && state.read_whole && !state.too_long && state.owner.carriable();
            if carriable {
                state.owner.carry();
            }
            carriable
        };
        self.notify();
        carried
    }

    /// Takes the response up from byte `from` of its body on. `None` when that is no longer kept.
    pub fn resume(&self, from: u64) -> Option<u64> {
        let mut state = self.state();
        let end = state.base + state.body.len() as u64;
        if !self.resumable || state.too_long || from < state.base || from > end || state.owner.finished() {
            return None;
        }
        let owner = state.owner.take();
        state.written = from;
        drop(state);
        self.notify();
        Some(owner)
    }

    /// Writes out the head and the body from byte `from` on for `owner`, until the body ends,
    /// another owner takes over, or the server's stream ends.
    pub async fn serve(self: Arc<Self>, mut send: SendStream, owner: u64, from: u64) {
        let wrote_it_all = self.write_out(&mut send, owner, from).await;
        match wrote_it_all {
            true => self.state().owner.release(owner),
            false => {
                self.state().owner.leave(owner);
                let _ = send.reset(TAKEN_OVER.into());
            }
        }
        self.notify();
    }

    async fn write_out(&self, send: &mut SendStream, owner: u64, from: u64) -> bool {
        enum Next {
            Head(Box<GatewayReply>),
            Bytes(Vec<u8>),
            End,
            Wait,
            Lost,
        }
        let mut changes = self.changed.subscribe();
        let stopped = send.stopped();
        tokio::pin!(stopped);
        let mut head_written = false;
        let mut at = from;
        loop {
            changes.mark_unchanged();
            let next = {
                let mut state = self.state();
                if !state.owner.owns(owner) || at < state.base {
                    Next::Lost
                } else if !head_written {
                    state.head.clone().map(|head| Next::Head(Box::new(head))).unwrap_or(Next::Wait)
                } else {
                    state.written = state.written.max(at);
                    let start = (at - state.base) as usize;
                    let end = state.body.len().min(start + WRITE_AT_MOST);
                    match start < end {
                        true => Next::Bytes(state.body[start..end].to_vec()),
                        false if state.owner.is_done() => Next::End,
                        false => Next::Wait,
                    }
                }
            };
            match next {
                Next::Lost => return false,
                Next::Head(head) => {
                    let failed = matches!(*head, GatewayReply::Error { .. });
                    if write_frame(send, &head).await.is_err() {
                        return false;
                    }
                    if failed {
                        let _ = send.finish();
                        return true;
                    }
                    head_written = true;
                }
                Next::Bytes(bytes) => {
                    if send.write_all(&bytes).await.is_err() {
                        return false;
                    }
                    at += bytes.len() as u64;
                }
                Next::End => {
                    let _ = send.finish();
                    return true;
                }
                Next::Wait => {
                    tokio::select! {
                        _ = changes.changed() => {}
                        _ = &mut stopped => return false,
                    }
                }
            }
        }
    }
}

/// A WebSocket: the backend's messages, kept until the server says it passed them on, and the
/// server's, counted.
pub struct Socket {
    resumable: bool,
    state: Mutex<SocketState>,
    changed: watch::Sender<()>,
    to_backend: mpsc::Sender<WsMessage>,
}

#[derive(Default)]
struct SocketState {
    sent: VecDeque<WsMessage>,
    sent_bytes: usize,
    /// How many of the backend's messages came before `sent`.
    base: u64,
    /// How many of the server's messages went on to the backend.
    received: u64,
    /// The task that takes the owner's messages.
    taking: Option<AbortHandle>,
    owner: Owner,
}

impl SocketState {
    /// Lets go of the backend's messages up to the `count`th.
    fn forget_up_to(&mut self, count: u64) {
        while self.base < count {
            let Some(message) = self.sent.pop_front() else { break };
            self.sent_bytes -= size_of(&message);
            self.base += 1;
        }
    }
}

impl Socket {
    /// The socket, and the server's messages to pass on to the backend.
    /// The socket, already owned by the stream that opened it so that it is never taken for
    /// finished, the server's messages to pass on to the backend, and that owner.
    pub fn new(resumable: bool) -> (Arc<Self>, mpsc::Receiver<WsMessage>, u64) {
        let (to_backend, from_server) = mpsc::channel(16);
        let socket = Arc::new(Self { resumable, state: Mutex::default(), changed: watch::Sender::new(()), to_backend });
        let owner = socket.state().owner.take();
        (socket, from_server, owner)
    }

    fn state(&self) -> MutexGuard<'_, SocketState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self) {
        self.changed.send_replace(());
    }

    /// A message from the backend for the server. `false` once the socket is to close: nobody reads
    /// it, or its server stopped saying what it passed on.
    pub fn send(&self, message: WsMessage) -> bool {
        let wanted = {
            let mut state = self.state();
            state.sent_bytes += size_of(&message);
            state.sent.push_back(message);
            state.owner.wanted() && state.sent_bytes <= MAX_UNDELIVERED
        };
        self.notify();
        wanted
    }

    /// Closes the server's side once what was sent is written out, unless it was closed already.
    pub fn close(&self, code: u16, reason: &str) {
        if self.state().owner.is_done() {
            return;
        }
        self.send(WsMessage::Close { code, reason: reason.to_string() });
        self.state().owner.done();
        self.notify();
    }

    /// Resolves once nobody reads the socket any more, nor will: it closes.
    pub async fn unwanted(&self) {
        until_unwanted(&self.changed, || {
            let state = self.state();
            (state.owner.wanted(), state.owner.held_until)
        })
        .await;
    }

    /// Takes the server's messages from `recv` and writes the backend's out to `send`.
    pub fn start(self: &Arc<Self>, send: SendStream, recv: RecvStream, owner: u64) {
        self.run(send, recv, owner, 0);
    }

    /// Lets go of the server's streams and keeps the socket open. Answers how many of the server's
    /// messages went on to the backend; `None` when it can't be carried.
    fn carry(&self) -> Option<u64> {
        let received = {
            let mut state = self.state();
            if !self.resumable || !state.owner.carriable() {
                return None;
            }
            state.owner.carry();
            if let Some(taking) = state.taking.take() {
                taking.abort();
            }
            state.received
        };
        self.notify();
        Some(received)
    }

    /// Takes the socket up again on the server's new streams, from the backend's `from`th message
    /// on: answers `SocketResumed`, then goes on as `start` does.
    pub async fn resume(self: Arc<Self>, mut send: SendStream, recv: RecvStream, from: u64) {
        let taken = {
            let mut state = self.state();
            let end = state.base + state.sent.len() as u64;
            match self.resumable && !state.owner.finished() && (state.base..=end).contains(&from) {
                true => {
                    if let Some(taking) = state.taking.take() {
                        taking.abort();
                    }
                    Some((state.owner.take(), state.received))
                }
                false => None,
            }
        };
        let Some((owner, received)) = taken else {
            let message = "This WebSocket is no longer kept.".to_string();
            let _ = write_frame(&mut send, &GatewayReply::Error { message }).await;
            let _ = send.finish();
            return;
        };
        self.notify();
        if write_frame(&mut send, &GatewayReply::SocketResumed { received }).await.is_err() {
            self.state().owner.leave(owner);
            self.notify();
            return;
        }
        self.run(send, recv, owner, from);
    }

    fn run(self: &Arc<Self>, mut send: SendStream, recv: RecvStream, owner: u64, from: u64) {
        let taking = tokio::spawn(self.clone().take_messages(recv, owner));
        {
            let mut state = self.state();
            if !state.owner.owns(owner) {
                taking.abort();
                let _ = send.reset(TAKEN_OVER.into());
                return;
            }
            state.taking = Some(taking.abort_handle());
        }
        let socket = self.clone();
        tokio::spawn(async move {
            match socket.write_out(&mut send, owner, from).await {
                true => socket.state().owner.release(owner),
                false => {
                    socket.state().owner.leave(owner);
                    let _ = send.reset(TAKEN_OVER.into());
                }
            }
            socket.notify();
        });
    }

    async fn take_messages(self: Arc<Self>, mut recv: RecvStream, owner: u64) {
        loop {
            let message = match read_frame::<_, WsMessage>(&mut recv).await {
                Ok(Some(message)) => message,
                Ok(None) => WsMessage::Close { code: 1000, reason: String::new() },
                Err(_) => break,
            };
            if let WsMessage::Delivered { count } = message {
                let mut state = self.state();
                if state.owner.owns(owner) {
                    state.forget_up_to(count);
                }
                continue;
            }
            let closing = matches!(message, WsMessage::Close { .. });
            // The backend's socket is gone, and the server's side closes with it.
            let Ok(permit) = self.to_backend.reserve().await else { return };
            {
                let mut state = self.state();
                if !state.owner.owns(owner) {
                    return;
                }
                state.received += 1;
                permit.send(message);
            }
            self.notify();
            if closing {
                return;
            }
        }
        self.state().owner.leave(owner);
        self.notify();
    }

    /// Whether everything was written out and the server's side finished.
    async fn write_out(&self, send: &mut SendStream, owner: u64, from: u64) -> bool {
        let mut changes = self.changed.subscribe();
        let stopped = send.stopped();
        tokio::pin!(stopped);
        let mut at = from;
        let mut told = None;
        loop {
            changes.mark_unchanged();
            let (next, done, received) = {
                let mut state = self.state();
                if !state.owner.owns(owner) || at < state.base {
                    return false;
                }
                if !self.resumable {
                    state.forget_up_to(at);
                }
                (state.sent.get((at - state.base) as usize).cloned(), state.owner.is_done(), state.received)
            };
            // The server forgets the messages the backend took.
            if self.resumable && told != Some(received) {
                if write_frame(send, &WsMessage::Delivered { count: received }).await.is_err() {
                    return false;
                }
                told = Some(received);
                continue;
            }
            match (next, done) {
                (Some(message), _) => {
                    if write_frame(send, &message).await.is_err() {
                        return false;
                    }
                    at += 1;
                }
                (None, true) => {
                    let _ = send.finish();
                    return true;
                }
                (None, false) => {
                    tokio::select! {
                        _ = changes.changed() => {}
                        _ = &mut stopped => return false,
                    }
                }
            }
        }
    }
}

fn size_of(message: &WsMessage) -> usize {
    let content = match message {
        WsMessage::Text { text } => text.len(),
        WsMessage::Binary { data } => data.len(),
        WsMessage::Close { reason, .. } => reason.len(),
        WsMessage::Delivered { .. } => 0,
    };
    content + 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_taken_up_after_an_update_stays_held_when_its_stream_breaks_until_its_server_gives_up() {
        let mut owner = Owner::default();
        let first = owner.take();
        owner.carry();
        let until = owner.held_until;
        let resumed = owner.take();
        owner.leave(first);
        assert!(owner.owns(resumed), "an old owner can't let go");
        let retried = owner.take();
        owner.leave(retried);
        assert_eq!((owner.held_until, owner.cancelled), (until, false), "a retry keeps how long it was held");
        owner.take();
        owner.abandon();
        assert!(owner.cancelled && !owner.wanted());

        let mut never_carried = Owner::default();
        let only = never_carried.take();
        never_carried.leave(only);
        assert!(never_carried.cancelled);
    }
}
