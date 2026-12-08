//! Keeps the client connected to one server: reconnects when the connection drops, and follows the
//! thread list and the threads the client has open or that are active, catching each up from the
//! revision it had.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use futures_lite::StreamExt;
use iroh::endpoint::PathEvent;
use iroh::{Endpoint, TransportAddr};
use motile_protocol::alerts::Alert;
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::screen::{Packet, ScreenInput, read_packet};
use motile_protocol::terminal::{TerminalInput, TerminalUpdate};
use motile_protocol::voice::{VoiceInput, VoiceModels, VoiceProvider, pcm_bytes};
use motile_protocol::wire::{
    ClientInfo, FileKind, GitStage, Item, MachineStats, Message, Request, RestartWhen, ServerUpdate,
};
use motile_protocol::{HANDOFF_PROTOCOL, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, mpsc};
use tokio::task::AbortHandle;

use crate::away::Away;
use crate::connection::{Closed, Connection, NOT_CONNECTED, PathKind, ServerAddr, lost, offline};
use crate::releases::is_older;
use crate::terminal::Typed;

const RETRY_DELAYS: [Duration; 4] =
    [Duration::from_millis(300), Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(5)];
/// How long a server that is sometimes off is left before it is dialed again, while it is off.
const OFF_RETRY_DELAYS: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
];
const RTT_REFRESH: Duration = Duration::from_secs(5);
/// How long to wait before asking again a server that turned this device away.
const REFUSED_RETRY: Duration = Duration::from_secs(10);
/// A dial that takes longer than this is given up and started again.
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
/// A connection whose server hasn't sent its thread list by then is checked, and given up and
/// dialed again unless the server still answers.
const WELCOME_TIMEOUT: Duration = if cfg!(test) { Duration::from_secs(3) } else { Duration::from_secs(20) };
/// How often a server that answers but hasn't sent its thread list yet is checked again.
const WELCOME_RECHECK: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(5) };
/// How long a server that answers is waited for at most, in case its list can never come.
const WELCOME_LIMIT: Duration = if cfg!(test) { Duration::from_secs(12) } else { Duration::from_secs(120) };
/// How long a request made while the link dials again waits for the connection.
const RECONNECT_WAIT: Duration = Duration::from_secs(15);
/// How many times a file is sent from its start when the connection is lost on the way.
const UPLOAD_TRIES: u32 = 3;
/// A request that has had no answer for this long has the link check that the connection still
/// carries requests at all.
const SUSPECT_AFTER: Duration = Duration::from_secs(10);
/// How often a connection that looks fine is checked anyway.
const CHECK_EVERY: Duration = Duration::from_secs(30);
/// How long a check waits for the server's `Pong`.
const PING_WITHIN: Duration = Duration::from_secs(5);
/// The first protocol whose servers answer `WatchAlerts`.
pub const ALERTS_PROTOCOL: u32 = 43;
/// The first protocol whose servers answer `Ping`.
const PING_PROTOCOL: u32 = 37;
/// How long a server that said it restarts is dialed again quickly once its connection ends, and
/// shown as connected meanwhile: the new program answers within a moment.
const RESTART_WINDOW: Duration = Duration::from_secs(10);
/// How often it is dialed again in that window.
const RESTART_REDIAL: Duration = Duration::from_millis(250);
/// How long a dial in that window may take.
const RESTART_DIAL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a request sent once that may have reached the server is sent again until its server
/// answers, by this device's clock: well past an update, and not so long that what waits for it
/// seems stuck.
const ONCE_SENT_FOR: Duration = Duration::from_secs(2 * 60);
/// What a request sent once says when its server didn't answer for that long.
pub const ONCE_GIVEN_UP: &str =
    "Your server hasn't answered for a while, so this isn't sent again. Check the thread to see whether it was done.";
/// How many ids whose answers came go with the next request sent once, at most.
const ACKS_PER_REQUEST: usize = 256;
/// How many such ids are kept for the next request, at most: the server forgets the rest itself.
const ACKS_KEPT: usize = 4096;

#[derive(Clone, Debug)]
pub enum LinkEvent {
    Status(Status),
    /// `Welcome`, then the changes to the thread list and the projects.
    List(Message),
    /// What `Open` answers for the thread; `Error` if it couldn't be opened.
    Thread {
        thread_id: String,
        message: Message,
    },
    Alert(Alert),
    /// What the server has for dictation, from a server that takes dictations.
    VoiceModels(VoiceModels),
    VoiceProviders(Vec<VoiceProvider>),
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Connecting,
    /// The server has answered with its thread list.
    Connected,
    Disconnected,
    /// The server turned this device away.
    Refused,
    /// A server that is sometimes off can't be reached, which is nothing to warn about.
    Off,
    /// The server runs a newer Motile than this client can read: the client has to be updated.
    ClientOutdated,
    /// The server runs an older Motile than this client can read: the server has to be updated.
    ServerOutdated,
}

impl State {
    pub fn is_outdated(self) -> bool {
        matches!(self, State::ClientOutdated | State::ServerOutdated)
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: State,
    pub error: Option<String>,
    pub path: Option<PathKind>,
    pub rtt_ms: Option<u64>,
}

/// What a server from before it could update itself is told.
pub const TOO_OLD_TO_UPDATE: &str = "This server is too old to update itself.";

pub struct Link {
    server_id: String,
    /// What the link dials on; none while the core replaces it, when what is on the old one ends
    /// because the core closed it, which says nothing of the server.
    endpoint: Mutex<Option<Endpoint>>,
    /// Whether a connection that ended went because the client was away, which isn't an outage.
    away: Away,
    events: mpsc::UnboundedSender<(String, LinkEvent)>,
    inner: Mutex<Inner>,
    /// Ends the wait before the next dial.
    wake: Notify,
    /// Ends the dial or the connection there is, to dial again at once.
    restart: Notify,
    /// Tells the requests that wait for a connection that there is one.
    attached: Notify,
    /// Ends the connection there is, which stopped carrying requests, for `Inner::given_up`.
    give_up: Notify,
    /// Which client this is, which the server is told on each connection.
    client: Mutex<Option<ClientInfo>>,
    /// The server is off some of the time, and out of reach is shown as off.
    sometimes_off: AtomicBool,
    /// Ends the wait before the next dial, for something that needs the server now.
    wanted: Notify,
    /// How long a request sent once is sent again.
    once_sent_for: Duration,
}

#[derive(Default)]
struct Inner {
    status: Status,
    connection: Option<Connection>,
    /// The task that dials and redials.
    dialer: Option<AbortHandle>,
    /// Tasks tied to the current connection.
    followers: Vec<AbortHandle>,
    open: HashMap<String, OpenThread>,
    /// Where the server was last reached, for dialing it on a new endpoint.
    known: Vec<TransportAddr>,
    /// Why the connection there is was given up.
    given_up: Option<String>,
    /// The protocol the server speaks, once it has said.
    protocol: u32,
    /// The connection on which the server said it restarts: requests wait for the next one, and
    /// when it ends the server is dialed again at once, still shown as connected.
    restarting: Option<Connection>,
    /// The link dials again quickly after a restart, which the next welcome is to say it ended.
    redialing_quietly: bool,
    /// The ids of requests sent once whose answers came, for the server to forget.
    acked: Vec<String>,
    /// The id of the last alert heard, from which a new connection goes on.
    last_alert: Option<u64>,
}

struct OpenThread {
    /// The revision the client has everything up to; a reconnect asks for what came after.
    synced: u64,
    follower: Option<AbortHandle>,
}

impl Link {
    pub fn connect(
        endpoint: Endpoint,
        server: ServerAddr,
        away: Away,
        events: mpsc::UnboundedSender<(String, LinkEvent)>,
        sometimes_off: bool,
    ) -> Arc<Self> {
        Self::start(endpoint, server, away, events, sometimes_off, ONCE_SENT_FOR)
    }

    fn start(
        endpoint: Endpoint,
        server: ServerAddr,
        away: Away,
        events: mpsc::UnboundedSender<(String, LinkEvent)>,
        sometimes_off: bool,
        once_sent_for: Duration,
    ) -> Arc<Self> {
        let link = Arc::new(Self {
            server_id: server.key.clone(),
            endpoint: Mutex::new(Some(endpoint)),
            away,
            events,
            inner: Mutex::default(),
            wake: Notify::new(),
            restart: Notify::new(),
            attached: Notify::new(),
            give_up: Notify::new(),
            client: Mutex::new(None),
            sometimes_off: AtomicBool::new(sometimes_off),
            wanted: Notify::new(),
            once_sent_for,
        });
        if sometimes_off {
            link.lock().status.state = State::Off;
        }
        let dialer = tokio::spawn(link.clone().dial_forever(server));
        link.lock().dialer = Some(dialer.abort_handle());
        link
    }

    /// Says which client this is to the server, now if it is connected and on every connection after.
    pub fn describe(&self, client: ClientInfo) {
        *self.client.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(client);
        if let Some(connection) = self.lock().connection.clone() {
            self.hello(connection);
        }
    }

    fn hello(&self, connection: Connection) {
        let Some(client) = self.client.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone() else { return };
        let server = self.server_id.clone();
        tokio::spawn(async move {
            // A server from before it kept its clients doesn't know the request.
            if let Err(error) = connection.request(&Request::Hello { client }).await {
                tracing::debug!(server, "the server wasn't told which client this is: {error:#}");
            }
        });
    }

    fn client_version(&self) -> Option<String> {
        self.client
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|client| client.version.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, event: LinkEvent) {
        let _ = self.events.send((self.server_id.clone(), event));
    }

    fn update_status(&self, change: impl FnOnce(&mut Status)) {
        self.change_status(false, change);
    }

    /// Changes the status, and says it when it changed or when `always`.
    fn change_status(&self, always: bool, change: impl FnOnce(&mut Status)) {
        let mut inner = self.lock();
        let before = inner.status.clone();
        change(&mut inner.status);
        if inner.status.state != before.state {
            tracing::info!(server = self.server_id, state = ?inner.status.state, error = ?inner.status.error, "link");
        }
        if inner.status != before || always {
            self.emit(LinkEvent::Status(inner.status.clone()));
        }
    }

    /// Stops saying a server dialed again quietly is connected, unless its welcome came meanwhile,
    /// readable or not.
    fn end_quiet(&self) {
        let mut inner = self.lock();
        if !std::mem::take(&mut inner.redialing_quietly) || inner.status.state.is_outdated() {
            return;
        }
        inner.status = Status { state: State::Connecting, ..Status::default() };
        tracing::info!(server = self.server_id, "the server restarts for longer than it should");
        self.emit(LinkEvent::Status(inner.status.clone()));
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    /// Stops for good. The link isn't used again.
    pub fn shutdown(&self) {
        let dialer = self.lock().dialer.take();
        if let Some(dialer) = dialer {
            dialer.abort();
        }
        self.drop_connection();
    }

    /// Lets go of the dial or the connection there is and dials again at once, on `endpoint`.
    /// For when the old endpoint can't be trusted to reach anything anymore.
    pub fn redial_on(&self, endpoint: Endpoint) {
        *self.endpoint.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(endpoint);
        self.restart.notify_one();
    }

    /// Says why there is no endpoint to dial on, while the link waits for one.
    pub fn no_endpoint(&self, error: String) {
        if self.endpoint.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_none() {
            self.update_status(|status| {
                *status = Status { state: State::Disconnected, error: Some(error), ..Status::default() }
            });
        }
    }

    /// Lets go of the dial or the connection there is, as the core is about to close the endpoint
    /// they are on, and waits for `redial_on` without saying anything: the link shows as dialing.
    pub fn retire(&self) {
        *self.endpoint.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.restart.notify_one();
    }

    /// Dials now if the link is waiting to dial again. For when the network has changed.
    pub fn retry_now(&self) {
        self.wake.notify_one();
    }

    /// Dials again at once, cutting short a dial that may wait for a machine that was off, unless
    /// there is a connection. For when the server has said it is back.
    pub fn dial_now(&self) {
        let state = self.lock().status.state;
        if state != State::Connected && !state.is_outdated() {
            self.restart.notify_one();
        }
    }

    fn sometimes_off(&self) -> bool {
        self.sometimes_off.load(Ordering::Relaxed)
    }

    /// Takes the server to be off some of the time, or always on, and shows it so at once.
    pub fn set_sometimes_off(&self, sometimes_off: bool) {
        if self.sometimes_off.swap(sometimes_off, Ordering::Relaxed) == sometimes_off {
            return;
        }
        self.update_status(|status| match (sometimes_off, status.state) {
            (true, State::Disconnected | State::Connecting) => {
                *status = Status { state: State::Off, ..Status::default() }
            }
            (false, State::Off) => *status = Status { state: State::Connecting, ..Status::default() },
            _ => {}
        });
        if !sometimes_off {
            self.retry_now();
        }
    }

    /// Dials a server that is off now rather than when its wait ends, as something needs it.
    fn want(&self) {
        if self.lock().status.state == State::Off {
            self.wanted.notify_waiters();
        }
    }

    fn drop_connection(&self) {
        let mut inner = self.lock();
        for follower in inner.followers.drain(..) {
            follower.abort();
        }
        for follower in inner.open.values_mut().filter_map(|open| open.follower.take()) {
            follower.abort();
        }
        if let Some(connection) = inner.connection.take() {
            connection.close();
        }
    }

    async fn dial_forever(self: Arc<Self>, server: ServerAddr) {
        let mut failures = 0;
        // Until when a server that restarts is dialed again quickly, without saying so.
        let mut quiet_until: Option<Instant> = None;
        loop {
            let quiet = quiet_until.is_some_and(|until| Instant::now() < until);
            self.lock().redialing_quietly = quiet;
            if !quiet {
                self.update_status(|status| {
                    if status.state != State::Off {
                        *status = Status { state: State::Connecting, error: status.error.take(), ..Status::default() }
                    }
                });
            }
            let endpoint = self.endpoint.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            let Some(endpoint) = endpoint else {
                self.restart.notified().await;
                failures = 0;
                continue;
            };
            let started = SystemTime::now();
            let closed = tokio::select! {
                biased;
                _ = self.restart.notified() => None,
                closed = self.connect_until_closed(&endpoint, &server, quiet_until.filter(|_| quiet)) => Some(closed),
            };
            let restarted = self.lock().restarting.take().is_some();
            self.drop_connection();
            let Some(closed) = closed else {
                failures = 0;
                continue;
            };
            // While it dials again quietly the link still says it is connected, so only a welcome
            // on this connection counts.
            let had_connected = {
                let inner = self.lock();
                inner.status.state == State::Connected && !(quiet && inner.redialing_quietly)
            };
            if restarted && had_connected && !closed.refused {
                tracing::info!(server = self.server_id, "the server restarts; dialing it again at once");
                quiet_until = Some(Instant::now() + RESTART_WINDOW);
                failures = 0;
                continue;
            }
            if quiet && !had_connected && !closed.refused && quiet_until.is_some_and(|until| Instant::now() < until) {
                tokio::select! {
                    _ = tokio::time::sleep(RESTART_REDIAL) => {}
                    _ = self.restart.notified() => {}
                }
                continue;
            }
            quiet_until = None;
            self.lock().redialing_quietly = false;

            // A server that turns the device away still completes the handshake first, so only a
            // connection that got its thread list counts as having worked.
            let off = self.sometimes_off() && !closed.refused && !had_connected;
            let delays: &[Duration] = if off { &OFF_RETRY_DELAYS } else { &RETRY_DELAYS };
            let delay = match (closed.refused, had_connected) {
                (true, _) => REFUSED_RETRY,
                (false, true) => {
                    failures = 0;
                    RETRY_DELAYS[0]
                }
                (false, false) => {
                    failures += 1;
                    delays[(failures - 1).min(delays.len() - 1)]
                }
            };
            // What lived through the client being away ends as it comes back, and says nothing of
            // the server: it shows as dialing again, and only a dial from after says why it fails.
            let quiet = !closed.refused && self.away.excuses(started);
            if quiet {
                tracing::info!(server = self.server_id, reason = closed.reason, "a connection from while away ended");
            }
            // A server that is sometimes off and drops is dialed once more before it shows as off.
            let dropped = self.sometimes_off() && had_connected && !closed.refused;
            self.update_status(|status| {
                *status = match (quiet || dropped, off) {
                    (true, _) => Status { state: State::Connecting, ..Status::default() },
                    (false, true) => Status { state: State::Off, ..Status::default() },
                    (false, false) => Status {
                        state: if closed.refused { State::Refused } else { State::Disconnected },
                        error: Some(closed.reason),
                        ..Status::default()
                    },
                }
            });
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = self.wanted.notified() => {}
                _ = self.wake.notified() => failures = 0,
                _ = self.restart.notified() => failures = 0,
            }
        }
    }

    /// Connects to `server` and serves the connection until it ends. While it is dialed again
    /// quietly after a restart, until `quiet_until`, the link goes on saying it is connected.
    async fn connect_until_closed(
        self: &Arc<Self>,
        endpoint: &Endpoint,
        server: &ServerAddr,
        quiet_until: Option<Instant>,
    ) -> Closed {
        let quick = quiet_until.is_some();
        let known = self.lock().known.clone();
        let dialed = Connection::dial_on(endpoint, server, &known, motile_protocol::ALPN);
        let timeout = if quick { RESTART_DIAL_TIMEOUT } else { DIAL_TIMEOUT };
        let connection = match tokio::time::timeout(timeout, dialed).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(error)) => return Closed { refused: false, reason: format!("{error:#}") },
            Err(_) => return Closed { refused: false, reason: "Your server didn't answer in time.".to_string() },
        };
        self.attach(&connection);
        // While it dials again quietly the link still says it is connected until a welcome.
        let settled = || {
            let inner = self.lock();
            let state = inner.status.state;
            (state == State::Connected && !(quick && inner.redialing_quietly)) || state.is_outdated()
        };
        let welcomed = async {
            let deadline = tokio::time::Instant::now() + WELCOME_LIMIT;
            tokio::time::sleep(WELCOME_TIMEOUT).await;
            loop {
                if settled() {
                    std::future::pending::<()>().await;
                }
                if tokio::time::Instant::now() >= deadline {
                    return "Your server didn't send its threads in time.".to_string();
                }
                // A server that still answers is only slow to send it, and dialing again would ask
                // it for the list again. A server from before `Ping` ends the check's stream, which
                // counts as an answer.
                let pinged = tokio::time::timeout_at(deadline, connection.ping(PING_WITHIN)).await;
                if settled() {
                    std::future::pending::<()>().await;
                }
                match pinged {
                    Err(_) => return "Your server didn't send its threads in time.".to_string(),
                    Ok(Err(error)) => return format!("Your server stopped answering: {error}."),
                    Ok(Ok(())) => {}
                }
                tokio::time::sleep_until((tokio::time::Instant::now() + WELCOME_RECHECK).min(deadline)).await;
            }
        };
        // A server that answers but is slow to send its threads after its restart shows as such.
        let quiet_ends = async {
            if let Some(until) = quiet_until {
                tokio::time::sleep_until(until.into()).await;
                self.end_quiet();
            }
            std::future::pending::<()>().await
        };
        let checked = async {
            loop {
                tokio::time::sleep(CHECK_EVERY).await;
                // Until the threads come, the wait for them checks the connection.
                if settled() {
                    self.check(&connection).await;
                }
            }
        };
        tokio::select! {
            closed = connection.closed() => closed,
            reason = welcomed => {
                tracing::warn!(server = self.server_id, reason, "gave up a connection");
                Closed { refused: false, reason }
            }
            () = self.give_up.notified() => {
                let reason = self.lock().given_up.take().unwrap_or_default();
                Closed { refused: false, reason }
            }
            () = checked => unreachable!(),
            () = quiet_ends => unreachable!(),
        }
    }

    /// Checks the connection there is now, as when the client comes back or the network changes,
    /// which may have cut it without a word.
    pub fn check_now(self: &Arc<Self>) {
        let Some(connection) = self.lock().connection.clone() else { return };
        let link = self.clone();
        tokio::spawn(async move { link.check(&connection).await });
    }

    /// Gives `connection` up when it no longer carries a request there and back, so that the link
    /// dials again and says why. The connection can look open all along: QUIC keeps it alive
    /// while nothing gets through.
    async fn check(&self, connection: &Connection) -> Option<String> {
        if self.lock().protocol < PING_PROTOCOL || connection.is_closed() {
            return None;
        }
        let Err(error) = connection.ping(PING_WITHIN).await else { return None };
        let path = connection.path().map(|(kind, _)| format!(", last over {}", format!("{kind:?}").to_lowercase()));
        let reason = format!("Your server stopped answering: {error}{}.", path.unwrap_or_default());
        tracing::warn!(server = self.server_id, reason, "gave up a connection");
        let mut inner = self.lock();
        if inner.connection.as_ref().is_some_and(|current| current.is(connection)) {
            inner.given_up = Some(reason.clone());
            drop(inner);
            self.give_up.notify_waiters();
        }
        Some(reason)
    }

    /// Starts using a connection whose handshake is done. It counts as connected once the server
    /// sends its thread list.
    fn attach(self: &Arc<Self>, connection: &Connection) {
        let mut inner = self.lock();
        inner.connection = Some(connection.clone());
        self.hello(connection.clone());
        inner.followers.push(tokio::spawn(self.clone().follow_list(connection.clone())).abort_handle());
        inner.followers.push(tokio::spawn(self.clone().watch_path(connection.clone())).abort_handle());
        let open: Vec<String> = inner.open.keys().cloned().collect();
        for thread_id in open {
            let follower = tokio::spawn(self.clone().follow_thread(connection.clone(), thread_id.clone()));
            if let Some(open) = inner.open.get_mut(&thread_id) {
                open.follower = Some(follower.abort_handle());
            }
        }
        self.attached.notify_waiters();
    }

    async fn follow_list(self: Arc<Self>, connection: Connection) {
        let mut alerts: Option<AbortHandle> = None;
        let mut voice: Option<AbortHandle> = None;
        // The stream ends when the client fell behind; following again starts from a fresh list.
        while let Ok(mut follow) = connection.follow(&Request::Subscribe).await {
            loop {
                let body = match follow.next_body().await {
                    Ok(Some(body)) => body,
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(server = self.server_id, "the thread list stopped: {error:#}");
                        break;
                    }
                };
                let message = match serde_json::from_slice::<Message>(&body) {
                    Ok(message) => message,
                    Err(error) => {
                        let Some(outdated) = outdated(&body, self.client_version().as_deref()) else {
                            tracing::warn!(server = self.server_id, "the thread list stopped: {error:#}");
                            break;
                        };
                        tracing::warn!(server = self.server_id, state = ?outdated.state, "can't read the server: {error}");
                        self.update_status(|status| *status = outdated);
                        // Nothing more can be read until one of them is updated. The connection
                        // stays, for the server's update.
                        return std::future::pending().await;
                    }
                };
                let welcomed = matches!(message, Message::Welcome { .. });
                if let Message::Welcome { server, .. } | Message::Server { server } = &message {
                    self.note_update(&connection, server.update);
                }
                if let Message::Welcome { server, .. } = &message {
                    self.lock().protocol = server.protocol;
                    if server.protocol >= ALERTS_PROTOCOL && alerts.as_ref().is_none_or(AbortHandle::is_finished) {
                        alerts = Some(tokio::spawn(self.clone().follow_alerts(connection.clone())).abort_handle());
                    }
                    if server.voice && voice.as_ref().is_none_or(AbortHandle::is_finished) {
                        voice = Some(tokio::spawn(self.clone().follow_voice(connection.clone())).abort_handle());
                    }
                }
                self.emit(LinkEvent::List(message));
                if !welcomed {
                    continue;
                }
                // Said after the list itself, so whoever hears "connected" already has it.
                let path = connection.path();
                self.remember_addresses(&connection);
                // Back after a restart it never showed, it says it is connected all the same, so
                // that what follows a reconnect happens.
                let back = std::mem::take(&mut self.lock().redialing_quietly);
                self.change_status(back, |status| {
                    status.state = State::Connected;
                    status.error = None;
                    status.path = path.map(|(kind, _)| kind);
                    status.rtt_ms = path.map(|(_, rtt)| rtt.as_millis() as u64);
                });
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if let Some(alerts) = alerts {
            alerts.abort();
        }
        if let Some(voice) = voice {
            voice.abort();
        }
        connection.close();
    }

    async fn follow_voice(self: Arc<Self>, connection: Connection) {
        while let Ok(mut follow) = connection.follow(&Request::WatchVoice).await {
            loop {
                match follow.next().await {
                    Ok(Some(Message::VoiceModels { models })) => self.emit(LinkEvent::VoiceModels(models)),
                    Ok(Some(Message::VoiceProviders { providers })) => self.emit(LinkEvent::VoiceProviders(providers)),
                    Ok(Some(Message::Error { message })) => {
                        return tracing::warn!(server = self.server_id, "dictation stopped: {message}");
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Whether the server is restarting, as it says on `connection`.
    fn note_update(&self, connection: &Connection, update: Option<ServerUpdate>) {
        let mut inner = self.lock();
        match update {
            Some(ServerUpdate::Restarting) => inner.restarting = Some(connection.clone()),
            // A server that goes back to no update stays: the requests that waited go on it.
            _ if inner.restarting.take().is_some() => self.attached.notify_waiters(),
            _ => {}
        }
    }

    async fn follow_alerts(self: Arc<Self>, connection: Connection) {
        loop {
            let after = self.lock().last_alert;
            let Ok(mut follow) = connection.follow(&Request::WatchAlerts { after }).await else { return };
            loop {
                match follow.next().await {
                    Ok(Some(Message::Alert { alert, id })) => {
                        if self.alert_is_new(id) {
                            self.emit(LinkEvent::Alert(alert));
                        }
                    }
                    Ok(Some(Message::Error { message })) => {
                        return tracing::warn!(server = self.server_id, "the alerts stopped: {message}");
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Whether the alert of `id` wasn't heard yet, as one sent again after a reconnect may have
    /// been. An alert of a server that gives none an id always is.
    fn alert_is_new(&self, id: Option<u64>) -> bool {
        let Some(id) = id else { return true };
        let mut inner = self.lock();
        if inner.last_alert.is_some_and(|last| id <= last) {
            return false;
        }
        inner.last_alert = Some(id);
        true
    }

    async fn follow_thread(self: Arc<Self>, connection: Connection, thread_id: String) {
        loop {
            if self.status().state.is_outdated() {
                return;
            }
            let Some(since) = self.lock().open.get(&thread_id).map(|open| open.synced) else { return };
            let request = Request::Open { thread_id: thread_id.clone(), since };
            let Ok(mut follow) = connection.follow(&request).await else { return };
            let mut live = false;
            while let Ok(Some(message)) = follow.next().await {
                let failed = matches!(message, Message::Error { .. });
                self.note_progress(&thread_id, &message, &mut live);
                self.emit(LinkEvent::Thread { thread_id: thread_id.clone(), message });
                if failed {
                    self.lock().open.remove(&thread_id);
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Remembers how far the thread has been received. Until `Synced`, items arrive in
    /// transcript order rather than by revision, so only what comes after it counts.
    fn note_progress(&self, thread_id: &str, message: &Message, live: &mut bool) {
        let rev = match message {
            Message::Opened { reset: true, .. } => Some(0),
            Message::Synced { rev } => {
                *live = true;
                Some(*rev)
            }
            Message::Items { items } if *live => items.iter().map(|item| item.rev).max(),
            Message::TextDelta { rev, .. } if *live => Some(*rev),
            _ => None,
        };
        let Some(rev) = rev else { return };
        if let Some(open) = self.lock().open.get_mut(thread_id) {
            open.synced = rev;
        }
    }

    async fn watch_path(self: Arc<Self>, connection: Connection) {
        let mut events = connection.path_events();
        loop {
            let selected = tokio::select! {
                event = events.next() => match event {
                    Some(PathEvent::Selected { .. } | PathEvent::Lagged { .. }) => true,
                    Some(_) => false,
                    None => return,
                },
                _ = tokio::time::sleep(RTT_REFRESH) => true,
            };
            if !selected {
                continue;
            }
            let Some((kind, rtt)) = connection.path() else { continue };
            self.remember_addresses(&connection);
            self.update_status(|status| {
                status.path = Some(kind);
                status.rtt_ms = Some(rtt.as_millis() as u64);
            });
        }
    }

    fn remember_addresses(&self, connection: &Connection) {
        let addresses = connection.addresses();
        if !addresses.is_empty() {
            self.lock().known = addresses;
        }
    }

    /// Follows the thread from revision `since`, now and after every reconnect.
    pub fn open(self: &Arc<Self>, thread_id: String, since: u64) {
        self.want();
        let mut inner = self.lock();
        if inner.open.contains_key(&thread_id) {
            return;
        }
        let follower = inner
            .connection
            .clone()
            .map(|connection| tokio::spawn(self.clone().follow_thread(connection, thread_id.clone())).abort_handle());
        inner.open.insert(thread_id, OpenThread { synced: since, follower });
    }

    pub fn close(&self, thread_id: &str) {
        let follower = self.lock().open.remove(thread_id).and_then(|open| open.follower);
        if let Some(follower) = follower {
            follower.abort();
        }
    }

    /// The connection there is, or the next one while the link dials again.
    async fn connection(&self) -> anyhow::Result<Connection> {
        self.want();
        let next = async {
            loop {
                let attached = self.attached.notified();
                let connection = {
                    let inner = self.lock();
                    let restarting = |connection: &Connection| {
                        inner.restarting.as_ref().is_some_and(|restarting| restarting.is(connection))
                    };
                    inner.connection.clone().filter(|connection| !connection.is_closed() && !restarting(connection))
                };
                if let Some(connection) = connection {
                    return connection;
                }
                attached.await;
            }
        };
        tokio::time::timeout(RECONNECT_WAIT, next).await.map_err(|_| anyhow::anyhow!(NOT_CONNECTED))
    }

    /// Asks the server and waits for its answer. One that takes long has the connection checked,
    /// which ends the wait with an error if the connection no longer carries anything.
    pub async fn request(&self, request: &Request) -> anyhow::Result<Message> {
        if sent_once(request) && self.lock().protocol >= HANDOFF_PROTOCOL {
            return self.request_once(request).await;
        }
        let connection = self.connection().await?;
        let answer = self.ask(&connection, request).await;
        let answer =
            answer.and_then(|answer| answer.ok_or_else(|| anyhow::anyhow!("Your server didn't answer. Try again.")));
        match answer {
            Ok(Message::Error { message }) => Err(anyhow::anyhow!(message)),
            Ok(message) => Ok(message),
            Err(error) => {
                tracing::warn!(server = self.server_id, "a request failed: {error:#}");
                Err(error)
            }
        }
    }

    /// Asks `request` on `connection`. One that takes long has the connection checked, which ends
    /// the wait with an error if the connection no longer carries anything.
    async fn ask(&self, connection: &Connection, request: &Request) -> anyhow::Result<Option<Message>> {
        let asked = connection.ask(request);
        tokio::pin!(asked);
        tokio::select! {
            answer = &mut asked => answer,
            () = tokio::time::sleep(SUSPECT_AFTER) => match self.check(connection).await {
                Some(reason) => Err(lost(reason)),
                None => asked.await,
            }
        }
    }

    /// Asks a server that keeps answers by their ids, under an id of the request's own: once it may
    /// have reached the server, it is sent again on every connection until it is answered, and the
    /// server, which knows the id, never does it twice. A server never reached is given up as for
    /// any request.
    async fn request_once(&self, request: &Request) -> anyhow::Result<Message> {
        let id = uuid::Uuid::now_v7().to_string();
        // Counted from when its answer was first lost, as the server may work on it for long.
        let mut lost_at = None;
        let mut sent = false;
        loop {
            let connection = match self.connection().await {
                Ok(connection) => connection,
                Err(error) if !sent => return Err(error),
                Err(error) => {
                    self.give_up_once(*lost_at.get_or_insert_with(SystemTime::now), &error)?;
                    continue;
                }
            };
            let acked = {
                let mut inner = self.lock();
                let count = inner.acked.len().min(ACKS_PER_REQUEST);
                inner.acked.drain(..count).collect::<Vec<_>>()
            };
            let once = Request::Once { id: id.clone(), acked: acked.clone(), request: Box::new(request.clone()) };
            sent = true;
            match self.ask(&connection, &once).await {
                Ok(Some(answer)) => {
                    self.acknowledge(id);
                    return match answer {
                        Message::Error { message } => Err(anyhow::anyhow!(message)),
                        answer => Ok(answer),
                    };
                }
                Err(error) if !offline(&error.to_string()) => {
                    self.lock().acked.extend(acked);
                    return Err(error);
                }
                answer => {
                    self.lock().acked.extend(acked);
                    let error = answer.err().unwrap_or_else(|| lost("the stream ended without an answer"));
                    tracing::info!(server = self.server_id, "sending a request again: {error:#}");
                    self.give_up_once(*lost_at.get_or_insert_with(SystemTime::now), &error)?;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }

    /// Ends sending again a request whose answer was lost at `lost_at`: when its server hasn't
    /// answered for too long since, or the link has stopped or can't read the server anymore.
    fn give_up_once(&self, lost_at: SystemTime, error: &anyhow::Error) -> anyhow::Result<()> {
        let stopped = self.lock().dialer.is_none();
        let state = self.status().state;
        if stopped || state.is_outdated() || state == State::Refused {
            anyhow::bail!("{error:#}");
        }
        if lost_at.elapsed().unwrap_or_default() >= self.once_sent_for {
            anyhow::bail!(ONCE_GIVEN_UP);
        }
        Ok(())
    }

    /// Keeps the id of a request sent once whose answer came, for the server to forget.
    fn acknowledge(&self, id: String) {
        let mut inner = self.lock();
        inner.acked.push(id);
        let over = inner.acked.len().saturating_sub(ACKS_KEPT);
        inner.acked.drain(..over);
    }

    /// Asks as `request` does, but takes an answer that hasn't come `within` as lost on the way,
    /// for a request that can safely be asked again.
    pub async fn request_within(&self, request: &Request, within: Duration) -> anyhow::Result<Message> {
        let Ok(answer) = tokio::time::timeout(within, self.request(request)).await else {
            tracing::warn!(server = self.server_id, "a request got no answer within {}s", within.as_secs());
            return Err(lost(format!("no answer within {}s", within.as_secs())));
        };
        answer
    }

    /// Has the server write out what comes from `audio`, samples at `voice::SAMPLE_RATE`, until it
    /// closes, telling `text` what it has written out so far as it goes. A server that goes away
    /// ends it with an error.
    pub async fn dictate(
        &self,
        request: &Request,
        mut audio: mpsc::UnboundedReceiver<Vec<f32>>,
        mut text: impl FnMut(String),
    ) -> anyhow::Result<String> {
        use base64::Engine;
        let (mut send, mut recv) = self.connection().await?.open(request).await?;
        let sending = async move {
            while let Some(samples) = audio.recv().await {
                let pcm = base64::engine::general_purpose::STANDARD.encode(pcm_bytes(&samples));
                write_frame(&mut send, &VoiceInput::Audio { pcm }).await.map_err(lost)?;
            }
            write_frame(&mut send, &VoiceInput::Finish).await.map_err(lost)?;
            send.finish().map_err(lost)?;
            anyhow::Ok(())
        };
        let answer = async move {
            loop {
                match read_frame::<_, Message>(&mut recv).await.map_err(lost)? {
                    Some(Message::VoiceText { text: written }) => text(written),
                    Some(Message::VoiceDone { text }) => return Ok(text),
                    Some(Message::Error { message }) => anyhow::bail!(message),
                    Some(other) => anyhow::bail!("Your server gave an unexpected answer: {other:?}"),
                    None => anyhow::bail!("Your server stopped writing out the dictation."),
                }
            }
        };
        tokio::pin!(sending, answer);
        let mut sent = false;
        loop {
            tokio::select! {
                result = &mut sending, if !sent => {
                    result?;
                    sent = true;
                }
                result = &mut answer => return result,
            }
        }
    }

    /// Has the server install the latest release, telling `progress` how far the download is
    /// and `waiting` once it waits for its agents to finish before it restarts.
    pub async fn update(
        &self,
        when: Option<RestartWhen>,
        mut progress: impl FnMut(u64, Option<u64>),
        mut waiting: impl FnMut(),
    ) -> anyhow::Result<()> {
        let mut follow = self.connection().await?.follow(&Request::UpdateServer { when }).await?;
        loop {
            // A server from before it could update itself closes the stream without an answer.
            let Some(message) = follow.next().await? else {
                anyhow::bail!("{TOO_OLD_TO_UPDATE} Run the install command on its machine again.");
            };
            match message {
                Message::Updating { received, total } => progress(received, total),
                Message::UpdateWaiting => waiting(),
                Message::Ok => return Ok(()),
                Message::Error { message } => anyhow::bail!(message),
                other => {
                    anyhow::bail!("Your server gave an unexpected answer. Update it and try again. It said: {other:?}")
                }
            }
        }
    }

    /// Tells `each` what the server's machine does, as the server sends it, until the server stops.
    pub async fn watch_stats(&self, mut each: impl FnMut(MachineStats)) -> anyhow::Result<()> {
        let mut follow = self.connection().await?.follow(&Request::WatchStats).await?;
        let mut heard = false;
        loop {
            match follow.next().await? {
                Some(Message::Stats { stats }) => each(stats),
                Some(Message::Error { message }) => anyhow::bail!(message),
                Some(other) => anyhow::bail!("Your server gave an unexpected answer: {other:?}"),
                None if heard => anyhow::bail!("The server stopped sending its stats."),
                None => anyhow::bail!("Update this server to see what its machine is doing."),
            }
            heard = true;
        }
    }

    /// Shows the server's screen `width` by `height` at most, telling `each` every packet and sending
    /// it `inputs`, until the server or the inputs stop.
    pub async fn watch_screen(
        &self,
        width: u32,
        height: u32,
        mut inputs: mpsc::UnboundedReceiver<ScreenInput>,
        mut each: impl FnMut(Packet),
    ) -> anyhow::Result<()> {
        let (mut send, mut recv) = self.connection().await?.open(&Request::WatchScreen { width, height }).await?;
        let writing = tokio::spawn(async move {
            while let Some(input) = inputs.recv().await {
                if motile_protocol::frame::write_frame(&mut send, &input).await.is_err() {
                    return;
                }
            }
            let _ = send.finish();
        });
        let read = async {
            loop {
                match read_packet(&mut recv).await.map_err(lost)? {
                    Some(packet) => each(packet),
                    None => anyhow::bail!("The server stopped showing its screen."),
                }
            }
        };
        let ended = read.await;
        writing.abort();
        ended
    }

    /// Shows the thread's terminal as `request` asks, telling `each` every update and sending it
    /// `inputs`, until the server, the shell or the inputs stop. A server that takes numbered input
    /// is sent what `typed` kept that it didn't take yet first, and each input is kept until it is.
    pub async fn watch_terminal(
        &self,
        request: &Request,
        inputs: &mut mpsc::UnboundedReceiver<TerminalInput>,
        typed: &Mutex<Typed>,
        mut each: impl FnMut(TerminalUpdate),
    ) -> anyhow::Result<()> {
        let numbered = self.lock().protocol >= HANDOFF_PROTOCOL;
        let (mut send, mut recv) = self.connection().await?.open(request).await?;
        let keep = || typed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // The server says first what it took of the stream, which says what to send it again.
        let mut first = None;
        if numbered {
            match read_frame::<_, TerminalUpdate>(&mut recv).await.map_err(lost)? {
                Some(TerminalUpdate::Taken { seq }) => keep().resumed(seq),
                update => first = Some(update),
            }
        }
        let writing = async {
            let again = if numbered { keep().untaken() } else { Vec::new() };
            for input in again {
                write_frame(&mut send, &input).await.map_err(lost)?;
            }
            while let Some(input) = inputs.recv().await {
                if let TerminalInput::Resize { cols, rows } = input {
                    keep().size = Some((cols, rows));
                }
                let input = if numbered { keep().number(input) } else { input };
                write_frame(&mut send, &input).await.map_err(lost)?;
            }
            let _ = send.finish();
            std::future::pending::<anyhow::Result<()>>().await
        };
        let reading = async {
            loop {
                let update = match first.take() {
                    Some(update) => update,
                    None => read_frame::<_, TerminalUpdate>(&mut recv).await.map_err(lost)?,
                };
                match update {
                    Some(update @ (TerminalUpdate::Exited { .. } | TerminalUpdate::Error { .. })) => {
                        each(update);
                        return Ok(());
                    }
                    Some(TerminalUpdate::Taken { seq }) => keep().taken(seq),
                    Some(update) => each(update),
                    None => return Err(lost("the server stopped showing the terminal")),
                }
            }
        };
        tokio::select! {
            written = writing => written,
            read = reading => read,
        }
    }

    /// Sends a `GitRun`, telling `started` each stage, and answers with the server's `GitDone`.
    pub async fn git_run(&self, request: &Request, mut started: impl FnMut(GitStage)) -> anyhow::Result<Message> {
        let mut follow = self.connection().await?.follow(request).await?;
        loop {
            let Some(message) = follow.next().await? else {
                anyhow::bail!("Your server didn't answer. Try again.");
            };
            match message {
                Message::GitProgress { stage } => started(stage),
                Message::Error { message } => anyhow::bail!(message),
                done => return Ok(done),
            }
        }
    }

    pub async fn upload(
        &self,
        path: &Path,
        poster_of: Option<String>,
        mut progress: impl FnMut(u64, u64),
    ) -> anyhow::Result<(String, Option<String>)> {
        let mut tries = 1;
        loop {
            let sent = self.connection().await?.upload(path, poster_of.clone(), &mut progress).await;
            match sent {
                Err(error) if tries < UPLOAD_TRIES && offline(&error.to_string()) => tries += 1,
                sent => return sent,
            }
        }
    }

    pub async fn file(&self, request: &Request, shown: &Path) -> anyhow::Result<(FileKind, u64, Vec<u8>)> {
        self.connection().await?.file(request, shown).await
    }

    /// The transcript of a removed server's thread, from this server's copy of it.
    pub async fn open_copy(&self, origin: &str, thread_id: &str) -> anyhow::Result<Vec<Item>> {
        let request = Request::OpenCopy { origin: origin.to_string(), thread_id: thread_id.to_string() };
        let mut follow = self.connection().await?.follow(&request).await?;
        let mut items = Vec::new();
        while let Some(message) = follow.next().await? {
            match message {
                Message::Items { items: piece } => items.extend(piece),
                Message::Error { message } => anyhow::bail!(message),
                _ => {}
            }
        }
        Ok(items)
    }

    pub async fn media(&self, id: &str, file: &Path, progress: impl FnMut(u64, u64)) -> anyhow::Result<()> {
        self.connection().await?.media(id, file, progress).await
    }
}

/// Whether `request` changes something on the server, so that it is sent once by its id to a
/// server that keeps answers by their ids: sent again after its answer was lost, it isn't done
/// twice. Messages go as the outbox sends them, by their own ids.
fn sent_once(request: &Request) -> bool {
    matches!(
        request,
        Request::Answer { .. }
            | Request::Stop { .. }
            | Request::Delete { .. }
            | Request::Update { .. }
            | Request::Continue { .. }
            | Request::SendQueued { .. }
            | Request::CancelQueued { .. }
            | Request::SetUi { .. }
            | Request::UiTool { .. }
            | Request::CloseTerminal { .. }
            | Request::AddProject { .. }
            | Request::NewProject { .. }
            | Request::CloneRepo { .. }
            | Request::RemoveProject { .. }
            | Request::SetProjectIcon { .. }
            | Request::SwitchBranch { .. }
            | Request::InitRepository { .. }
            | Request::WorktreeStart { .. }
            | Request::UpdateBase { .. }
            | Request::PullRequestAction { .. }
            | Request::PullRequestEdit { .. }
            | Request::WorkflowRunAction { .. }
            | Request::LinkPullRequest { .. }
            | Request::MoveThread { .. }
            | Request::UseLimitReset { .. }
            | Request::GatewayLimitReset { .. }
            | Request::SaveAgentAccount { .. }
            | Request::RemoveAgentAccount { .. }
            | Request::MakeAgentAccountDefault { .. }
            | Request::LinearUpdate { .. }
            | Request::LinearComment { .. }
            | Request::LinearCreate { .. }
            | Request::RicracUpdate { .. }
            | Request::RicracComment { .. }
            | Request::RicracCreate { .. }
            | Request::QueueUpdate { .. }
            | Request::CancelQueuedUpdate { .. }
            | Request::DeleteCopy { .. }
    )
}

/// As much of a welcome as says which Motile the server runs, read from one the client can't read.
#[derive(Deserialize)]
struct Peek {
    #[serde(rename = "type")]
    kind: String,
    #[serde(alias = "host")]
    server: Option<PeekServer>,
}

#[derive(Deserialize)]
struct PeekServer {
    #[serde(default)]
    version: String,
    protocol: u32,
}

/// Which of the two has to be updated, when the client couldn't read the server's welcome `body`
/// because one of them is behind the other.
fn outdated(body: &[u8], client_version: Option<&str>) -> Option<Status> {
    let peek: Peek = serde_json::from_slice(body).ok()?;
    let server = peek.server.filter(|_| peek.kind == "welcome")?;
    let client_behind = if server.protocol != PROTOCOL_VERSION {
        server.protocol > PROTOCOL_VERSION
    } else {
        let client = client_version.filter(|client| *client != server.version)?;
        is_older(client, &server.version)
    };
    let (state, error) = match client_behind {
        true => (State::ClientOutdated, "This server is newer than this app. Update the app to connect."),
        false => (State::ServerOutdated, "This server is older than this app. Update the server to connect."),
    };
    Some(Status { state, error: Some(error.to_string()), ..Status::default() })
}

#[cfg(test)]
mod tests {
    use motile_protocol::ALPN;
    use motile_protocol::identity::DeviceKey;

    use super::*;
    use crate::connection::bind;

    /// A server that takes every stream and never answers one.
    async fn silent_server() -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                tokio::spawn(async move {
                    let mut streams = Vec::new();
                    while let Ok(stream) = connection.accept_bi().await {
                        streams.push(stream);
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    /// A server that sends its threads, then takes every other stream and never answers it, as
    /// a connection that looks open but carries nothing does.
    async fn server_that_stops_answering() -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                tokio::spawn(async move {
                    let mut streams = Vec::new();
                    while let Ok((mut send, recv)) = connection.accept_bi().await {
                        if streams.is_empty() {
                            let server = serde_json::json!({
                                "version": "1.0.0", "protocol": PING_PROTOCOL, "hostname": "studio", "home": "/",
                                "agents": [], "models": [],
                            });
                            let server = serde_json::from_value(server).unwrap();
                            let welcome = Message::Welcome { server, threads: Vec::new(), projects: Vec::new() };
                            motile_protocol::frame::write_frame(&mut send, &welcome).await.unwrap();
                        }
                        streams.push((send, recv));
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    /// A server that sends its threads and answers every check, but never answers anything else,
    /// as one whose answer to a request got lost does.
    async fn server_that_loses_an_answer() -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                tokio::spawn(async move {
                    let mut unanswered = Vec::new();
                    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                        let Ok(Some(request)) = motile_protocol::frame::read_frame::<_, Request>(&mut recv).await
                        else {
                            continue;
                        };
                        let answer = match request {
                            Request::Subscribe => {
                                let server = serde_json::json!({
                                    "version": "1.0.0", "protocol": PING_PROTOCOL, "hostname": "studio", "home": "/",
                                    "agents": [], "models": [],
                                });
                                let server = serde_json::from_value(server).unwrap();
                                Message::Welcome { server, threads: Vec::new(), projects: Vec::new() }
                            }
                            Request::Ping => Message::Pong,
                            _ => {
                                unanswered.push((send, recv));
                                continue;
                            }
                        };
                        motile_protocol::frame::write_frame(&mut send, &answer).await.unwrap();
                        unanswered.push((send, recv));
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    /// A server that answers every check at once but sends its threads only `after`, as one
    /// that is busy does.
    async fn server_slow_to_welcome(after: Duration) -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                tokio::spawn(async move {
                    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                        tokio::spawn(async move {
                            let Ok(Some(request)) = motile_protocol::frame::read_frame::<_, Request>(&mut recv).await
                            else {
                                return;
                            };
                            let answer = match request {
                                Request::Subscribe => {
                                    tokio::time::sleep(after).await;
                                    let server = serde_json::json!({
                                        "version": "1.0.0", "protocol": PING_PROTOCOL, "hostname": "studio",
                                        "home": "/", "agents": [], "models": [],
                                    });
                                    let server = serde_json::from_value(server).unwrap();
                                    Message::Welcome { server, threads: Vec::new(), projects: Vec::new() }
                                }
                                Request::Ping => Message::Pong,
                                _ => return std::future::pending().await,
                            };
                            let _ = motile_protocol::frame::write_frame(&mut send, &answer).await;
                            std::future::pending::<()>().await;
                        });
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    #[tokio::test]
    async fn a_server_that_answers_checks_is_waited_for_until_it_sends_its_threads() {
        let after = WELCOME_TIMEOUT + WELCOME_RECHECK * 2;
        let (_server, address) = server_slow_to_welcome(after).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);

        let settled = tokio::time::timeout(after + Duration::from_secs(10), async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event
                    && status.state != State::Connecting
                {
                    return status;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the threads never came");

        assert_eq!(settled.state, State::Connected, "{:?}", settled.error);
        link.shutdown();
    }

    #[tokio::test]
    async fn a_server_that_answers_checks_but_never_sends_its_threads_is_given_up_at_last() {
        let (_server, address) = server_slow_to_welcome(Duration::from_secs(3600)).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let started = tokio::time::Instant::now();
        let link = Link::connect(endpoint, address, Away::new(), events, false);

        let settled = tokio::time::timeout(WELCOME_LIMIT + Duration::from_secs(10), async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event
                    && status.state != State::Connecting
                {
                    return status;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the link waited for the threads forever");

        assert!(started.elapsed() >= WELCOME_LIMIT, "gave up after {:?}", started.elapsed());
        assert_eq!(settled.state, State::Disconnected);
        assert_eq!(settled.error.as_deref(), Some("Your server didn't send its threads in time."));
        link.shutdown();
    }

    #[tokio::test]
    async fn a_message_whose_answer_never_comes_is_given_up_to_be_sent_again() {
        let (_server, address) = server_that_loses_an_answer().await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, _heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);
        while link.status().state != State::Connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let within = Duration::from_secs(12);
        let message = Request::Send {
            thread_id: Some("t".to_string()),
            new_thread: None,
            text: "hi".to_string(),
            attachments: Vec::new(),
            now: false,
            context: None,
            message_id: Some("m".to_string()),
            side_chats: Vec::new(),
        };
        let sent = link.request_within(&message, within);
        let failed =
            tokio::time::timeout(within + Duration::from_secs(5), sent).await.expect("the message waited forever");

        let error = failed.unwrap_err().to_string();
        assert!(offline(&error), "{error}");
        assert_eq!(link.status().state, State::Connected);
        link.shutdown();
    }

    #[tokio::test]
    async fn a_connection_that_stops_carrying_requests_is_given_up_and_says_why() {
        let (_server, address) = server_that_stops_answering().await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);
        while link.status().state != State::Connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let within = SUSPECT_AFTER + PING_WITHIN + Duration::from_secs(5);
        let request = Request::Skills { project_id: "p".to_string() };
        let failed = tokio::time::timeout(within, link.request(&request)).await.expect("the request waited forever");
        let given_up = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event
                    && status.state == State::Disconnected
                {
                    return status;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the link still says it is connected");

        let error = failed.unwrap_err().to_string();
        assert!(offline(&error), "{error}");
        assert!(error.contains("Your server stopped answering"), "{error}");
        assert!(given_up.error.unwrap().starts_with("Your server stopped answering: a check got no answer within 5s"));
        link.shutdown();
    }

    #[tokio::test]
    async fn a_connection_that_ends_while_the_client_is_away_dials_again_without_saying_why() {
        let (_server, address) = server_that_stops_answering().await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let away = Away::new();
        let link = Link::connect(endpoint, address, away.clone(), events, false);
        while link.status().state != State::Connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        while heard.try_recv().is_ok() {}

        away.backgrounded();
        let within = SUSPECT_AFTER + PING_WITHIN + Duration::from_secs(5);
        let request = Request::Skills { project_id: "p".to_string() };
        let _ = tokio::time::timeout(within, link.request(&request)).await.expect("the request waited forever");
        let dialing = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event
                    && status.state != State::Connected
                {
                    return status;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the link still says it is connected");

        assert_eq!(dialing, Status { state: State::Connecting, ..Status::default() });
        link.shutdown();
    }

    #[tokio::test]
    async fn replacing_the_endpoint_dials_again_without_saying_why() {
        let (_server, address) = server_that_stops_answering().await;
        let key = DeviceKey::generate();
        let stale = bind(&key, true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(stale.clone(), address, Away::new(), events, false);
        while link.status().state != State::Connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        while heard.try_recv().is_ok() {}

        // As the core replaces an endpoint: the old one is closed while the new one is bound, which
        // takes a while, and only then do the links hear of it.
        link.retire();
        crate::connection::leave_relays(&stale, None).await;
        stale.close().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        link.redial_on(bind(&key, true).await.unwrap());
        while link.status().state != State::Connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let mut said = Vec::new();
        while let Ok((_, event)) = heard.try_recv() {
            if let LinkEvent::Status(status) = event {
                said.push(status);
            }
        }
        assert!(said.iter().all(|status| status.error.is_none() && status.state != State::Disconnected), "{said:?}");
        link.shutdown();
    }

    /// A server that answers the thread list with `welcome`, and never answers anything else.
    async fn server_that_welcomes(welcome: serde_json::Value) -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                let welcome = welcome.clone();
                tokio::spawn(async move {
                    let mut streams = Vec::new();
                    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                        let request: Option<Request> = motile_protocol::frame::read_frame(&mut recv).await.unwrap();
                        if request == Some(Request::Subscribe) {
                            motile_protocol::frame::write_frame(&mut send, &welcome).await.unwrap();
                        }
                        streams.push((send, recv));
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    fn welcome(version: &str, protocol: u32, agent: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "welcome", "projects": [],
            "server": {"version": version, "protocol": protocol, "hostname": "studio", "home": "/", "agents": [], "models": []},
            "threads": [{
                "id": "t", "title": "", "project_id": "p", "cwd": "/", "agent": agent, "model": null, "effort": null,
                "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null, "running": false,
                "needs_approval": false, "turn_ended_at": null, "rev": 1,
            }],
        })
    }

    #[tokio::test]
    async fn a_server_too_new_to_read_says_the_client_needs_an_update_and_stays_connected() {
        let (_server, address) = server_that_welcomes(welcome("9.0.0", PROTOCOL_VERSION + 1, "hal")).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, _heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);

        let outdated = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let status = link.status();
                if status.state != State::Connecting {
                    return status;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the link kept connecting");

        assert_eq!(outdated.state, State::ClientOutdated);
        assert_eq!(outdated.error.as_deref(), Some("This server is newer than this app. Update the app to connect."));
        assert!(link.connection().await.is_ok(), "the connection was let go");
        link.shutdown();
    }

    #[test]
    fn an_unreadable_welcome_says_which_side_is_behind() {
        let body = |version: &str, protocol: u32| serde_json::to_vec(&welcome(version, protocol, "hal")).unwrap();
        let state = |body: Vec<u8>, client: Option<&str>| outdated(&body, client).map(|status| status.state);

        assert_eq!(state(body("2.0.0", PROTOCOL_VERSION + 1), Some("1.0.0")), Some(State::ClientOutdated));
        assert_eq!(state(body("2.0.0", PROTOCOL_VERSION - 1), Some("3.0.0")), Some(State::ServerOutdated));
        assert_eq!(state(body("1.0.10", PROTOCOL_VERSION), Some("1.0.9")), Some(State::ClientOutdated));
        assert_eq!(state(body("1.0.9", PROTOCOL_VERSION), Some("1.0.10")), Some(State::ServerOutdated));
        assert_eq!(state(body("1.0.9", PROTOCOL_VERSION), Some("1.0.9")), None, "neither is behind");
        assert_eq!(state(body("1.0.9", PROTOCOL_VERSION), None), None, "the client's version isn't known");
        let other = serde_json::to_vec(&serde_json::json!({"type": "thread_upsert", "thread": {}})).unwrap();
        assert_eq!(state(other, Some("1.0.0")), None, "only a welcome says which program the server runs");
    }

    #[tokio::test]
    async fn a_server_that_never_sends_its_threads_is_dialed_again() {
        let (_server, address) = silent_server().await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);

        let given_up = tokio::time::timeout(WELCOME_TIMEOUT + Duration::from_secs(10), async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event
                    && status.state == State::Disconnected
                {
                    return status;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the link waited for the threads forever");

        assert_eq!(given_up.error.as_deref(), Some("Your server stopped answering: a check got no answer within 5s."));
        link.shutdown();
    }

    /// A server's address with nothing there any more.
    async fn server_that_is_off() -> ServerAddr {
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        endpoint.close().await;
        address
    }

    async fn next_status(heard: &mut mpsc::UnboundedReceiver<(String, LinkEvent)>, within: Duration) -> Option<Status> {
        let next = async {
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Status(status) = event {
                    return status;
                }
            }
            panic!("the link stopped");
        };
        tokio::time::timeout(within, next).await.ok()
    }

    #[tokio::test]
    async fn a_server_that_is_sometimes_off_shows_as_off_until_it_is_taken_to_be_always_on() {
        let address = server_that_is_off().await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, true);
        assert_eq!(link.status(), Status { state: State::Off, ..Status::default() });

        let dials = DIAL_TIMEOUT + OFF_RETRY_DELAYS[0] * 2;
        assert_eq!(next_status(&mut heard, Duration::from_secs(3)).await, None, "an off server said something");
        assert_eq!(link.status(), Status { state: State::Off, ..Status::default() });

        link.set_sometimes_off(false);
        assert_eq!(next_status(&mut heard, dials).await.map(|status| status.state), Some(State::Connecting));
        let failed = next_status(&mut heard, dials).await.expect("the dial never ended");
        assert_eq!(failed.state, State::Disconnected);
        assert!(failed.error.is_some());

        link.set_sometimes_off(true);
        assert_eq!(link.status(), Status { state: State::Off, ..Status::default() });
        link.shutdown();
    }

    /// What a fake server heard, for the test to look at.
    type Heard<T> = Arc<Mutex<Vec<T>>>;
    type Answered = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;
    /// What a server does with a request on its `n`th connection, counting from 0.
    type Answer = Arc<
        dyn Fn(
                usize,
                Request,
                iroh::endpoint::SendStream,
                iroh::endpoint::RecvStream,
                iroh::endpoint::Connection,
            ) -> Answered
            + Send
            + Sync,
    >;

    /// A server of the protocol that keeps answers by their ids, which welcomes its `n`th connection
    /// with the update `update(n)` and hands every other request to `answer`. One that says it
    /// restarts closes the connection a moment later, as a server that restarts does.
    async fn server_that_restarts(update: fn(usize) -> Option<&'static str>, answer: Answer) -> (Endpoint, ServerAddr) {
        let endpoint =
            Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![ALPN.to_vec()]).bind().await.unwrap();
        let accepting = endpoint.clone();
        tokio::spawn(async move {
            let mut count = 0;
            while let Some(incoming) = accepting.accept().await {
                let Ok(connection) = incoming.await else { continue };
                let (number, answer) = (count, answer.clone());
                count += 1;
                tokio::spawn(async move {
                    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                        let Ok(Some(request)) = read_frame::<_, Request>(&mut recv).await else { continue };
                        if request != Request::Subscribe {
                            tokio::spawn(answer(number, request, send, recv, connection.clone()));
                            continue;
                        }
                        let state = update(number);
                        let welcome = serde_json::json!({
                            "type": "welcome", "projects": [], "threads": [],
                            "server": {
                                "version": "1.0.0", "protocol": HANDOFF_PROTOCOL, "hostname": "studio", "home": "/",
                                "agents": [], "models": [], "update": state.map(|state| serde_json::json!({"state": state})),
                            },
                        });
                        write_frame(&mut send, &welcome).await.unwrap();
                        let restarting = connection.clone();
                        tokio::spawn(async move {
                            if state == Some("restarting") {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                restarting.close(0u32.into(), b"restarting");
                            }
                            let _kept = (send, recv);
                            std::future::pending::<()>().await
                        });
                    }
                });
            }
        });
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let address = format!("{}@127.0.0.1:{port}", endpoint.id()).parse().unwrap();
        (endpoint, address)
    }

    fn stays(_: usize) -> Option<&'static str> {
        None
    }

    async fn connected(link: &Link) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while link.status().state != State::Connected {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the link never connected");
    }

    async fn answer_ok(mut send: iroh::endpoint::SendStream) {
        write_frame(&mut send, &Message::Ok).await.unwrap();
        send.finish().unwrap();
        let _ = send.stopped().await;
    }

    #[tokio::test]
    async fn a_change_whose_answer_was_lost_is_sent_again_by_its_id_and_acknowledged_after() {
        let heard: Heard<(String, Vec<String>)> = Arc::default();
        let kept = heard.clone();
        let answer: Answer = Arc::new(move |number, request, send, _recv, connection| {
            let heard = kept.clone();
            Box::pin(async move {
                let Request::Once { id, acked, .. } = request else { return };
                heard.lock().unwrap().push((id, acked));
                match number {
                    0 => connection.close(0u32.into(), b"gone"),
                    _ => answer_ok(send).await,
                }
            })
        });
        let (_server, address) = server_that_restarts(stays, answer).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, _heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);
        connected(&link).await;

        let stop = Request::Stop { thread_id: "t".to_string() };
        let first = tokio::time::timeout(Duration::from_secs(10), link.request(&stop)).await.expect("never answered");
        let second = tokio::time::timeout(Duration::from_secs(10), link.request(&stop)).await.expect("never answered");

        assert_eq!(first.unwrap(), Message::Ok);
        assert_eq!(second.unwrap(), Message::Ok);
        let heard = heard.lock().unwrap().clone();
        assert_eq!(heard.len(), 3, "{heard:?}");
        assert_eq!(heard[0], heard[1], "sent again by the same id");
        assert!(heard[0].1.is_empty());
        assert_ne!(heard[2].0, heard[0].0);
        assert_eq!(heard[2].1, vec![heard[0].0.clone()], "the next one says the answer came");
        link.shutdown();
    }

    #[tokio::test]
    async fn a_change_its_server_never_answers_is_given_up_after_a_while() {
        let answer: Answer = Arc::new(|_, request, _, _, connection| {
            Box::pin(async move {
                if let Request::Once { .. } = request {
                    connection.close(0u32.into(), b"gone");
                }
            })
        });
        let (_server, address) = server_that_restarts(stays, answer).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, _heard) = mpsc::unbounded_channel();
        let link = Link::start(endpoint, address, Away::new(), events, false, Duration::from_secs(1));
        connected(&link).await;

        let stop = Request::Stop { thread_id: "t".to_string() };
        let given_up = tokio::time::timeout(Duration::from_secs(15), link.request(&stop)).await.expect("sent forever");

        assert_eq!(given_up.unwrap_err().to_string(), ONCE_GIVEN_UP);
        link.shutdown();
    }

    #[tokio::test]
    async fn a_server_that_restarts_is_dialed_again_at_once_and_never_shows_as_gone() {
        let answer: Answer = Arc::new(|_, _, _, _, _| Box::pin(async {}));
        let restarts_first = |number| (number == 0).then_some("restarting");
        let (_server, address) = server_that_restarts(restarts_first, answer).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);
        connected(&link).await;
        while heard.try_recv().is_ok() {}

        let back = next_status(&mut heard, Duration::from_secs(3)).await.expect("never said it is back");
        tokio::time::sleep(Duration::from_millis(500)).await;

        assert_eq!(back.state, State::Connected);
        let mut said = Vec::new();
        while let Ok((_, LinkEvent::Status(status))) = heard.try_recv() {
            said.push(status.state);
        }
        assert!(said.iter().all(|state| *state == State::Connected), "{said:?}");
        let connection = link.lock().connection.clone().expect("no connection");
        assert!(link.lock().restarting.is_none() && !connection.is_closed(), "still on the old connection");
        link.shutdown();
    }

    #[tokio::test]
    async fn alerts_missed_while_the_server_restarts_come_once_after() {
        let afters: Arc<Mutex<Vec<Option<u64>>>> = Arc::default();
        let kept = afters.clone();
        let answer: Answer = Arc::new(move |number, request, mut send, _recv, connection| {
            let afters = kept.clone();
            Box::pin(async move {
                let Request::WatchAlerts { after } = request else { return };
                afters.lock().unwrap().push(after);
                let ids: &[u64] = if number == 0 { &[1, 2] } else { &[2, 3] };
                for id in ids {
                    let alert = serde_json::json!({
                        "id": format!("a{id}"), "server_id": "s", "thread_id": "t", "kind": "finished",
                        "thread_title": "", "project": "", "body": "", "at": 1.0,
                    });
                    let alert = Message::Alert { alert: serde_json::from_value(alert).unwrap(), id: Some(*id) };
                    write_frame(&mut send, &alert).await.unwrap();
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
                if number == 0 {
                    connection.close(0u32.into(), b"gone");
                }
                std::future::pending::<()>().await
            })
        });
        let (_server, address) = server_that_restarts(stays, answer).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, mut heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);

        let alerts = tokio::time::timeout(Duration::from_secs(10), async {
            let mut alerts = Vec::new();
            while let Some((_, event)) = heard.recv().await {
                if let LinkEvent::Alert(alert) = event {
                    alerts.push(alert.id);
                }
                if alerts.len() == 3 {
                    return alerts;
                }
            }
            panic!("the link stopped");
        })
        .await
        .expect("the alerts never came");
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert_eq!(alerts, ["a1", "a2", "a3"]);
        assert!(!std::iter::from_fn(|| heard.try_recv().ok()).any(|(_, event)| matches!(event, LinkEvent::Alert(_))));
        assert_eq!(*afters.lock().unwrap(), [None, Some(2)]);
        link.shutdown();
    }

    #[tokio::test]
    async fn terminal_input_the_server_didnt_take_is_sent_again_on_the_next_connection() {
        let heard: Heard<(usize, Option<String>, TerminalInput)> = Arc::default();
        let kept = heard.clone();
        let answer: Answer = Arc::new(move |number, request, mut send, mut recv, connection| {
            let heard = kept.clone();
            Box::pin(async move {
                let Request::OpenTerminal { stream, .. } = request else { return };
                let taken = if number == 0 { 0 } else { 1 };
                write_frame(&mut send, &TerminalUpdate::Taken { seq: taken }).await.unwrap();
                for _ in 0..2 {
                    let input: TerminalInput = read_frame(&mut recv).await.unwrap().unwrap();
                    heard.lock().unwrap().push((number, stream.clone(), input));
                }
                if number == 0 {
                    write_frame(&mut send, &TerminalUpdate::Taken { seq: 1 }).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    connection.close(0u32.into(), b"gone");
                    return;
                }
                write_frame(&mut send, &TerminalUpdate::Exited { code: Some(0) }).await.unwrap();
                send.finish().unwrap();
                let _ = send.stopped().await;
            })
        });
        let (_server, address) = server_that_restarts(stays, answer).await;
        let endpoint = bind(&DeviceKey::generate(), true).await.unwrap();
        let (events, _heard) = mpsc::unbounded_channel();
        let link = Link::connect(endpoint, address, Away::new(), events, false);
        connected(&link).await;
        let typed = Mutex::new(Typed::default());
        let stream = typed.lock().unwrap().stream.clone();
        let request = Request::OpenTerminal {
            thread_id: "t".to_string(),
            terminal_id: "1".to_string(),
            cols: 80,
            rows: 24,
            create: false,
            project_id: None,
            stream: Some(stream.clone()),
        };
        let text = |text: &str| TerminalInput::Text { text: text.to_string() };
        let (inputs, mut received) = mpsc::unbounded_channel();
        inputs.send(text("a")).unwrap();
        inputs.send(text("b")).unwrap();

        let cut =
            tokio::time::timeout(Duration::from_secs(10), link.watch_terminal(&request, &mut received, &typed, |_| {}));
        let cut = cut.await.expect("the first stream never ended");
        inputs.send(text("c")).unwrap();
        let again =
            tokio::time::timeout(Duration::from_secs(10), link.watch_terminal(&request, &mut received, &typed, |_| {}));
        let again = again.await.expect("the second stream never ended");

        assert!(offline(&cut.unwrap_err().to_string()));
        again.unwrap();
        let numbered = |seq, input| TerminalInput::Numbered { seq, input: Box::new(input) };
        let expected = vec![
            (0, Some(stream.clone()), numbered(1, text("a"))),
            (0, Some(stream.clone()), numbered(2, text("b"))),
            (1, Some(stream.clone()), numbered(2, text("b"))),
            (1, Some(stream), numbered(3, text("c"))),
        ];
        assert_eq!(*heard.lock().unwrap(), expected);
        link.shutdown();
    }
}
