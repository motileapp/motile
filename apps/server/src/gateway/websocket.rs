//! WebSocket frames on Codex's loopback connection to the gateway (RFC 6455, the server's side, no
//! extensions): what came is read a whole frame at a time and what goes is written whole, so that a
//! WebSocket can be carried over an update with nothing half done.

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_MESSAGE: u64 = 64 * 1024 * 1024;

const CONTINUATION: u8 = 0x0;
pub const TEXT: u8 = 0x1;
pub const BINARY: u8 = 0x2;
pub const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xA;

/// The `sec-websocket-accept` that answers `key`.
pub fn accept(key: &str) -> String {
    let mut hash = Sha1::new();
    hash.update(key.trim().as_bytes());
    hash.update(GUID.as_bytes());
    BASE64.encode(hash.finalize())
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Close(u16, String),
}

/// What the agent sent: a message whose first frames came and the rest haven't.
#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Inbound {
    partial: Option<(u8, Vec<u8>)>,
}

impl Inbound {
    /// The next whole message or control frame in `read`, which is taken out of it.
    pub fn next(&mut self, read: &mut Vec<u8>) -> anyhow::Result<Option<Event>> {
        loop {
            let Some((fin, opcode, payload, used)) = parse(read)? else { return Ok(None) };
            read.drain(..used);
            let whole = match opcode {
                CLOSE => {
                    let code = match payload.len() >= 2 {
                        true => u16::from_be_bytes([payload[0], payload[1]]),
                        false => 1005,
                    };
                    let reason = String::from_utf8_lossy(payload.get(2..).unwrap_or_default()).into_owned();
                    return Ok(Some(Event::Close(code, reason)));
                }
                PING => return Ok(Some(Event::Ping(payload))),
                PONG => continue,
                CONTINUATION => {
                    let Some((_, kept)) = self.partial.as_mut() else { bail!("A continuation began nothing.") };
                    kept.extend_from_slice(&payload);
                    if kept.len() as u64 > MAX_MESSAGE {
                        bail!("The message is too large.");
                    }
                    if !fin {
                        continue;
                    }
                    self.partial.take().expect("a message under way")
                }
                TEXT | BINARY => {
                    if self.partial.is_some() {
                        bail!("A message began inside another.");
                    }
                    if !fin {
                        self.partial = Some((opcode, payload));
                        continue;
                    }
                    (opcode, payload)
                }
                _ => bail!("Frame {opcode} isn't one."),
            };
            return Ok(Some(match whole {
                (TEXT, bytes) => Event::Text(String::from_utf8(bytes).context("The text isn't UTF-8.")?),
                (_, bytes) => Event::Binary(bytes),
            }));
        }
    }
}

/// Whether a frame ends its message, its opcode, its payload and how many bytes it took.
type Frame = (bool, u8, Vec<u8>, usize);

/// The whole frame at the start of `read`.
fn parse(read: &[u8]) -> anyhow::Result<Option<Frame>> {
    if read.len() < 2 {
        return Ok(None);
    }
    let (first, second) = (read[0], read[1]);
    if first & 0x70 != 0 {
        bail!("The frame uses an extension.");
    }
    if second & 0x80 == 0 {
        bail!("The agent's frame isn't masked.");
    }
    let mut at = 2;
    let length = match second & 0x7f {
        126 => {
            let Some(bytes) = read.get(2..4) else { return Ok(None) };
            at = 4;
            u16::from_be_bytes([bytes[0], bytes[1]]) as u64
        }
        127 => {
            let Some(bytes) = read.get(2..10) else { return Ok(None) };
            at = 10;
            u64::from_be_bytes(bytes.try_into().expect("eight bytes"))
        }
        length => length as u64,
    };
    if length > MAX_MESSAGE {
        bail!("The frame is too large.");
    }
    let Some(mask) = read.get(at..at + 4) else { return Ok(None) };
    let mask: [u8; 4] = mask.try_into().expect("four bytes");
    at += 4;
    let end = at + length as usize;
    let Some(payload) = read.get(at..end) else { return Ok(None) };
    let payload = payload.iter().enumerate().map(|(index, byte)| byte ^ mask[index % 4]).collect();
    Ok(Some((first & 0x80 != 0, first & 0x0f, payload, end)))
}

/// A whole frame of `opcode` from the server, added to `out`.
pub fn frame(opcode: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(0x80 | opcode);
    match payload.len() {
        length @ 0..=125 => out.push(length as u8),
        length @ 126..=0xffff => {
            out.push(126);
            out.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            out.push(127);
            out.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
}

pub fn pong(payload: &[u8], out: &mut Vec<u8>) {
    frame(PONG, payload, out);
}

pub fn close(code: u16, reason: &str, out: &mut Vec<u8>) {
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(&reason.as_bytes()[..reason.floor_char_boundary(123)]);
    frame(CLOSE, &payload, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masked(first: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [1, 2, 3, 4];
        let mut out = vec![first, 0x80 | payload.len() as u8];
        out.extend_from_slice(&mask);
        out.extend(payload.iter().enumerate().map(|(index, byte)| byte ^ mask[index % 4]));
        out
    }

    #[test]
    fn the_handshake_answers_the_rfcs_example() {
        assert_eq!(accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn a_message_is_taken_only_once_its_last_frame_came_and_a_ping_between_comes_first() {
        let mut read = masked(TEXT, b"hel");
        read.extend(masked(0x80 | PING, b"p"));
        let mut rest = masked(0x80 | CONTINUATION, b"lo");
        let mut inbound = Inbound::default();
        assert_eq!(inbound.next(&mut read).unwrap(), Some(Event::Ping(b"p".to_vec())));
        assert_eq!(inbound.next(&mut read).unwrap(), None);
        // Carried over an update with its first frame taken.
        let mut carried: Inbound = serde_json::from_value(serde_json::to_value(&inbound).unwrap()).unwrap();
        read.extend(rest.drain(..3));
        assert_eq!(carried.next(&mut read).unwrap(), None);
        read.extend(rest);
        assert_eq!(carried.next(&mut read).unwrap(), Some(Event::Text("hello".into())));
        assert!(read.is_empty());
    }

    #[test]
    fn a_long_frame_says_its_length_in_two_or_eight_bytes() {
        let mut out = Vec::new();
        frame(BINARY, &[7; 300], &mut out);
        assert_eq!(&out[..4], &[0x82, 126, 1, 44]);
        assert_eq!(out.len(), 304);
    }
}
