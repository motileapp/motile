//! The loopback listener the agents reach the gateway on, and its connections, which an update in
//! place hands to the new program. A connection between two requests parks as soon as the listener
//! is fenced. One in the middle of a resumable response or WebSocket keeps going until the listener
//! pauses, stops between two pieces of it, and parks once the gateway keeps the stream going on its
//! own. The new program, or this one when the update is given up, takes each up from there.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};

use super::Way;
use super::connection::{Connection, Parked};

/// The most connections the listener hands over; past it the update waits for another moment.
const MAX_PARKED: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stage {
    Open,
    /// No new request is read: connections between two requests park.
    Fenced,
    /// Connections in the middle of a resumable response or WebSocket stop and wait to be carried.
    Pausing,
}

/// What a connection does now, as far as an update is concerned.
pub(super) enum Status {
    /// Between two requests, or reading one: parks once fenced.
    Reading,
    /// Doing what can't be carried and may go on a while, which an update waits for before it starts.
    Busy,
    /// Doing what can't be carried but ends soon, as sending a request: an update waits for it once
    /// no new request is read.
    Settling,
    /// In the middle of a resumable response or WebSocket: pauses once the listener does.
    Carriable,
    /// Stopped, until the gateway keeps its stream going (`Some`) or can't (`None`).
    Paused { stream: String, decide: Option<oneshot::Sender<Option<Carried>>> },
}

/// The gateway keeps the stream going; for a WebSocket, it took this many of the server's messages.
pub(super) struct Carried {
    pub received: Option<u64>,
}

/// What a listener hands over: its socket and its parked connections. Reads what version 1 of the
/// handoff wrote, whose connections were all between two requests.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct HandedWay {
    pub listener: RawFd,
    pub port: u16,
    pub detached: Vec<Parked>,
}

impl HandedWay {
    pub fn fds(&self) -> Vec<RawFd> {
        let mut fds = vec![self.listener];
        fds.extend(self.detached.iter().map(|parked| parked.fd));
        fds
    }
}

pub struct GatewayListener {
    pub(super) way: Arc<Way>,
    port: u16,
    listener_fd: RawFd,
    pub(super) stage: watch::Sender<Stage>,
    /// Accepting is to stop, so that the connections can be counted for good.
    sealed: watch::Sender<bool>,
    /// The accept loop may still accept a connection: it hasn't seen the seal yet.
    accepting: AtomicBool,
    connections: Mutex<HashMap<u64, Arc<Mutex<Status>>>>,
    parked: Mutex<Vec<(OwnedFd, Parked)>>,
    next_id: AtomicU64,
}

impl GatewayListener {
    /// Serves on a port of the loopback interface that the system picks, or on the listener and
    /// connections the previous program handed over, which wait for `reopen`.
    pub(super) async fn serve(way: Arc<Way>, handed: Option<HandedWay>) -> io::Result<Arc<Self>> {
        let adopted = handed.is_some();
        let (listener, parked) = match handed {
            Some(handed) => {
                crate::cutover::fds::set_cloexec(handed.listener, true)?;
                let listener = unsafe { std::net::TcpListener::from_raw_fd(handed.listener) };
                listener.set_nonblocking(true)?;
                let mut parked = Vec::new();
                for connection in handed.detached {
                    crate::cutover::fds::set_cloexec(connection.fd, true)?;
                    parked.push((unsafe { OwnedFd::from_raw_fd(connection.fd) }, connection));
                }
                (TcpListener::from_std(listener)?, parked)
            }
            None => (TcpListener::bind(("127.0.0.1", 0)).await?, Vec::new()),
        };
        let served = Arc::new(Self {
            way,
            port: listener.local_addr()?.port(),
            listener_fd: listener.as_raw_fd(),
            stage: watch::Sender::new(if adopted { Stage::Fenced } else { Stage::Open }),
            sealed: watch::Sender::new(false),
            accepting: AtomicBool::new(true),
            connections: Mutex::default(),
            parked: Mutex::new(parked),
            next_id: AtomicU64::new(0),
        });
        let accepting = served.clone();
        tokio::spawn(async move { accepting.accept(listener).await });
        Ok(served)
    }

    async fn accept(self: Arc<Self>, listener: TcpListener) {
        let mut sealed = self.sealed.subscribe();
        loop {
            if *sealed.borrow_and_update() {
                self.accepting.store(false, Ordering::SeqCst);
                if sealed.wait_for(|sealed| !sealed).await.is_err() {
                    return;
                }
                self.accepting.store(true, Ordering::SeqCst);
                continue;
            }
            tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => self.connect(stream, Parked::fresh()),
                    Err(error) => {
                        tracing::warn!("couldn't accept a connection: {error}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                },
                _ = sealed.changed() => {}
            }
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    fn connections(&self) -> MutexGuard<'_, HashMap<u64, Arc<Mutex<Status>>>> {
        self.connections.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn parked(&self) -> MutexGuard<'_, Vec<(OwnedFd, Parked)>> {
        self.parked.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn connect(self: &Arc<Self>, stream: TcpStream, parked: Parked) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let status = Arc::new(Mutex::new(Status::Reading));
        self.connections().insert(id, status.clone());
        let listener = self.clone();
        tokio::spawn(async move {
            let connection = Connection::new(listener.clone(), status, stream, &parked);
            if let Some((fd, parked)) = connection.run(parked.midway).await {
                let mut kept = listener.parked();
                // The update may have been given up since the connection parked.
                match *listener.stage.borrow() {
                    Stage::Open => {
                        drop(kept);
                        listener.serve_again(fd, parked);
                    }
                    _ => kept.push((fd, parked)),
                }
            }
            listener.connections().remove(&id);
        });
    }

    fn serve_again(self: &Arc<Self>, fd: OwnedFd, parked: Parked) {
        let stream = std::net::TcpStream::from(fd);
        let adopted = stream.set_nonblocking(true).and_then(|()| TcpStream::from_std(stream));
        match adopted {
            Ok(stream) => self.connect(stream, parked),
            Err(error) => tracing::warn!("couldn't serve a connection again: {error}"),
        }
    }

    /// Stops reading new requests: connections between two requests park.
    pub fn fence(&self) {
        self.stage.send_if_modified(|stage| {
            let fencing = *stage == Stage::Open;
            if fencing {
                *stage = Stage::Fenced;
            }
            fencing
        });
    }

    /// Requests the update waits for once fenced: those that can't be carried.
    pub fn uncarriable(&self) -> usize {
        let connections = self.connections();
        let busy = connections.values().filter(|status| matches!(*lock(status), Status::Busy | Status::Settling));
        busy.count()
    }

    /// Requests still starting or ending, which an update gives a short while once fenced.
    pub fn settling(&self) -> usize {
        let connections = self.connections();
        connections.values().filter(|status| matches!(*lock(status), Status::Settling)).count()
    }

    /// Requests that can't be carried and may go on a while, which an update waits for before it starts.
    pub fn lasting(&self) -> usize {
        let connections = self.connections();
        connections.values().filter(|status| matches!(*lock(status), Status::Busy)).count()
    }

    /// Stops the resumable responses and WebSockets between two of their pieces, then has the
    /// gateway keep them going for the new program, until every connection parked. `false` when
    /// some couldn't be carried by `deadline`.
    pub async fn carry(&self, deadline: tokio::time::Instant) -> bool {
        self.stage.send_replace(Stage::Pausing);
        let mut paused: Vec<(String, oneshot::Sender<Option<Carried>>)> = Vec::new();
        loop {
            if self.connections().is_empty() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            for status in self.connections().values() {
                if let Status::Paused { stream, decide } = &mut *lock(status)
                    && let Some(decide) = decide.take()
                {
                    paused.push((stream.clone(), decide));
                }
            }
            if paused.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            }
            let names = paused.iter().map(|(stream, _)| stream.clone()).collect();
            // Carrying again what the gateway may have carried already answers the same.
            let carried = tokio::time::timeout_at(deadline, self.way.tunnel.carry(names)).await;
            match carried.unwrap_or_else(|_| Err(anyhow::anyhow!("Your gateway didn't answer in time."))) {
                Ok(carried) => {
                    for (stream, decide) in paused.drain(..) {
                        let kept = carried.iter().find(|carried| carried.stream == stream && carried.kept);
                        let _ = decide.send(kept.map(|kept| Carried { received: kept.received }));
                    }
                }
                Err(error) => tracing::warn!("the gateway couldn't carry the agents' requests: {error:#}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Stops accepting. What connects meanwhile waits in the listener's backlog for the new
    /// program. `None` while a connection hasn't parked, or there are more than can be handed over.
    pub fn seal(&self) -> Option<HandedWay> {
        self.sealed.send_replace(true);
        if self.accepting.load(Ordering::SeqCst) || !self.connections().is_empty() {
            return None;
        }
        let parked = self.parked();
        if parked.len() > MAX_PARKED {
            return None;
        }
        let detached = parked.iter().map(|(fd, parked)| Parked { fd: fd.as_raw_fd(), ..parked.clone() }).collect();
        Some(HandedWay { listener: self.listener_fd, port: self.port, detached })
    }

    /// Serves again: the update was given up, or the new program took the listener over. The
    /// parked connections go on from where they stopped.
    pub fn reopen(self: &Arc<Self>) {
        self.sealed.send_replace(false);
        self.stage.send_replace(Stage::Open);
        let parked = std::mem::take(&mut *self.parked());
        for (fd, parked) in parked {
            self.serve_again(fd, parked);
        }
    }
}

pub(super) fn lock(status: &Mutex<Status>) -> MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_handed_over_by_the_version_before_is_read_with_its_connections_between_requests() {
        let before = r#"{"listener":7,"port":4100,"detached":[{"fd":8,"replay":[71,69]}]}"#;
        let handed: HandedWay = serde_json::from_str(before).unwrap();
        assert_eq!(handed.fds(), [7, 8]);
        let parked = &handed.detached[0];
        assert_eq!((parked.replay.as_slice(), parked.unwritten.len(), &parked.midway), (&b"GE"[..], 0, &None));
    }
}
