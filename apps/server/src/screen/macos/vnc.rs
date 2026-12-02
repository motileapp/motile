//! The lock screen through Screen Sharing, signed in as the Mac's user. While the Mac is locked,
//! ScreenCaptureKit only sees black and macOS drops the events others post, but Screen Sharing
//! shows the lock screen and types into it.

use std::future::Ready;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::screen::ScreenInput;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use vnc::{PixelFormat, Rect, VncClient, VncConnector, VncEncoding, VncError, VncEvent, X11Event};

use super::super::{Feed, Raw, keys};

pub const ADDRESS: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 5900);
pub const SHARING_OFF: &str =
    "This Mac is locked. Turn on Screen Sharing in System Settings > General > Sharing to unlock it from here.";
const CONNECTED_WITHIN: Duration = Duration::from_secs(10);
/// How often it asks Screen Sharing for what changed, and hands the picture on.
const REFRESHED_EVERY: Duration = Duration::from_millis(33);
/// The points a client scrolls for one turn of a wheel.
const SCROLL_STEP: f64 = 20.0;
/// The lock screen drops keys that come faster than this apart.
const KEY_PACE: Duration = Duration::from_millis(80);
/// RFB's buttons for a wheel's turns: up, down, left, right.
const WHEEL: [u8; 4] = [8, 16, 32, 64];

/// How the connection ended.
pub enum Ended {
    /// Screen Sharing refused the user and password.
    Refused,
    /// It failed, and why, as the client reads it.
    Failed(String),
    /// The backend stopped it.
    Stopped,
}

/// The running connection; dropping it ends it.
pub struct Vnc {
    inputs: mpsc::UnboundedSender<ScreenInput>,
}

impl Vnc {
    pub fn input(&self, input: ScreenInput) {
        let _ = self.inputs.send(input);
    }
}

/// Connects to Screen Sharing on a thread of its own, and calls `ended` once it stops.
pub fn start(
    feed: Arc<Feed>,
    user: String,
    password: String,
    ended: impl FnOnce(Ended) + Send + 'static,
) -> anyhow::Result<Vnc> {
    let (inputs, received) = mpsc::unbounded_channel();
    std::thread::Builder::new().name("screen-vnc".into()).spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let outcome = match runtime {
            Ok(runtime) => runtime.block_on(run(&feed, user, password, received)),
            Err(error) => Ended::Failed(format!("Screen Sharing couldn't be reached: {error}")),
        };
        ended(outcome);
    })?;
    Ok(Vnc { inputs })
}

async fn run(feed: &Feed, user: String, password: String, mut received: mpsc::UnboundedReceiver<ScreenInput>) -> Ended {
    let client = match tokio::time::timeout(CONNECTED_WITHIN, connect(user, password)).await {
        Ok(Ok(client)) => client,
        Ok(Err(ended)) => return ended,
        Err(_) => return Ended::Failed("Screen Sharing didn't answer.".into()),
    };
    let mut screen = Framebuffer::default();
    let mut pointer = Pointer::default();
    let mut refresh = tokio::time::interval(REFRESHED_EVERY);
    let ended = loop {
        tokio::select! {
            event = client.recv_event() => match event {
                Ok(VncEvent::Error(message)) => break failed(&message),
                Ok(event) => screen.apply(event),
                Err(error) => break failed(&error),
            },
            input = received.recv() => {
                let Some(input) = input else { break Ended::Stopped };
                if let Err(error) = send(&client, pointer.events(input, &screen)).await {
                    break failed(&error);
                }
            }
            _ = refresh.tick() => {
                if feed.is_closed() {
                    break Ended::Stopped;
                }
                if let Some(picture) = screen.picture() {
                    feed.push(picture);
                }
                let _ = client.input(X11Event::Refresh).await;
            }
        }
    };
    let _ = client.close().await;
    ended
}

async fn send(client: &VncClient, events: Vec<X11Event>) -> Result<(), VncError> {
    for event in events {
        let key = matches!(event, X11Event::KeyEvent(_));
        client.input(event).await?;
        if key {
            tokio::time::sleep(KEY_PACE).await;
        }
    }
    Ok(())
}

async fn connect(user: String, password: String) -> Result<VncClient, Ended> {
    let tcp = match TcpStream::connect(ADDRESS).await {
        Ok(tcp) => tcp,
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
            return Err(Ended::Failed(SHARING_OFF.into()));
        }
        Err(error) => return Err(failed(&error)),
    };
    let connector = VncConnector::<_, Ready<Result<String, VncError>>>::new(tcp)
        .set_ard_credentials(user, password)
        .add_encoding(VncEncoding::Zrle)
        .add_encoding(VncEncoding::CopyRect)
        .add_encoding(VncEncoding::Raw)
        .allow_shared(true)
        .set_pixel_format(PixelFormat::bgra());
    let started = match connector.build() {
        Ok(state) => state.try_start().await,
        Err(error) => Err(error),
    };
    match started.and_then(|state| state.finish()) {
        Ok(client) => Ok(client),
        Err(VncError::ArdAuthFailed(_) | VncError::WrongPassword) => Err(Ended::Refused),
        Err(error) => Err(failed(&error)),
    }
}

fn failed(error: &dyn std::fmt::Display) -> Ended {
    Ended::Failed(format!("Screen Sharing's picture couldn't be shown: {error}"))
}

/// The picture Screen Sharing sent, put together from its rectangles.
#[derive(Default)]
struct Framebuffer {
    width: usize,
    height: usize,
    data: Vec<u8>,
    changed: bool,
}

impl Framebuffer {
    fn apply(&mut self, event: VncEvent) {
        match event {
            VncEvent::SetResolution(screen) => {
                (self.width, self.height) = (usize::from(screen.width), usize::from(screen.height));
                self.data = vec![0; self.width * self.height * 4];
            }
            VncEvent::RawImage(rect, pixels) => self.draw(rect, &pixels),
            VncEvent::Copy(to, from) => {
                let pixels = self.read(from);
                self.draw(Rect { width: from.width, height: from.height, ..to }, &pixels);
            }
            _ => return,
        }
        self.changed = true;
    }

    fn draw(&mut self, rect: Rect, pixels: &[u8]) {
        let (x, y) = (usize::from(rect.x), usize::from(rect.y));
        let width = usize::from(rect.width).min(self.width.saturating_sub(x));
        let rows = usize::from(rect.height).min(self.height.saturating_sub(y));
        if width == 0 {
            return;
        }
        for (row, line) in pixels.chunks_exact(usize::from(rect.width) * 4).take(rows).enumerate() {
            let at = ((y + row) * self.width + x) * 4;
            self.data[at..at + width * 4].copy_from_slice(&line[..width * 4]);
        }
    }

    fn read(&self, rect: Rect) -> Vec<u8> {
        let (x, y) = (usize::from(rect.x), usize::from(rect.y));
        let width = usize::from(rect.width).min(self.width.saturating_sub(x));
        let rows = usize::from(rect.height).min(self.height.saturating_sub(y));
        let mut pixels = vec![0; usize::from(rect.width) * usize::from(rect.height) * 4];
        for row in 0..rows {
            let at = ((y + row) * self.width + x) * 4;
            let to = row * usize::from(rect.width) * 4;
            pixels[to..to + width * 4].copy_from_slice(&self.data[at..at + width * 4]);
        }
        pixels
    }

    /// The picture, when it changed since the last.
    fn picture(&mut self) -> Option<Raw> {
        if !self.changed || self.width == 0 || self.height == 0 {
            return None;
        }
        self.changed = false;
        let (width, height) = (self.width as u32, self.height as u32);
        Some(Raw::Pixels { width, height, stride: self.width * 4, data: self.data.clone() })
    }
}

/// The pointer as Screen Sharing last heard of it.
#[derive(Default)]
struct Pointer {
    at: (u16, u16),
    buttons: u8,
    scrolled: (f64, f64),
}

impl Pointer {
    fn events(&mut self, input: ScreenInput, screen: &Framebuffer) -> Vec<X11Event> {
        if screen.width == 0 {
            return Vec::new();
        }
        let pixel = |x: f64, y: f64| {
            let across =
                |fraction: f64, side: usize| (fraction.clamp(0.0, 1.0) * side.saturating_sub(1) as f64).round();
            (across(x, screen.width) as u16, across(y, screen.height) as u16)
        };
        match input {
            ScreenInput::Pointer { x, y, buttons } => {
                (self.at, self.buttons) = (pixel(x, y), buttons & 7);
                vec![self.pointer(self.buttons)]
            }
            ScreenInput::Scroll { x, y, dx, dy } => {
                self.at = pixel(x, y);
                self.scrolled = (self.scrolled.0 + dx, self.scrolled.1 + dy);
                let (steps_x, steps_y) =
                    ((self.scrolled.0 / SCROLL_STEP).trunc(), (self.scrolled.1 / SCROLL_STEP).trunc());
                self.scrolled = (self.scrolled.0 - steps_x * SCROLL_STEP, self.scrolled.1 - steps_y * SCROLL_STEP);
                let turns = [(-steps_y, WHEEL[0]), (steps_y, WHEEL[1]), (-steps_x, WHEEL[2]), (steps_x, WHEEL[3])];
                let mut events = vec![self.pointer(self.buttons)];
                for (count, wheel) in turns.into_iter().filter(|(count, _)| *count > 0.0) {
                    for _ in 0..count as usize {
                        events.push(self.pointer(self.buttons | wheel));
                        events.push(self.pointer(self.buttons));
                    }
                }
                events
            }
            ScreenInput::Key { code, down } => {
                keys::keysym(&code).map(|keysym| X11Event::KeyEvent((keysym, down).into())).into_iter().collect()
            }
            ScreenInput::Text { text } => text
                .chars()
                .flat_map(|character| {
                    [true, false].map(|down| X11Event::KeyEvent((keys::char_keysym(character), down).into()))
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn pointer(&self, buttons: u8) -> X11Event {
        X11Event::PointerEvent((self.at.0, self.at.1, buttons).into())
    }
}
