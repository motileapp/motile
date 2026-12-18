//! The links canvas of Settings > Servers: the account's servers as cards and the links between
//! them as arcs. A client passes its input in and paints the scene of every answer; the core does
//! the geometry, the hit testing, the gestures, the springs and the history, so that every client
//! behaves alike. JSON in, JSON out, on any thread, never through the core's loop.

mod arrange;
mod canvas;
mod draw;
mod frame;
mod geometry;
mod logos;
mod route;
mod router;
mod spring;
#[cfg(test)]
mod tests;
mod text;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kurbo::{Point, Vec2};
use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::ServerMap;
use serde::Deserialize;
use serde_json::json;

use crate::server_groups::ServerGroup;

pub use canvas::{Activity, Button, Canvas, Insets, Modifiers, Phase, Server};
pub use frame::{Command, Direction, Frame, Tool};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
enum Appearance {
    #[default]
    Light,
    Dark,
}

/// What every op may carry: `time`, the client's clock in seconds, which drives the animations, and
/// `now`, seconds since 1970, which "Offline for 2 h" is counted from. The core's own clocks stand
/// in for either when it is left out.
#[derive(Deserialize, Default)]
struct Clock {
    #[serde(default)]
    time: Option<f64>,
    #[serde(default)]
    now: Option<f64>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Ask {
    Open {
        width: f64,
        height: f64,
        #[serde(default = "one")]
        scale: f64,
        #[serde(default)]
        appearance: Appearance,
        #[serde(default)]
        touch: bool,
        #[serde(default)]
        insets: Insets,
        #[serde(default)]
        servers: Vec<Server>,
        #[serde(default)]
        links: Vec<ServerLink>,
        #[serde(default)]
        groups: Vec<ServerGroup>,
        #[serde(default)]
        map: Option<ServerMap>,
        #[serde(default)]
        activity: Vec<Activity>,
        /// The dots along the lines stand still.
        #[serde(default)]
        reduce_motion: bool,
    },
    Update {
        id: u64,
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        height: Option<f64>,
        #[serde(default)]
        scale: Option<f64>,
        #[serde(default)]
        appearance: Option<Appearance>,
        #[serde(default)]
        touch: Option<bool>,
        #[serde(default)]
        insets: Option<Insets>,
        #[serde(default)]
        servers: Option<Vec<Server>>,
        #[serde(default)]
        links: Option<Vec<ServerLink>>,
        #[serde(default)]
        groups: Option<Vec<ServerGroup>>,
        #[serde(default)]
        map: Option<ServerMap>,
        #[serde(default)]
        activity: Option<Vec<Activity>>,
        #[serde(default)]
        reduce_motion: Option<bool>,
    },
    Pointer {
        id: u64,
        phase: Phase,
        x: f64,
        y: f64,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        modifiers: Modifiers,
        #[serde(default)]
        touch: bool,
    },
    Scroll {
        id: u64,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        #[serde(default)]
        modifiers: Modifiers,
        /// It zooms without ⌘ or Ctrl, as a mouse's wheel does over the canvas that fills the window.
        #[serde(default)]
        zoom: bool,
    },
    Pinch {
        id: u64,
        x: f64,
        y: f64,
        scale: f64,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    Key {
        id: u64,
        key: String,
        #[serde(default)]
        modifiers: Modifiers,
        #[serde(default = "yes")]
        down: bool,
    },
    Command {
        id: u64,
        command: Command,
    },
    Tick {
        id: u64,
    },
    /// The canvas came on screen again, which a client that keeps it between visits says.
    Shown {
        id: u64,
    },
    Close {
        id: u64,
    },
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

fn sessions() -> &'static Mutex<HashMap<u64, Canvas>> {
    static SESSIONS: OnceLock<Mutex<HashMap<u64, Canvas>>> = OnceLock::new();
    SESSIONS.get_or_init(Mutex::default)
}

/// Seconds since the core first answered.
fn monotonic() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs_f64()).unwrap_or_default()
}

/// Answers a client's canvas: every answer but `close`'s is a [`Frame`].
pub fn server_map_json(input: &str) -> String {
    let ask: Ask = match serde_json::from_str(input) {
        Ok(ask) => ask,
        Err(error) => return json!({ "error": error.to_string() }).to_string(),
    };
    let clock: Clock = serde_json::from_str(input).unwrap_or_default();
    let time = clock.time.unwrap_or_else(monotonic);
    let now = clock.now.unwrap_or_else(wall);
    match answer(ask, time, now) {
        Ok(Some(frame)) => serde_json::to_string(&frame).unwrap_or_default(),
        Ok(None) => "{}".to_owned(),
        Err(error) => json!({ "error": error }).to_string(),
    }
}

fn answer(ask: Ask, time: f64, now: f64) -> Result<Option<Frame>, &'static str> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut sessions = sessions().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = match &ask {
        Ask::Open { .. } => NEXT.fetch_add(1, Ordering::Relaxed),
        Ask::Update { id, .. }
        | Ask::Pointer { id, .. }
        | Ask::Scroll { id, .. }
        | Ask::Pinch { id, .. }
        | Ask::Key { id, .. }
        | Ask::Command { id, .. }
        | Ask::Tick { id }
        | Ask::Shown { id }
        | Ask::Close { id } => *id,
    };
    if let Ask::Open {
        width,
        height,
        scale,
        appearance,
        touch,
        insets,
        servers,
        links,
        groups,
        map,
        activity,
        reduce_motion,
    } = ask
    {
        let open = canvas::Open {
            size: Vec2::new(width, height),
            scale,
            dark: appearance == Appearance::Dark,
            touch,
            insets,
            servers,
            links,
            groups,
            map,
            activity,
            reduce_motion,
            time,
            now,
        };
        let canvas = sessions.entry(id).or_insert_with(|| Canvas::new(open));
        return Ok(Some(canvas.frame(id)));
    }
    if let Ask::Close { id } = ask {
        sessions.remove(&id);
        return Ok(None);
    }
    let canvas = sessions.get_mut(&id).ok_or("The canvas is closed.")?;
    canvas.now = now;
    canvas.advance(time);
    match ask {
        Ask::Update {
            width,
            height,
            scale,
            appearance,
            touch,
            insets,
            servers,
            links,
            groups,
            map,
            activity,
            reduce_motion,
            ..
        } => {
            let size = match (width, height) {
                (None, None) => None,
                (width, height) => Some(Vec2::new(width.unwrap_or(canvas.size.x), height.unwrap_or(canvas.size.y))),
            };
            let dark = appearance.map(|appearance| appearance == Appearance::Dark);
            canvas.update(size, scale, dark, touch, insets, servers, links, groups, map, activity, reduce_motion);
        }
        Ask::Pointer { phase, x, y, button, modifiers, touch, .. } => {
            canvas.pointer(phase, Point::new(x, y), button, modifiers, touch)
        }
        Ask::Scroll { x, y, dx, dy, modifiers, zoom, .. } => {
            canvas.scroll(Point::new(x, y), Vec2::new(dx, dy), modifiers, zoom)
        }
        Ask::Pinch { x, y, scale, dx, dy, .. } => canvas.pinch(Point::new(x, y), scale, Vec2::new(dx, dy)),
        Ask::Key { key, modifiers, down, .. } => canvas.key(&key.to_lowercase(), modifiers, down),
        Ask::Command { command, .. } => canvas.command(command),
        Ask::Shown { .. } => canvas.shown(),
        Ask::Tick { .. } | Ask::Open { .. } | Ask::Close { .. } => {}
    }
    Ok(Some(canvas.frame(id)))
}
