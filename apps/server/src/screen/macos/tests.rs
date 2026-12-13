//! The Mac's real screen. These need the Mac unlocked with Screen Recording and Accessibility
//! granted, so they only run when asked: `cargo test -p motile-server --lib macos -- --ignored`.
//! They write what they saw to `/tmp/motile-screen-mac`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use motile_protocol::screen::{Packet, ScreenInput, ScreenUpdate};
use objc2_core_graphics::{CGDisplayBounds, CGMainDisplayID, CGWarpMouseCursorPosition};
use tokio::sync::mpsc;

use super::super::{Feed, Next, encode, encode_loop};
use super::input::{Input, pointer_location};
use super::*;

const WATCHED_FOR: Duration = Duration::from_secs(3);
/// Starting ScreenCaptureKit takes a moment in a debug build.
const FIRST_FRAME_WITHIN: Duration = Duration::from_secs(10);

fn folder() -> PathBuf {
    let folder = PathBuf::from("/tmp/motile-screen-mac");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

struct Watched {
    updates: Vec<ScreenUpdate>,
    frames: Vec<(Duration, motile_protocol::screen::Frame)>,
}

/// Encodes what the backend captures for `duration` from its first frame, as the session does, and
/// calls `during` with how far along it is.
fn watch_for(feed: &Arc<Feed>, duration: Duration, mut during: impl FnMut(f64)) -> Watched {
    let (packets, mut sent) = mpsc::channel(1);
    let encoding = {
        let feed = feed.clone();
        std::thread::spawn(move || encode_loop(&feed, &packets))
    };
    let started = Instant::now();
    let mut first_frame: Option<Instant> = None;
    let mut watched = Watched { updates: Vec::new(), frames: Vec::new() };
    while started.elapsed() < FIRST_FRAME_WITHIN + duration {
        if let Some(first) = first_frame {
            let progress = first.elapsed().as_secs_f64() / duration.as_secs_f64();
            if progress >= 1.0 {
                break;
            }
            during(progress);
        }
        match sent.try_recv() {
            Ok(Packet::Update(ScreenUpdate::Pointer { .. })) => {}
            Ok(Packet::Update(update)) => watched.updates.push(update),
            Ok(Packet::Frame(frame)) => {
                first_frame.get_or_insert_with(Instant::now);
                watched.frames.push((started.elapsed(), frame));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    feed.close();
    while let Some(packet) = sent.blocking_recv() {
        if let Packet::Frame(frame) = packet {
            watched.frames.push((started.elapsed(), frame));
        }
    }
    encoding.join().unwrap();
    watched
}

/// Writes the frames as an H.264 stream, decodes its first picture to a PNG with ffmpeg, and
/// returns what ffprobe says of the stream.
fn save(watched: &Watched, name: &str) -> String {
    let stream = folder().join(format!("{name}.h264"));
    let data: Vec<u8> = watched.frames.iter().flat_map(|(_, frame)| frame.data.clone()).collect();
    std::fs::write(&stream, data).unwrap();
    let png = folder().join(format!("{name}.png"));
    let decoded = std::process::Command::new("/opt/homebrew/bin/ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&stream)
        .args(["-frames:v", "1"])
        .arg(&png)
        .status()
        .unwrap();
    assert!(decoded.success(), "ffmpeg decodes the stream");
    probe(&stream)
}

fn probe(stream: &Path) -> String {
    let output = std::process::Command::new("/opt/homebrew/bin/ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-show_entries",
            "stream=profile,width,height,nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(stream)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn report(watched: &Watched, name: &str) {
    let sizes: Vec<usize> = watched.frames.iter().map(|(_, frame)| frame.data.len()).collect();
    let span = match (watched.frames.first(), watched.frames.last()) {
        (Some((first, _)), Some((last, _))) => (*last - *first).as_secs_f64().max(0.001),
        _ => 1.0,
    };
    let keyframes = watched.frames.iter().filter(|(_, frame)| frame.keyframe).count();
    println!(
        "{name}: {} frames in {span:.2} s ({:.1} a second), {keyframes} keyframes, first {} bytes, median {} bytes, largest {} bytes, updates {:?}",
        sizes.len(),
        sizes.len() as f64 / span,
        sizes.first().copied().unwrap_or(0),
        median(&sizes),
        sizes.iter().max().copied().unwrap_or(0),
        watched.updates,
    );
}

fn median(sizes: &[usize]) -> usize {
    let mut sorted = sizes.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied().unwrap_or(0)
}

fn assert_starts_with_a_keyframe(watched: &Watched) {
    let Some((_, first)) = watched.frames.first() else { panic!("no frame came") };
    assert!(first.keyframe);
    let kinds: Vec<u8> = encode::nal_types(&first.data).collect();
    assert!(kinds.contains(&7) && kinds.contains(&8) && kinds.contains(&5), "SPS, PPS and an IDR slice: {kinds:?}");
    assert!(watched.frames.len() > 3, "several frames came");
}

/// Moves the pointer in a small circle around where it was, which the capture sees, and puts it
/// back.
fn circling(started_at: objc2_core_foundation::CGPoint) -> impl FnMut(f64) {
    let mut last = Instant::now();
    move |progress| {
        if last.elapsed() < Duration::from_millis(8) {
            return;
        }
        last = Instant::now();
        let angle = progress * std::f64::consts::TAU * 3.0;
        let at = objc2_core_foundation::CGPoint {
            x: started_at.x + 40.0 * angle.cos(),
            y: started_at.y + 40.0 * angle.sin(),
        };
        CGWarpMouseCursorPosition(at);
    }
}

#[test]
#[ignore = "captures the real screen"]
fn the_screen_is_captured_and_encoded_with_video_toolbox() {
    let feed = Feed::new(4096, 4096);
    let backend = start(feed.clone()).unwrap();
    let was = pointer_location();
    let watched = watch_for(&feed, WATCHED_FOR, circling(was));
    CGWarpMouseCursorPosition(was);
    drop(backend);
    report(&watched, "screen");
    let picture = watched.updates.first().cloned();
    let bounds = CGDisplayBounds(CGMainDisplayID());
    println!("display {}x{} points, picture {picture:?}", bounds.size.width, bounds.size.height);
    assert!(matches!(picture, Some(ScreenUpdate::Picture { locked: false, .. })));
    assert_starts_with_a_keyframe(&watched);
    println!("ffprobe: {}", save(&watched, "screen"));

    let feed = Feed::new(1280, 1280);
    let backend = start(feed.clone()).unwrap();
    let watched = watch_for(&feed, Duration::from_secs(2), circling(was));
    CGWarpMouseCursorPosition(was);
    drop(backend);
    report(&watched, "screen-small");
    assert_starts_with_a_keyframe(&watched);
    println!("ffprobe: {}", save(&watched, "screen-small"));
}

#[test]
#[ignore = "moves the real pointer"]
fn the_pointer_goes_where_the_client_points() {
    let was = pointer_location();
    let bounds = CGDisplayBounds(CGMainDisplayID());
    let mut input = Input::default();
    input.pointer(0.25, 0.5, 0);
    std::thread::sleep(Duration::from_millis(100));
    let moved = pointer_location();
    CGWarpMouseCursorPosition(was);
    let expected =
        (bounds.origin.x + 0.25 * (bounds.size.width - 1.0), bounds.origin.y + 0.5 * (bounds.size.height - 1.0));
    println!("asked for {expected:?}, the pointer went to ({}, {})", moved.x, moved.y);
    assert!((moved.x - expected.0).abs() < 1.0 && (moved.y - expected.1).abs() < 1.0);
}

/// Waits for what the feed gives next that `wanted` takes, for at most `within`.
fn next_where(feed: &Arc<Feed>, within: Duration, mut wanted: impl FnMut(&Next) -> bool) -> Option<Next> {
    let started = Instant::now();
    while started.elapsed() < within {
        let next = feed.next();
        if wanted(&next) {
            return Some(next);
        }
    }
    None
}

#[test]
#[ignore = "waits for the Mac to be locked, then types its password on the lock screen"]
fn a_locked_mac_shows_its_lock_screen_and_unlocks_with_the_password_typed_on_it() {
    let password = std::fs::read_to_string(folder().join(".password")).unwrap();
    let feed = Feed::new(1280, 1280);
    let mut backend = start(feed.clone()).unwrap();
    let unlocked = |next: &Next| matches!(next, Next::Picture { locked: false, .. });
    if !screen_is_locked() {
        assert!(next_where(&feed, Duration::from_secs(10), unlocked).is_some(), "the unlocked screen shows first");
        println!("lock the Mac now");
    }
    let locked = |next: &Next| matches!(next, Next::Picture { locked: true, .. });
    assert!(next_where(&feed, Duration::from_secs(60), locked).is_some(), "the lock screen shows");
    std::thread::sleep(Duration::from_secs(2));
    let typed = [
        ScreenInput::Key { code: "MetaLeft".into(), down: true },
        ScreenInput::Key { code: "KeyA".into(), down: true },
        ScreenInput::Key { code: "KeyA".into(), down: false },
        ScreenInput::Key { code: "MetaLeft".into(), down: false },
        ScreenInput::Key { code: "Backspace".into(), down: true },
        ScreenInput::Key { code: "Backspace".into(), down: false },
        ScreenInput::Text { text: password.trim_end_matches('\n').into() },
        ScreenInput::Key { code: "Enter".into(), down: true },
        ScreenInput::Key { code: "Enter".into(), down: false },
    ];
    for input in typed {
        backend.input(input);
    }
    let back = next_where(&feed, Duration::from_secs(20), unlocked);
    assert!(back.is_some(), "the password typed on the lock screen unlocks the Mac and its capture comes back");
    println!("unlocked");
    drop(backend);
}
