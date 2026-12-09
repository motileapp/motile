//! The server's HTTP listener on the loopback interface where its agents reach the `motile` tools.
//! The gateway's is `gateway/listener.rs`, which also carries the answers under way. Its connections can be handed to the new program as the server updates in
//! place: a connection is detached only where no byte of a response has been written, with the
//! bytes of the request it is in, and the new program serves it from there. The agent sees nothing
//! but a slower reply.
//!
//! Clients keep a connection for one request at a time, as Node's and Rust's do, so the bytes read
//! since the last response ended are the request in progress.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use http_body::Frame;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// The most connections one listener hands over; past it the update waits for another moment.
pub const MAX_DETACHED: usize = 512;
/// How much room a connection keeps for the start of its next request.
const TEE_KEPT: usize = 64 * 1024;

/// A connection handed to the new program: its socket and the bytes of the request it was in.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Detached {
    pub fd: RawFd,
    pub replay: Vec<u8>,
}

/// What a listener hands over: its socket and its detached connections.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Handed {
    pub listener: RawFd,
    pub port: u16,
    pub detached: Vec<Detached>,
}

/// One listener and its connections.
pub struct Listener {
    router: Router,
    port: u16,
    listener_fd: RawFd,
    state: Arc<ListenerState>,
}

struct ListenerState {
    /// From the fence on, no new request is read: connections between requests detach.
    fenced: watch::Sender<bool>,
    /// Accepting is to stop, so that the connections can be counted for good.
    sealed: watch::Sender<bool>,
    /// The accept loop may still accept a connection: it hasn't seen the seal yet.
    accepting: AtomicBool,
    connections: Mutex<HashMap<u64, Arc<Shared>>>,
    detached: Mutex<Vec<(OwnedFd, Vec<u8>)>>,
    /// The connections upgraded to a WebSocket that are still open.
    upgrades: Arc<AtomicUsize>,
    next_id: AtomicU64,
}

impl Default for ListenerState {
    fn default() -> Self {
        Self {
            fenced: watch::Sender::new(false),
            sealed: watch::Sender::new(false),
            accepting: AtomicBool::new(true),
            connections: Mutex::default(),
            detached: Mutex::default(),
            upgrades: Arc::default(),
            next_id: AtomicU64::new(0),
        }
    }
}

impl ListenerState {
    fn connections(&self) -> MutexGuard<'_, HashMap<u64, Arc<Shared>>> {
        self.connections.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn detached(&self) -> MutexGuard<'_, Vec<(OwnedFd, Vec<u8>)>> {
        self.detached.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What a connection's task and its IO share.
struct Shared {
    fenced: watch::Receiver<bool>,
    /// Requests whose response hasn't been written in full.
    in_service: AtomicUsize,
    /// Upgraded to a WebSocket: never handed over.
    upgraded: AtomicBool,
    upgrades: Arc<AtomicUsize>,
    /// A response is written and not yet flushed.
    dirty: AtomicBool,
    /// What was read since the last response ended.
    tee: Mutex<Vec<u8>>,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn new(fenced: watch::Receiver<bool>, upgrades: Arc<AtomicUsize>, replay: &[u8]) -> Self {
        Self {
            fenced,
            in_service: AtomicUsize::new(0),
            upgraded: AtomicBool::new(false),
            upgrades,
            dirty: AtomicBool::new(false),
            tee: Mutex::new(replay.to_vec()),
            waker: Mutex::new(None),
        }
    }

    fn fenced(&self) -> bool {
        *self.fenced.borrow()
    }

    fn tee(&self) -> MutexGuard<'_, Vec<u8>> {
        self.tee.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wake(&self) {
        if let Some(waker) = self.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            waker.wake();
        }
    }

    /// Whether the connection can be handed over as it is now.
    fn detachable(&self) -> bool {
        if self.upgraded.load(Ordering::SeqCst) || self.dirty.load(Ordering::SeqCst) {
            return false;
        }
        self.in_service.load(Ordering::SeqCst) == 0
    }

    fn reading_stops(&self) -> bool {
        self.fenced() && self.in_service.load(Ordering::SeqCst) == 0 && !self.upgraded.load(Ordering::SeqCst)
    }
}

impl Listener {
    /// Serves `router` on a port of the loopback interface that the system picks, or on the
    /// listener and connections the previous program handed over. Those wait for `reopen`, once
    /// what `router` reaches is in place.
    pub async fn serve(router: Router, handed: Option<Handed>) -> io::Result<Arc<Self>> {
        let adopted = handed.is_some();
        let (listener, detached) = match handed {
            Some(handed) => {
                crate::cutover::fds::set_cloexec(handed.listener, true)?;
                let listener = unsafe { std::net::TcpListener::from_raw_fd(handed.listener) };
                listener.set_nonblocking(true)?;
                (TcpListener::from_std(listener)?, handed.detached)
            }
            None => (TcpListener::bind(("127.0.0.1", 0)).await?, Vec::new()),
        };
        let port = listener.local_addr()?.port();
        let listener_fd = listener.as_raw_fd();
        let state = Arc::new(ListenerState::default());
        if adopted {
            state.fenced.send_replace(true);
        }
        let served = Arc::new(Self { router: router.clone(), port, listener_fd, state: state.clone() });
        for Detached { fd, replay } in detached {
            crate::cutover::fds::set_cloexec(fd, true)?;
            let stream = unsafe { std::net::TcpStream::from_raw_fd(fd) };
            stream.set_nonblocking(true)?;
            served.connect(TcpStream::from_std(stream)?, router.clone(), replay);
        }
        let accepting = served.clone();
        tokio::spawn(async move {
            let mut sealed = state.sealed.subscribe();
            loop {
                if *sealed.borrow_and_update() {
                    state.accepting.store(false, Ordering::SeqCst);
                    if sealed.wait_for(|sealed| !sealed).await.is_err() {
                        return;
                    }
                    state.accepting.store(true, Ordering::SeqCst);
                    continue;
                }
                tokio::select! {
                    accepted = listener.accept() => match accepted {
                        Ok((stream, _)) => accepting.connect(stream, router.clone(), Vec::new()),
                        Err(error) => {
                            tracing::warn!("couldn't accept a connection: {error}");
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    },
                    _ = sealed.changed() => {}
                }
            }
        });
        Ok(served)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    fn connect(self: &Arc<Self>, stream: TcpStream, router: Router, replay: Vec<u8>) {
        let id = self.state.next_id.fetch_add(1, Ordering::SeqCst);
        let shared = Arc::new(Shared::new(self.state.fenced.subscribe(), self.state.upgrades.clone(), &replay));
        self.state.connections().insert(id, shared.clone());
        let listener = self.clone();
        tokio::spawn(async move {
            if let Some((fd, replay)) = drive(stream, router, shared, replay).await {
                let mut detached = listener.state.detached();
                // The update may have been given up since the connection detached.
                match *listener.state.fenced.borrow() {
                    true => detached.push((fd, replay)),
                    false => {
                        drop(detached);
                        listener.serve_again(fd, replay);
                    }
                }
            }
            listener.state.connections().remove(&id);
        });
    }

    fn serve_again(self: &Arc<Self>, fd: OwnedFd, replay: Vec<u8>) {
        match TcpStream::from_std(std::net::TcpStream::from(fd)) {
            Ok(stream) => self.connect(stream, self.router.clone(), replay),
            Err(error) => tracing::warn!("couldn't serve a connection again: {error}"),
        }
    }

    /// Stops reading new requests: connections between two requests detach.
    pub fn fence(&self) {
        self.state.fenced.send_replace(true);
        for shared in self.state.connections().values() {
            shared.wake();
        }
    }

    /// Requests that were read before the fence and still have to be answered.
    pub fn in_flight(&self) -> usize {
        self.state.connections().values().filter(|shared| !shared.detachable()).count()
    }

    /// Connections upgraded to a WebSocket that are still open, which can't be handed over.
    pub fn upgraded(&self) -> usize {
        self.state.upgrades.load(Ordering::SeqCst)
    }

    /// Stops accepting. What connects meanwhile waits in the listener's backlog for the new
    /// program. `None` when there are more connections than can be handed over, or one hasn't
    /// detached yet.
    pub fn seal(&self) -> Option<Handed> {
        self.state.sealed.send_replace(true);
        if self.state.accepting.load(Ordering::SeqCst) {
            return None;
        }
        let pending = self.state.connections().len();
        let detached = self.state.detached();
        if pending > 0 || detached.len() > MAX_DETACHED {
            return None;
        }
        let detached =
            detached.iter().map(|(fd, replay)| Detached { fd: fd.as_raw_fd(), replay: replay.clone() }).collect();
        Some(Handed { listener: self.listener_fd, port: self.port, detached })
    }

    /// Serves again as before: the update was given up.
    pub fn reopen(self: &Arc<Self>) {
        self.state.sealed.send_replace(false);
        self.state.fenced.send_replace(false);
        let detached = std::mem::take(&mut *self.state.detached());
        for (fd, replay) in detached {
            self.serve_again(fd, replay);
        }
        for shared in self.state.connections().values() {
            shared.wake();
        }
    }
}

/// Serves the connection until it ends, or until it detaches with the bytes of its request.
async fn drive(stream: TcpStream, router: Router, shared: Arc<Shared>, replay: Vec<u8>) -> Option<(OwnedFd, Vec<u8>)> {
    let fd = stream.as_raw_fd();
    let io = Tee { stream, shared: shared.clone(), replay, replayed: 0 };
    let service = Tracked { inner: TowerToHyperService::new(router), shared: shared.clone() };
    let connection = http1::Builder::new().serve_connection(TokioIo::new(io), service).with_upgrades();
    let mut connection = std::pin::pin!(connection);
    loop {
        let detach = std::future::poll_fn(|cx| {
            if let Poll::Ready(result) = connection.as_mut().poll(cx) {
                if let Err(error) = result {
                    tracing::debug!("a connection ended: {error}");
                }
                return Poll::Ready(false);
            }
            *shared.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cx.waker().clone());
            if shared.fenced() && shared.detachable() {
                return Poll::Ready(true);
            }
            Poll::Pending
        })
        .await;
        if !detach {
            return None;
        }
        let kept = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if kept >= 0 {
            // The connection's own socket closes here; the copy keeps it open for the new program.
            return Some((unsafe { OwnedFd::from_raw_fd(kept) }, std::mem::take(&mut *shared.tee())));
        }
        // Kept here instead, which holds the update back until it is given up.
        tracing::warn!("couldn't keep a connection to hand over: {}", io::Error::last_os_error());
        let _ = shared.fenced.clone().wait_for(|fenced| !fenced).await;
    }
}

/// The connection's socket, behind the bytes the previous program had read of the request, and
/// keeping a copy of what it reads until the response ends.
struct Tee {
    stream: TcpStream,
    shared: Arc<Shared>,
    replay: Vec<u8>,
    replayed: usize,
}

/// A WebSocket's socket is dropped once the WebSocket ends.
impl Drop for Tee {
    fn drop(&mut self) {
        if self.shared.upgraded.load(Ordering::SeqCst) {
            self.shared.upgrades.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl AsyncRead for Tee {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        // A connection taken over waits too, with the request it was in, until the listener reopens.
        if this.shared.reading_stops() {
            return Poll::Pending;
        }
        if this.replayed < this.replay.len() {
            let given = (this.replay.len() - this.replayed).min(buf.remaining());
            buf.put_slice(&this.replay[this.replayed..this.replayed + given]);
            this.replayed += given;
            return Poll::Ready(Ok(()));
        }
        let before = buf.filled().len();
        let read = Pin::new(&mut this.stream).poll_read(cx, buf);
        // What is read while a request is in service is forgotten once it is answered.
        if let Poll::Ready(Ok(())) = read
            && !this.shared.upgraded.load(Ordering::SeqCst)
            && this.shared.in_service.load(Ordering::SeqCst) == 0
        {
            this.shared.tee().extend_from_slice(&buf.filled()[before..]);
        }
        read
    }
}

impl AsyncWrite for Tee {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.shared.dirty.store(true, Ordering::SeqCst);
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let flushed = Pin::new(&mut self.stream).poll_flush(cx);
        if let Poll::Ready(Ok(())) = flushed {
            self.shared.dirty.store(false, Ordering::SeqCst);
        }
        flushed
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.shared.dirty.store(true, Ordering::SeqCst);
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

/// The router, counting the requests in service until their responses are written.
#[derive(Clone)]
struct Tracked {
    inner: TowerToHyperService<Router>,
    shared: Arc<Shared>,
}

impl hyper::service::Service<hyper::Request<Incoming>> for Tracked {
    type Response = hyper::Response<InService>;
    type Error = std::convert::Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, request: hyper::Request<Incoming>) -> Self::Future {
        self.shared.in_service.fetch_add(1, Ordering::SeqCst);
        let guard = Serving(self.shared.clone());
        let answered = self.inner.call(request);
        Box::pin(async move {
            let response = answered.await.unwrap_or_else(|never| match never {});
            if response.status() == hyper::StatusCode::SWITCHING_PROTOCOLS
                && !guard.0.upgraded.swap(true, Ordering::SeqCst)
            {
                guard.0.upgrades.fetch_add(1, Ordering::SeqCst);
            }
            Ok(response.map(|body| InService { body, _guard: guard }))
        })
    }
}

/// A request in service, until its response's body is written and dropped.
struct Serving(Arc<Shared>);

impl Drop for Serving {
    fn drop(&mut self) {
        // The response's last bytes are written after its body ends; until they are flushed, the
        // connection can't be handed over.
        self.0.dirty.store(true, Ordering::SeqCst);
        if self.0.in_service.fetch_sub(1, Ordering::SeqCst) == 1 {
            let mut tee = self.0.tee();
            tee.clear();
            tee.shrink_to(TEE_KEPT);
        }
        self.0.wake();
    }
}

struct InService {
    body: Body,
    _guard: Serving,
}

impl http_body::Body for InService {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
    }
}

/// Lets go of a listener's socket and connections as the update hands them over: they stay open
/// for the new program.
pub fn keep_open(handed: &Handed) -> Vec<RawFd> {
    let mut fds = vec![handed.listener];
    fds.extend(handed.detached.iter().map(|detached| detached.fd));
    fds
}

#[cfg(test)]
mod tests {
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    fn router() -> Router {
        Router::new().route("/hello", get(|| async { "hi" })).route("/echo", post(|body: String| async move { body }))
    }

    async fn response(stream: &mut tokio::net::TcpStream) -> String {
        let mut read = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0, "the connection closed after {:?}", String::from_utf8_lossy(&read));
            read.extend_from_slice(&buffer[..count]);
            let text = String::from_utf8_lossy(&read).to_string();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length = head
                    .lines()
                    .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_string))
                    .and_then(|length| length.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if body.len() >= length {
                    assert!(!head.to_ascii_lowercase().contains("connection: close"), "{head}");
                    return body.to_string();
                }
            }
        }
    }

    /// Hands the listener over as an update would, to a listener that serves it as the new program.
    async fn hand_over(listener: &Listener) -> Arc<Listener> {
        let handed = loop {
            if let Some(handed) = listener.seal() {
                break handed;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let copy = |fd: RawFd| unsafe { libc::dup(fd) };
        let detached =
            handed.detached.iter().map(|kept| Detached { fd: copy(kept.fd), replay: kept.replay.clone() }).collect();
        let copied = Handed { listener: copy(handed.listener), port: handed.port, detached };
        let new = Listener::serve(router(), Some(copied)).await.unwrap();
        new.reopen();
        new
    }

    #[tokio::test]
    async fn a_kept_connection_is_answered_by_the_new_program_without_being_closed() {
        let listener = Listener::serve(router(), None).await.unwrap();
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", listener.port())).await.unwrap();
        stream.write_all(b"GET /hello HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        assert_eq!(response(&mut stream).await, "hi");

        listener.fence();
        stream.write_all(b"POST /echo HTTP/1.1\r\nhost: x\r\ncontent-length: 5\r\n\r\nhel").await.unwrap();
        let new = hand_over(&listener).await;
        stream.write_all(b"lo").await.unwrap();

        assert_eq!(response(&mut stream).await, "hello");
        stream.write_all(b"GET /hello HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        assert_eq!(response(&mut stream).await, "hi");
        let mut waiting = tokio::net::TcpStream::connect(("127.0.0.1", new.port())).await.unwrap();
        waiting.write_all(b"GET /hello HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        assert_eq!(response(&mut waiting).await, "hi");
    }
}
