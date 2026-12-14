//! The app's end of the core. The core runs on a tokio runtime of its own and serves every window:
//! each window's store has a port, whose events arrive on a channel the store drains on the main
//! thread. A thread's events go to the port that opened it, the rest to every port. A command's
//! answer comes back as a `reply` event, which is handed to the closure the command was sent with.
//! A large answer is read into what the app keeps on the core's thread, before it reaches the main
//! thread.

use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use motile_core::api::{Command, Config, Event};
use motile_core::core::Handle;
use serde_json::Value;
use tokio::runtime::Runtime;

use crate::transcript::model::{self, Prepared};

pub type Read = Box<dyn Any + Send>;
type Reader = Box<dyn FnOnce(Value) -> Read + Send>;

pub enum Incoming {
    Event(Box<Event>),
    /// The answer to a command sent with `send_read`, already read.
    Read {
        id: u64,
        result: Result<Read, CoreError>,
    },
    /// Rows of a transcript, made ready to draw.
    Rows(Box<Prepared>),
}

struct Port {
    id: u64,
    sender: UnboundedSender<Incoming>,
    /// It waits for its `replayed` event, which already holds what is told to every port meanwhile.
    replaying: bool,
}

#[derive(Default)]
struct Routes {
    ports: Vec<Port>,
    /// The port that has each open thread.
    owners: HashMap<String, u64>,
    readers: HashMap<u64, (u64, Reader)>,
    /// The port each `replay` command came from.
    replays: HashMap<u64, u64>,
    opening: Option<Opening>,
}

/// The thread the main thread waits to show the opening rows of, and the command that opens it.
struct Opening {
    thread_id: String,
    command: u64,
    ready: SyncSender<()>,
}

impl Routes {
    /// The main thread waiting for an opening thread's rows has them, or the core's answer that
    /// they aren't coming.
    fn opened(&self, matches: impl FnOnce(&Opening) -> bool) {
        if let Some(opening) = self.opening.as_ref().filter(|opening| matches(opening)) {
            let _ = opening.ready.try_send(());
        }
    }
}

impl Routes {
    /// Sends to the port, or to the first port without one.
    fn send(&self, port: Option<u64>, incoming: Incoming) {
        let port = match port {
            Some(id) => self.ports.iter().find(|port| port.id == id),
            None => self.ports.first(),
        };
        let Some(port) = port else { return };
        let _ = port.sender.unbounded_send(incoming);
    }

    fn broadcast(&self, event: Event, replies: bool) {
        for port in self.ports.iter().filter(|port| replies || !port.replaying) {
            let _ = port.sender.unbounded_send(Incoming::Event(Box::new(event.clone())));
        }
    }
}

struct Hub {
    _runtime: Runtime,
    handle: Handle,
    next_id: AtomicU64,
    next_port: AtomicU64,
    routes: Arc<Mutex<Routes>>,
}

impl Hub {
    fn routes(&self) -> MutexGuard<'_, Routes> {
        lock(&self.routes)
    }

    fn port(self: &Rc<Self>) -> (Bridge, UnboundedReceiver<Incoming>) {
        let (sender, events) = unbounded();
        let id = self.next_port.fetch_add(1, Ordering::Relaxed);
        self.routes().ports.push(Port { id, sender, replaying: false });
        (Bridge { hub: self.clone(), port: id }, events)
    }
}

fn lock(routes: &Mutex<Routes>) -> MutexGuard<'_, Routes> {
    routes.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What a port receives of an event.
fn incoming(event: Event) -> Incoming {
    match model::prepare(event) {
        Ok(prepared) => Incoming::Rows(Box::new(prepared)),
        Err(event) => Incoming::Event(Box::new(event)),
    }
}

fn route(routes: &Mutex<Routes>, event: Event) {
    match event {
        Event::Reply { id, ok, value } => {
            let reader = lock(routes).readers.remove(&id);
            let Some((port, read)) = reader else {
                let routes = lock(routes);
                routes.broadcast(Event::Reply { id, ok, value }, true);
                return routes.opened(|opening| opening.command == id);
            };
            let result = if ok { Ok(read(value)) } else { Err(CoreError::of(&value)) };
            lock(routes).send(Some(port), Incoming::Read { id, result });
        }
        Event::Replayed { id, events } => {
            let routes_of = routes;
            let mut routes = lock(routes);
            let Some(port) = routes.replays.remove(&id) else { return };
            if let Some(waiting) = routes.ports.iter_mut().find(|waiting| waiting.id == port) {
                waiting.replaying = false;
            }
            drop(routes);
            for event in events {
                let incoming = incoming(event);
                lock(routes_of).send(Some(port), incoming);
            }
        }
        event => {
            let Some(thread_id) = event.thread_id() else { return lock(routes).broadcast(event, false) };
            let owner = lock(routes).owners.get(thread_id).copied();
            let opens = match &event {
                Event::Rows { thread_id, reset: true, .. } => Some(thread_id.clone()),
                _ => None,
            };
            let incoming = incoming(event);
            let routes = lock(routes);
            routes.send(owner, incoming);
            if let Some(thread_id) = opens {
                routes.opened(|opening| opening.thread_id == thread_id);
            }
        }
    }
}

/// A window's port to the core.
pub struct Bridge {
    hub: Rc<Hub>,
    port: u64,
}

impl Bridge {
    /// Starts the core, with the first window's port.
    pub fn start(config: Config) -> anyhow::Result<(Self, UnboundedReceiver<Incoming>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build()?;
        let routes: Arc<Mutex<Routes>> = Arc::default();
        let routing = routes.clone();
        let sink = Arc::new(move |event: Event| route(&routing, event));
        let handle = {
            let _guard = runtime.enter();
            motile_core::core::start(config, sink)?
        };
        let hub = Rc::new(Hub {
            _runtime: runtime,
            handle,
            next_id: AtomicU64::new(1),
            next_port: AtomicU64::new(1),
            routes,
        });
        Ok(hub.port())
    }

    /// A port for another window, which is told the account as it is now before anything else.
    pub fn open_port(&self) -> (Self, UnboundedReceiver<Incoming>) {
        let (bridge, events) = self.hub.port();
        let id = bridge.next_id();
        {
            let mut routes = self.hub.routes();
            routes.replays.insert(id, bridge.port);
            if let Some(port) = routes.ports.iter_mut().find(|port| port.id == bridge.port) {
                port.replaying = true;
            }
        }
        self.hub.handle.send(id, Command::Replay);
        (bridge, events)
    }

    pub fn port(&self) -> u64 {
        self.port
    }

    /// The port that has the thread open, if any.
    pub fn owner_of(&self, thread_id: &str) -> Option<u64> {
        self.hub.routes().owners.get(thread_id).copied()
    }

    fn next_id(&self) -> u64 {
        self.hub.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn follow(&self, command: &Command) {
        let mut routes = self.hub.routes();
        match command {
            Command::OpenThread { thread_id, .. } => {
                routes.owners.insert(thread_id.clone(), self.port);
            }
            Command::CloseThread { thread_id } if routes.owners.get(thread_id) == Some(&self.port) => {
                routes.owners.remove(thread_id);
            }
            _ => {}
        }
    }

    /// Sends the command and answers with its id, which its reply carries.
    pub fn send(&mut self, command: Command) -> u64 {
        let id = self.next_id();
        self.follow(&command);
        self.hub.handle.send(id, command);
        id
    }

    /// Opens the thread. `wait_for_opening` then waits for the rows it opens with.
    pub fn open_thread(&mut self, server_id: String, thread_id: String) -> (u64, Receiver<()>) {
        let id = self.next_id();
        let (ready, opened) = sync_channel(2);
        self.hub.routes().opening = Some(Opening { thread_id: thread_id.clone(), command: id, ready });
        let command = Command::OpenThread { server_id, thread_id };
        self.follow(&command);
        self.hub.handle.send(id, command);
        (id, opened)
    }

    /// Waits, `wait` at most, until the port has the rows of the thread `open_thread` opened, or
    /// the core's answer that they aren't coming. The core reads them from its cache, so this
    /// takes milliseconds.
    pub fn wait_for_opening(&self, opened: Receiver<()>, wait: Duration) -> bool {
        let ready = opened.recv_timeout(wait).is_ok();
        self.hub.routes().opening = None;
        ready
    }

    /// Sends a command whose answer `read` turns into what the app keeps, off the main thread.
    pub fn send_read<T: Send + 'static>(
        &mut self,
        command: Command,
        read: impl FnOnce(Value) -> T + Send + 'static,
    ) -> u64 {
        let id = self.next_id();
        let reader: Reader = Box::new(move |value| Box::new(read(value)));
        self.hub.routes().readers.insert(id, (self.port, reader));
        self.follow(&command);
        self.hub.handle.send(id, command);
        id
    }

    pub fn stop(&self) {
        self.hub.handle.stop();
    }
}

impl Drop for Bridge {
    /// Closes the threads the window had open, for another window to open them.
    fn drop(&mut self) {
        let owned: Vec<String> = {
            let mut routes = self.hub.routes();
            routes.ports.retain(|port| port.id != self.port);
            let owned: Vec<String> =
                routes.owners.iter().filter(|(_, port)| **port == self.port).map(|(id, _)| id.clone()).collect();
            routes.owners.retain(|_, port| *port != self.port);
            owned
        };
        for thread_id in owned {
            let id = self.next_id();
            self.hub.handle.send(id, Command::CloseThread { thread_id });
        }
    }
}

/// What went wrong with a command, as its reply says.
#[derive(Clone, PartialEq, Debug)]
pub struct CoreError {
    pub message: String,
    /// What to run on the server's machine for what it couldn't do itself.
    pub install: Option<crate::models::InstallCommand>,
}

impl CoreError {
    pub fn of(value: &Value) -> Self {
        Self {
            message: value["error"].as_str().unwrap_or("Something went wrong.").to_string(),
            install: serde_json::from_value(value["install"].clone()).ok(),
        }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl From<String> for CoreError {
    fn from(message: String) -> Self {
        Self { message, install: None }
    }
}

impl From<&str> for CoreError {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

impl From<CoreError> for String {
    fn from(error: CoreError) -> Self {
        error.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(count: u64) -> (Mutex<Routes>, Vec<UnboundedReceiver<Incoming>>) {
        let mut routes = Routes::default();
        let mut receivers = Vec::new();
        for id in 1..=count {
            let (sender, events) = unbounded();
            routes.ports.push(Port { id, sender, replaying: false });
            receivers.push(events);
        }
        (Mutex::new(routes), receivers)
    }

    /// What each port was told, by the events' types.
    fn told(receivers: &mut [UnboundedReceiver<Incoming>]) -> Vec<Vec<String>> {
        let kind = |incoming: Incoming| match incoming {
            Incoming::Event(event) => serde_json::to_value(&*event).unwrap()["type"].as_str().unwrap().to_string(),
            Incoming::Read { .. } => "read".into(),
            Incoming::Rows(_) => "rows".into(),
        };
        receivers.iter_mut().map(|events| std::iter::from_fn(|| events.try_recv().ok()).map(kind).collect()).collect()
    }

    fn kinds(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|kind| kind.to_string()).collect()
    }

    fn error(thread_id: &str) -> Event {
        Event::ThreadError { thread_id: thread_id.into(), message: String::new() }
    }

    #[test]
    fn a_threads_events_go_to_the_window_that_has_it_open_and_the_rest_to_every_window() {
        let (routes, mut receivers) = ports(2);
        lock(&routes).owners.insert("b".into(), 2);
        route(&routes, error("b"));
        route(&routes, error("unopened"));
        route(&routes, Event::Badge { count: 1 });
        assert_eq!(told(&mut receivers), [kinds(&["thread_error", "badge"]), kinds(&["thread_error", "badge"])]);
    }

    #[test]
    fn a_window_that_opens_later_hears_its_replay_before_what_every_window_is_told() {
        let (routes, mut receivers) = ports(2);
        {
            let mut routes = lock(&routes);
            routes.ports[1].replaying = true;
            routes.replays.insert(9, 2);
        }
        route(&routes, Event::Badge { count: 1 });
        route(&routes, Event::Reply { id: 3, ok: true, value: Value::Null });
        route(&routes, Event::Replayed { id: 9, events: vec![Event::Badge { count: 1 }, Event::Restored] });
        route(&routes, Event::Badge { count: 2 });
        assert_eq!(
            told(&mut receivers),
            [kinds(&["badge", "reply", "badge"]), kinds(&["reply", "badge", "restored", "badge"])]
        );
    }
}
