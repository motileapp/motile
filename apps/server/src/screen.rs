//! The server's screen for the account's clients: a client watches it as H.264 and controls it with
//! its pointer and keys. A backend captures the screen into a `Feed` and takes the input; the
//! session encodes the latest picture whenever the stream has room, so that a slow connection skips
//! pictures instead of falling behind.

mod encode;
mod fake;
pub mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod wallpaper;
#[cfg(windows)]
mod windows;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iroh::endpoint::{RecvStream, SendStream};
use motile_protocol::frame::read_frame;
use motile_protocol::screen::{
    Frame, MAX_CLIPBOARD, Packet, ScreenInfo, ScreenInput, ScreenState, ScreenUpdate, write_packet,
};
use tokio::sync::{mpsc, watch};

use crate::computer_use::ComputerUse;
use crate::computer_use::bots::Watching;
pub use encode::{Encoder, fit};

/// Names a folder that makes the screen a moving test picture, for the tests and the dev apps. It
/// writes the input it gets to `input.jsonl` there, and shows a lock screen while `locked` exists.
pub const STAND_IN: &str = "MOTILE_SCREEN_STAND_IN";
const CHECKED_EVERY: Duration = Duration::from_secs(30);
/// The largest picture a client may ask for.
const MAX_SIDE: u32 = 4096;

/// A picture of the screen as a backend captured it.
pub enum Raw {
    /// BGRA rows `stride` bytes apart, at any size: the session scales it to what the client shows.
    Pixels { width: u32, height: u32, stride: usize, data: Vec<u8> },
    /// A picture the capture already made the size the client shows.
    #[cfg(target_os = "macos")]
    Surface(macos::Surface),
}

impl Raw {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Raw::Pixels { width, height, .. } => (*width, *height),
            #[cfg(target_os = "macos")]
            Raw::Surface(surface) => surface.size(),
        }
    }
}

/// What captures the screen into a `Feed`, and does what the client does to it. Dropping it stops
/// the capture.
pub trait Backend: Send {
    fn input(&mut self, input: ScreenInput);
    /// The client now shows the picture at most `width` by `height`. The session scales `Pixels`
    /// itself; a backend that captures at a size changes it.
    fn resize(&mut self, _width: u32, _height: u32) {}
}

/// What a backend hands the session: the latest picture and what it says of the screen.
pub struct Feed {
    state: Mutex<FeedState>,
    changed: Condvar,
}

struct FeedState {
    latest: Option<Raw>,
    locked: bool,
    empty: bool,
    keyframe: bool,
    target: (u32, u32),
    updates: VecDeque<ScreenUpdate>,
    pointer: Option<(f64, f64)>,
    pointer_moved: bool,
    /// What was last copied on the server, until the client is told.
    copied: Option<String>,
    closed: bool,
}

enum Next {
    Picture { raw: Raw, locked: bool, keyframe: bool, target: (u32, u32) },
    Update(ScreenUpdate),
    Closed,
}

impl Feed {
    fn new(width: u32, height: u32) -> Arc<Self> {
        let state = FeedState {
            latest: None,
            locked: false,
            empty: false,
            keyframe: true,
            target: clamp_target(width, height),
            updates: VecDeque::new(),
            pointer: None,
            pointer_moved: false,
            copied: None,
            closed: false,
        };
        Arc::new(Self { state: Mutex::new(state), changed: Condvar::new() })
    }

    fn lock(&self) -> MutexGuard<'_, FeedState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Replaces the picture the session encodes next.
    pub fn push(&self, raw: Raw) {
        self.lock().latest = Some(raw);
        self.changed.notify_all();
    }

    /// Whether the pictures from now on are of the lock screen.
    pub fn set_locked(&self, locked: bool) {
        let mut state = self.lock();
        if state.locked != locked {
            state.locked = locked;
            state.latest = None;
        }
    }

    pub fn locked(&self) -> bool {
        self.lock().locked
    }

    /// Whether no app is open on the screen computer use gives the agents: the client is told when
    /// it changes.
    pub fn set_empty(&self, empty: bool) {
        let mut state = self.lock();
        if state.empty == empty {
            return;
        }
        state.empty = empty;
        state.updates.push_back(ScreenUpdate::Empty { empty });
        drop(state);
        self.changed.notify_all();
    }

    /// Where the server's pointer is, as parts of the screen: the client is told where it last was
    /// each time it takes what comes next.
    pub fn set_pointer(&self, x: f64, y: f64) {
        let at = (x.clamp(0., 1.), y.clamp(0., 1.));
        let mut state = self.lock();
        if state.pointer == Some(at) {
            return;
        }
        state.pointer = Some(at);
        state.pointer_moved = true;
        drop(state);
        self.changed.notify_all();
    }

    /// What was copied on the server: the client is told the last of it each time it takes what
    /// comes next.
    pub fn set_clipboard(&self, text: String) {
        if text.len() > MAX_CLIPBOARD {
            return;
        }
        self.lock().copied = Some(text);
        self.changed.notify_all();
    }

    /// The screen can't be shown any more: the client is told why, and the session ends.
    pub fn fail(&self, message: impl Into<String>) {
        self.lock().updates.push_back(ScreenUpdate::Error { message: message.into() });
        self.changed.notify_all();
    }

    /// The largest picture the client shows.
    pub fn target(&self) -> (u32, u32) {
        self.lock().target
    }

    /// Whether the session ended, so the backend's threads stop.
    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    fn set_target(&self, width: u32, height: u32) {
        let mut state = self.lock();
        state.target = clamp_target(width, height);
        state.keyframe = true;
    }

    fn request_keyframe(&self) {
        self.lock().keyframe = true;
    }

    fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    /// Waits for what the session sends next: what the backend said first, then the latest picture.
    fn next(&self) -> Next {
        let mut state = self.lock();
        loop {
            if state.closed {
                return Next::Closed;
            }
            if let Some(update) = state.updates.pop_front() {
                return Next::Update(update);
            }
            if std::mem::take(&mut state.pointer_moved)
                && let Some((x, y)) = state.pointer
            {
                return Next::Update(ScreenUpdate::Pointer { x, y });
            }
            if let Some(text) = state.copied.take() {
                return Next::Update(ScreenUpdate::Clipboard { text });
            }
            if let Some(raw) = state.latest.take() {
                let keyframe = std::mem::take(&mut state.keyframe);
                return Next::Picture { raw, locked: state.locked, keyframe, target: state.target };
            }
            state = self.changed.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

/// What reaches the X11 screen: the one computer use runs the agents' apps on, or the desktop.
#[cfg(target_os = "linux")]
fn display_variables(computer_use: &ComputerUse) -> Option<Vec<(String, String)>> {
    let driver = computer_use.access().map(|access| access.screen).filter(|screen| !screen.is_empty());
    driver.or_else(crate::computer_use::linux_desktop)
}

fn clamp_target(width: u32, height: u32) -> (u32, u32) {
    (width.clamp(64, MAX_SIDE), height.clamp(64, MAX_SIDE))
}

/// Whether the server can show its screen, kept current for the clients.
pub struct Screen {
    computer_use: Arc<ComputerUse>,
    stand_in: Option<PathBuf>,
    info: watch::Sender<Option<ScreenInfo>>,
}

/// The folder of the stand-in screen the server shows in place of its own, if it has one.
pub fn stand_in() -> Option<PathBuf> {
    std::env::var_os(STAND_IN).filter(|folder| !folder.is_empty()).map(PathBuf::from)
}

impl Screen {
    pub fn new(computer_use: Arc<ComputerUse>) -> Arc<Self> {
        let stand_in = stand_in();
        let info = stand_in.as_ref().map(|_| ScreenInfo { state: ScreenState::Ready { lock_screen: true } });
        Arc::new(Self { computer_use, stand_in, info: watch::Sender::new(info) })
    }

    /// None on a system whose screen can't be shown.
    pub fn info(&self) -> Option<ScreenInfo> {
        self.info.borrow().clone()
    }

    /// Changes whenever `info` would say something else.
    pub fn changes(&self) -> watch::Receiver<Option<ScreenInfo>> {
        self.info.subscribe()
    }

    /// Checks now and then whether the screen can be shown.
    pub fn keep_checking(self: &Arc<Self>) {
        #[cfg(target_os = "macos")]
        let permissions_stand_in = crate::computer_use::macos::stands_in();
        #[cfg(not(target_os = "macos"))]
        let permissions_stand_in = false;
        if self.stand_in.is_some() && !permissions_stand_in {
            return;
        }
        let screen = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(this) = screen.upgrade() else { return };
                let info = this.check().await;
                this.info.send_if_modified(|kept| std::mem::replace(kept, info.clone()) != info);
                drop(this);
                tokio::time::sleep(CHECKED_EVERY).await;
            }
        });
    }

    #[cfg(target_os = "macos")]
    async fn check(&self) -> Option<ScreenInfo> {
        Some(ScreenInfo { state: macos::state().await })
    }

    #[cfg(target_os = "linux")]
    async fn check(&self) -> Option<ScreenInfo> {
        let computer_use = self.computer_use.clone();
        let found = tokio::task::spawn_blocking(move || display_variables(&computer_use)).await;
        let state = match found {
            Ok(Some(_)) => ScreenState::Ready { lock_screen: false },
            _ => ScreenState::Unavailable { message: linux::NO_SCREEN.to_string(), no_desktop: true },
        };
        Some(ScreenInfo { state })
    }

    #[cfg(windows)]
    async fn check(&self) -> Option<ScreenInfo> {
        Some(ScreenInfo { state: self::windows::state().await })
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    async fn check(&self) -> Option<ScreenInfo> {
        None
    }

    fn start(&self, feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
        if let Some(folder) = &self.stand_in {
            return fake::start(folder.clone(), feed);
        }
        let _ = &self.computer_use;
        #[cfg(target_os = "macos")]
        return macos::start(feed);
        #[cfg(target_os = "linux")]
        return linux::start(
            display_variables(&self.computer_use).ok_or_else(|| anyhow::anyhow!(linux::NO_SCREEN))?,
            feed,
        );
        #[cfg(windows)]
        return self::windows::start(feed);
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        anyhow::bail!("This server can't show its screen.")
    }

    /// Shows the screen to a client and takes its input, until either end stops.
    pub async fn serve(&self, width: u32, height: u32, send: SendStream, recv: RecvStream) -> anyhow::Result<()> {
        serve_from(width, height, send, recv, |feed| self.start(feed)).await
    }

    /// Shows a bot's screen of its own, which `watching` reaches, or why it can't.
    pub async fn serve_bot(
        &self,
        bot_id: &str,
        watching: anyhow::Result<Watching>,
        width: u32,
        height: u32,
        send: SendStream,
        recv: RecvStream,
    ) -> anyhow::Result<()> {
        let start = |feed: Arc<Feed>| -> anyhow::Result<Box<dyn Backend>> {
            let watching = watching.as_ref().map_err(|error| anyhow::anyhow!("{error:#}"))?;
            if let Some(folder) = &self.stand_in {
                let folder = folder.join("bots").join(bot_id);
                std::fs::create_dir_all(&folder)?;
                return fake::start(folder, feed);
            }
            #[cfg(target_os = "linux")]
            return linux::start(watching.variables.clone(), feed);
            #[cfg(not(target_os = "linux"))]
            {
                let _ = watching;
                anyhow::bail!("The bots share this server's screen.")
            }
        };
        serve_from(width, height, send, recv, start).await
    }
}

/// Shows what `start` captures to a client and takes its input, until either end stops.
async fn serve_from(
    width: u32,
    height: u32,
    mut send: SendStream,
    recv: RecvStream,
    start: impl FnOnce(Arc<Feed>) -> anyhow::Result<Box<dyn Backend>>,
) -> anyhow::Result<()> {
    let feed = Feed::new(width, height);
    let backend = match start(feed.clone()) {
        Ok(backend) => backend,
        Err(error) => {
            let update = ScreenUpdate::Error { message: format!("{error:#}") };
            write_packet(&mut send, &Packet::Update(update)).await?;
            send.finish()?;
            return Ok(());
        }
    };
    let (to_backend, for_backend) = std::sync::mpsc::channel::<ToBackend>();
    let driving =
        std::thread::Builder::new().name("screen-input".into()).spawn(move || drive(backend, &for_backend))?;
    let (packets, mut sent) = mpsc::channel::<Packet>(1);
    let encoding = {
        let feed = feed.clone();
        std::thread::Builder::new().name("screen-encoder".into()).spawn(move || encode_loop(&feed, &packets))?
    };
    let mut reading = tokio::spawn(read_inputs(recv, feed.clone(), to_backend));
    let ended = loop {
        tokio::select! {
            packet = sent.recv() => {
                let Some(packet) = packet else { break Ok(()) };
                let failed = matches!(packet, Packet::Update(ScreenUpdate::Error { .. }));
                if let Err(error) = write_packet(&mut send, &packet).await {
                    break Err(error.into());
                }
                if failed {
                    break Ok(());
                }
            }
            _ = &mut reading => break Ok(()),
            _ = send.stopped() => break Ok(()),
        }
    };
    feed.close();
    reading.abort();
    drop(sent);
    let _ = tokio::task::spawn_blocking(move || (encoding.join(), driving.join())).await;
    let _ = send.finish();
    ended
}

/// What the backend is told, on a thread of its own: its input can wait on the screen.
enum ToBackend {
    Input(ScreenInput),
    Resize(u32, u32),
}

/// Hands the backend what the client does until the session ends, then drops it.
fn drive(mut backend: Box<dyn Backend>, told: &std::sync::mpsc::Receiver<ToBackend>) {
    for told in told {
        match told {
            ToBackend::Input(input) => backend.input(input),
            ToBackend::Resize(width, height) => backend.resize(width, height),
        }
    }
}

async fn read_inputs(mut recv: RecvStream, feed: Arc<Feed>, backend: std::sync::mpsc::Sender<ToBackend>) {
    while let Ok(Some(input)) = read_frame::<_, ScreenInput>(&mut recv).await {
        let told = match input {
            ScreenInput::Resize { width, height } => {
                feed.set_target(width, height);
                backend.send(ToBackend::Resize(width, height))
            }
            ScreenInput::Keyframe => {
                feed.request_keyframe();
                Ok(())
            }
            ScreenInput::Other => Ok(()),
            input => backend.send(ToBackend::Input(input)),
        };
        if told.is_err() {
            return;
        }
    }
}

/// Encodes the latest picture each time the stream took the last one, on a thread of its own.
fn encode_loop(feed: &Feed, packets: &mpsc::Sender<Packet>) {
    let started = Instant::now();
    let mut encoder: Option<((u32, u32), Box<dyn Encoder>)> = None;
    let mut shown: Option<(u32, u32, bool)> = None;
    loop {
        let (raw, locked, mut keyframe, target) = match feed.next() {
            Next::Closed => return,
            Next::Update(update) => {
                if packets.blocking_send(Packet::Update(update)).is_err() {
                    return;
                }
                continue;
            }
            Next::Picture { raw, locked, keyframe, target } => (raw, locked, keyframe, target),
        };
        let raw = encode::fit_raw(raw, target);
        let size = raw.size();
        if encoder.as_ref().is_none_or(|(encoded, _)| *encoded != size) {
            match encode::new(size.0, size.1) {
                Ok(made) => encoder = Some((size, made)),
                Err(error) => {
                    let _ = packets.blocking_send(failed(&error.context("The picture couldn't be encoded.")));
                    return;
                }
            }
            keyframe = true;
        }
        if shown != Some((size.0, size.1, locked)) {
            shown = Some((size.0, size.1, locked));
            let picture = ScreenUpdate::Picture { width: size.0, height: size.1, locked };
            if packets.blocking_send(Packet::Update(picture)).is_err() {
                return;
            }
            keyframe = true;
        }
        let Some((_, encoding)) = encoder.as_mut() else { continue };
        let data = match encoding.encode(&raw, keyframe) {
            Ok(data) if data.is_empty() => continue,
            Ok(data) => data,
            Err(error) => {
                let _ = packets.blocking_send(failed(&error));
                return;
            }
        };
        let frame =
            Frame { timestamp_us: started.elapsed().as_micros() as u64, keyframe: encode::has_idr(&data), data };
        if packets.blocking_send(Packet::Frame(frame)).is_err() {
            return;
        }
    }
}

fn failed(error: &anyhow::Error) -> Packet {
    Packet::Update(ScreenUpdate::Error { message: format!("{error:#}") })
}
