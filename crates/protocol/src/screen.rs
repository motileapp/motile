//! The server's screen, watched and controlled from a client. After `Request::WatchScreen` the
//! server sends `Packet`s, each a four-byte big-endian length, a kind and its body, and the client
//! sends `ScreenInput`s as `frame` messages.

use std::io;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_PACKET: u32 = 64 * 1024 * 1024;
/// The most text a `Clipboard` carries either way: more is left uncopied.
pub const MAX_CLIPBOARD: usize = 1024 * 1024;
const KIND_UPDATE: u8 = 0;
const KIND_FRAME: u8 = 1;

/// Whether a server can show its screen, and what keeps it from it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ScreenInfo {
    pub state: ScreenState,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ScreenState {
    /// `lock_screen` when the Mac's lock screen can be shown and unlocked too.
    Ready {
        #[serde(default)]
        lock_screen: bool,
    },
    /// The server's program needs these macOS permissions, which only someone at it can grant.
    NeedsPermissions {
        accessibility: bool,
        screen_recording: bool,
        /// The major version of its macOS, which names the pages they are on. 0 from a server too
        /// old to say, which can't open them either.
        #[serde(default)]
        macos: u32,
    },
    /// There is no screen it can show, and why. `no_desktop` on a Linux server without one, whose
    /// screen is the one computer use gives its agents.
    Unavailable {
        message: String,
        #[serde(default)]
        no_desktop: bool,
    },
    /// One a newer server has.
    #[serde(other)]
    Other,
}

/// What the server says of the picture, between frames.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScreenUpdate {
    /// The frames from here on are `width` by `height`, of the lock screen when `locked`. A
    /// keyframe follows.
    Picture { width: u32, height: u32, locked: bool },
    /// From servers before the lock screen was shown as it is: it showed once the Mac's user and
    /// password were sent; `refused` when the last ones were wrong.
    NeedsUnlock { refused: bool },
    /// The screen can't be shown any more.
    Error { message: String },
    /// Whether no app is open on the screen computer use gives the agents. Only that screen says.
    Empty { empty: bool },
    /// Where the server's pointer is, as fractions of the picture, sent as it moves, by anyone.
    Pointer { x: f64, y: f64 },
    /// The text copied on the server, sent when it changes while the screen is watched, other than
    /// by the client's own `Clipboard`.
    Clipboard { text: String },
    /// One a newer server sends.
    #[serde(other)]
    Other,
}

/// An H.264 access unit in Annex B form, with its SPS and PPS when it is a keyframe.
#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    /// Microseconds since the stream started.
    pub timestamp_us: u64,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Packet {
    Update(ScreenUpdate),
    Frame(Frame),
}

/// What the client does to the screen. Positions are fractions of the picture, from 0 to 1.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScreenInput {
    /// Where the pointer is and which buttons are down: 1 the left, 2 the middle, 4 the right.
    Pointer { x: f64, y: f64, buttons: u8 },
    /// Scrolls at the pointer by `dx`, `dy` points of the screen; a positive `dy` scrolls down.
    Scroll { x: f64, y: f64, dx: f64, dy: f64 },
    /// A key, named as the `code` of a web `KeyboardEvent`: "KeyA", "Enter", "ShiftLeft".
    Key { code: String, down: bool },
    /// Text typed as a whole, as a phone's keyboard does.
    Text { text: String },
    /// The picture is now shown at most this large.
    Resize { width: u32, height: u32 },
    /// The picture couldn't be decoded: a keyframe starts it again.
    Keyframe,
    /// The Mac's user and password, for the lock screen of servers that send `NeedsUnlock`. Newer
    /// ones show it as it is, and take the password typed on it.
    Unlock { user: String, password: String },
    /// The text copied on the client, to paste on the server: it becomes what the server has copied.
    Clipboard { text: String },
    /// One a newer client sends.
    #[serde(other)]
    Other,
}

pub async fn write_packet<W: AsyncWrite + Unpin>(writer: &mut W, packet: &Packet) -> io::Result<()> {
    let mut body = Vec::new();
    match packet {
        Packet::Update(update) => {
            body.push(KIND_UPDATE);
            body.extend(serde_json::to_vec(update)?);
        }
        Packet::Frame(frame) => {
            body.reserve(10 + frame.data.len());
            body.push(KIND_FRAME);
            body.extend(frame.timestamp_us.to_be_bytes());
            body.push(u8::from(frame.keyframe));
            body.extend(&frame.data);
        }
    }
    let length = u32::try_from(body.len()).ok().filter(|length| *length <= MAX_PACKET);
    let Some(length) = length else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "packet too large"));
    };
    writer.write_all(&length.to_be_bytes()).await?;
    writer.write_all(&body).await
}

/// `None` when the stream ended cleanly between packets. A packet of a kind this side doesn't know
/// is skipped.
pub async fn read_packet<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<Packet>> {
    loop {
        let mut header = [0u8; 4];
        match reader.read_exact(&mut header).await {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
        let length = u32::from_be_bytes(header);
        if length == 0 || length > MAX_PACKET {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad packet length"));
        }
        let mut body = vec![0u8; length as usize];
        reader.read_exact(&mut body).await?;
        match body[0] {
            KIND_UPDATE => return Ok(Some(Packet::Update(serde_json::from_slice(&body[1..])?))),
            KIND_FRAME if body.len() >= 10 => {
                let timestamp_us = u64::from_be_bytes(body[1..9].try_into().unwrap_or_default());
                let keyframe = body[9] != 0;
                body.drain(..10);
                return Ok(Some(Packet::Frame(Frame { timestamp_us, keyframe, data: body })));
            }
            KIND_FRAME => return Err(io::Error::new(io::ErrorKind::InvalidData, "short frame")),
            _ => continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn packets_read_back_as_written() {
        let packets = [
            Packet::Update(ScreenUpdate::Picture { width: 1280, height: 720, locked: false }),
            Packet::Frame(Frame { timestamp_us: 33_333, keyframe: true, data: vec![0, 0, 0, 1, 0x67, 1, 2] }),
            Packet::Update(ScreenUpdate::NeedsUnlock { refused: true }),
            Packet::Update(ScreenUpdate::Empty { empty: true }),
            Packet::Update(ScreenUpdate::Pointer { x: 0.25, y: 0.75 }),
            Packet::Update(ScreenUpdate::Clipboard { text: "copied\non the server".into() }),
        ];
        let mut written = Vec::new();
        for packet in &packets {
            write_packet(&mut written, packet).await.unwrap();
        }
        let mut reader = written.as_slice();
        for packet in &packets {
            assert_eq!(read_packet(&mut reader).await.unwrap().as_ref(), Some(packet));
        }
        assert_eq!(read_packet(&mut reader).await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_unknown_kind_is_skipped() {
        let mut written = vec![0, 0, 0, 2, 9, 9];
        write_packet(&mut written, &Packet::Update(ScreenUpdate::NeedsUnlock { refused: false })).await.unwrap();
        let read = read_packet(&mut written.as_slice()).await.unwrap();
        assert_eq!(read, Some(Packet::Update(ScreenUpdate::NeedsUnlock { refused: false })));
    }

    #[test]
    fn input_from_a_newer_client_is_other() {
        let input: ScreenInput = serde_json::from_str(r#"{"type":"gesture","scale":2}"#).unwrap();
        assert_eq!(input, ScreenInput::Other);
    }
}
