//! The stand-in screen: a moving picture in which a dot follows the pointer, turns red while a button
//! is down and leaves a mark for each key, for the tests and the dev apps. It writes each input to
//! `input.jsonl` and shows a lock screen while `locked` exists, until a password without "wrong" in
//! it is typed on it, then Return, as on the Mac. While `empty` exists it is the agents' own screen
//! with nothing open: the wallpaper, and the client told so. While `dialog` exists a dialog shows,
//! which a click on its buttons closes. `clipboard` holds what is copied on it: a client's copy
//! writes it, and a change made to it otherwise is sent to the client.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use motile_protocol::screen::ScreenInput;

use super::{Backend, Feed, Raw};
use crate::dialogs::{STAND_IN_AREA, STAND_IN_DIALOG};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const EVERY: Duration = Duration::from_millis(33);
pub const LOCKED: &str = "locked";
pub const EMPTY: &str = "empty";
pub const INPUT: &str = "input.jsonl";
pub const CLIPBOARD: &str = "clipboard";

#[derive(Default)]
struct Pointer {
    x: f64,
    y: f64,
    buttons: u8,
    keys: u32,
    scrolled: f64,
    /// What was typed on the lock screen since its last Return.
    typed: String,
    /// What `clipboard` held when last read or written.
    copied: Option<String>,
}

struct Fake {
    folder: PathBuf,
    feed: Arc<Feed>,
    pointer: Arc<Mutex<Pointer>>,
}

pub fn start(folder: PathBuf, feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
    let copied = std::fs::read_to_string(folder.join(CLIPBOARD)).ok();
    let pointer = Arc::new(Mutex::new(Pointer { x: 0.5, y: 0.5, copied, ..Pointer::default() }));
    let drawn = (feed.clone(), pointer.clone(), folder.clone());
    std::thread::Builder::new()
        .name("screen-stand-in".into())
        .spawn(move || draw_loop(&drawn.0, &drawn.1, &drawn.2))?;
    Ok(Box::new(Fake { folder, feed, pointer }))
}

impl Backend for Fake {
    fn input(&mut self, input: ScreenInput) {
        if let Ok(line) = serde_json::to_string(&input) {
            let file = std::fs::OpenOptions::new().create(true).append(true).open(self.folder.join(INPUT));
            if let Ok(mut file) = file {
                let _ = writeln!(file, "{line}");
            }
        }
        let mut pointer = self.pointer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match input {
            ScreenInput::Pointer { x, y, buttons } => {
                let released = pointer.buttons != 0 && buttons == 0;
                if released && on_dialog_buttons(x, y) {
                    let _ = std::fs::remove_file(self.folder.join(STAND_IN_DIALOG));
                }
                (pointer.x, pointer.y, pointer.buttons) = (x, y, buttons);
                self.feed.set_pointer(x, y);
            }
            ScreenInput::Scroll { dy, .. } => pointer.scrolled += dy,
            ScreenInput::Key { code, down: true } => {
                pointer.keys += 1;
                let character = code.strip_prefix("Key").or(code.strip_prefix("Digit")).filter(|rest| rest.len() == 1);
                if let Some(character) = character {
                    pointer.typed.push_str(&character.to_lowercase());
                }
                if code == "Enter" && self.feed.locked() {
                    let typed = std::mem::take(&mut pointer.typed);
                    if !typed.is_empty() && !typed.contains("wrong") {
                        let _ = std::fs::remove_file(self.folder.join(LOCKED));
                    }
                }
            }
            ScreenInput::Text { text } => {
                pointer.keys += text.chars().count() as u32;
                pointer.typed.push_str(&text);
            }
            ScreenInput::Clipboard { text } if std::fs::write(self.folder.join(CLIPBOARD), &text).is_ok() => {
                pointer.copied = Some(text);
            }
            _ => {}
        }
    }
}

fn draw_loop(feed: &Feed, pointer: &Mutex<Pointer>, folder: &std::path::Path) {
    let started = Instant::now();
    let mut wallpaper = None;
    while !feed.is_closed() {
        let locked = folder.join(LOCKED).exists();
        feed.set_locked(locked);
        let empty = folder.join(EMPTY).exists();
        feed.set_empty(empty);
        if empty && wallpaper.is_none() {
            wallpaper = super::wallpaper::render(WIDTH, HEIGHT).ok();
        }
        let pointer = {
            let mut kept = pointer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let copied = std::fs::read_to_string(folder.join(CLIPBOARD)).ok();
            if copied != kept.copied {
                kept.copied.clone_from(&copied);
                if let Some(text) = copied {
                    feed.set_clipboard(text);
                }
            }
            Pointer {
                typed: String::new(),
                copied: None,
                x: kept.x,
                y: kept.y,
                buttons: kept.buttons,
                keys: kept.keys,
                scrolled: kept.scrolled,
            }
        };
        let background = wallpaper.as_deref().filter(|_| empty && !locked);
        let dialog = !locked && folder.join(STAND_IN_DIALOG).exists();
        feed.push(draw(started.elapsed().as_secs_f64(), &pointer, locked, background, dialog));
        std::thread::sleep(EVERY);
    }
}

/// The moving picture, or `background` with only the pointer's dot and the keys' marks over it.
fn draw(seconds: f64, pointer: &Pointer, locked: bool, background: Option<&[u8]>, dialog: bool) -> Raw {
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    let mut data = background.map_or_else(|| vec![0u8; width * height * 4], <[u8]>::to_vec);
    let shift = (seconds * 40.0 + pointer.scrolled) as usize;
    let bar = (seconds * 200.0) as usize % width;
    for y in (0..height).filter(|_| background.is_none()) {
        for x in 0..width {
            let at = (y * width + x) * 4;
            let (blue, green, red) =
                if locked { (60, 30, 20) } else { (((x + shift) % 256) as u8, ((y + shift / 2) % 256) as u8, 120) };
            let on_bar = !locked && x.abs_diff(bar) < 6;
            data[at..at + 4].copy_from_slice(&if on_bar { [255, 255, 255, 255] } else { [blue, green, red, 255] });
        }
    }
    if dialog {
        draw_dialog(&mut data, width, height);
    }
    let dot = if pointer.buttons != 0 { [40, 40, 230, 255] } else { [255, 255, 255, 255] };
    let (cx, cy) = ((pointer.x * width as f64) as i64, (pointer.y * height as f64) as i64);
    fill(&mut data, width, height, cx - 8, cy - 8, 16, 16, dot);
    for key in 0..pointer.keys.min(60) as i64 {
        fill(&mut data, width, height, 20 + key * 20, height as i64 - 40, 12, 12, [255, 255, 255, 255]);
    }
    Raw::Pixels { width: WIDTH, height: HEIGHT, stride: width * 4, data }
}

/// The bottom fifth of the dialog, where its buttons are.
fn on_dialog_buttons(x: f64, y: f64) -> bool {
    let area = STAND_IN_AREA;
    let inside_x = x >= area.x && x <= area.x + area.width;
    inside_x && y >= area.y + area.height * 0.8 && y <= area.y + area.height
}

/// A grey box with lines of text and, along its bottom, a field and two buttons.
fn draw_dialog(data: &mut [u8], width: usize, height: usize) {
    let area = STAND_IN_AREA;
    let (w, h) = ((area.width * width as f64) as i64, (area.height * height as f64) as i64);
    let (left, top) = ((area.x * width as f64) as i64, (area.y * height as f64) as i64);
    fill(data, width, height, left, top, w, h, [70, 62, 60, 255]);
    fill(data, width, height, left + 24, top + 24, 40, 40, [40, 170, 230, 255]);
    for line in 0..3 {
        let long = if line == 2 { w / 3 } else { w - 120 };
        fill(data, width, height, left + 80, top + 28 + line * 18, long, 8, [230, 230, 230, 255]);
    }
    fill(data, width, height, left + 80, top + h * 11 / 20, w - 104, 22, [40, 36, 35, 255]);
    let buttons_top = top + h * 82 / 100;
    let button = (w - 72) / 3;
    fill(data, width, height, left + w - 24 - button * 2 - 12, buttons_top, button, 24, [110, 104, 102, 255]);
    fill(data, width, height, left + w - 24 - button, buttons_top, button, 24, [230, 120, 10, 255]);
}

#[allow(clippy::too_many_arguments)]
fn fill(data: &mut [u8], width: usize, height: usize, left: i64, top: i64, w: i64, h: i64, color: [u8; 4]) {
    for y in top.max(0)..(top + h).min(height as i64) {
        for x in left.max(0)..(left + w).min(width as i64) {
            let at = (y as usize * width + x as usize) * 4;
            data[at..at + 4].copy_from_slice(&color);
        }
    }
}
