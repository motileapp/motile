//! HTTP/1.1 on the agents' loopback connections to the gateway: a request read whole from what came,
//! and a response written a chunk at a time, so that the server always knows how far it went.

use anyhow::{Context, bail};
use axum::http::StatusCode;

pub const MAX_HEAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 128;

pub struct Request {
    pub method: String,
    pub target: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub keep_alive: bool,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(header, _)| header == name).map(|(_, value)| value.as_str())
    }

    /// The path without its query.
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("/")
    }
}

/// The request at the start of `read` and how many bytes it took, once it has all come.
pub fn take_request(read: &[u8], max_body: usize) -> anyhow::Result<Option<(Request, usize)>> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut parsed = httparse::Request::new(&mut headers);
    let head = match parsed.parse(read).context("The request isn't HTTP.")? {
        httparse::Status::Complete(length) => length,
        httparse::Status::Partial if read.len() > MAX_HEAD => bail!("The request's head is too long."),
        httparse::Status::Partial => return Ok(None),
    };
    let headers: Vec<(String, String)> = parsed
        .headers
        .iter()
        .map(|header| (header.name.to_ascii_lowercase(), String::from_utf8_lossy(header.value).into_owned()))
        .collect();
    let says = |name: &str, token: &str| {
        headers.iter().any(|(header, value)| header == name && value.to_ascii_lowercase().contains(token))
    };
    // An HTTP/1.0 client is answered with a body that goes until the connection closes.
    let keep_alive = parsed.version == Some(1) && !says("connection", "close");
    let codings = headers.iter().filter(|(header, _)| header == "transfer-encoding");
    let chunked = match codings.map(|(_, value)| value.trim().to_ascii_lowercase()).collect::<Vec<_>>()[..] {
        [] => false,
        [ref coding] if coding == "chunked" => true,
        _ => bail!("The request's transfer coding isn't one this takes."),
    };
    if chunked && headers.iter().any(|(header, _)| header == "content-length") {
        bail!("The request has a length and chunks.");
    }
    let rest = &read[head..];
    let body = if chunked {
        dechunk(rest, max_body)?.map(|(body, used)| (body, head + used))
    } else {
        let mut lengths =
            headers.iter().filter(|(header, _)| header == "content-length").map(|(_, value)| value.trim());
        let length = lengths.next().unwrap_or("0");
        if lengths.any(|other| other != length) {
            bail!("The request has two lengths.");
        }
        let length: usize = length.parse().context("A length isn't one.")?;
        if length > max_body {
            bail!("The request is too large.");
        }
        (rest.len() >= length).then(|| (rest[..length].to_vec(), head + length))
    };
    let Some((body, used)) = body else { return Ok(None) };
    let request = Request {
        method: parsed.method.unwrap_or("GET").to_string(),
        target: parsed.path.unwrap_or("/").to_string(),
        headers,
        keep_alive,
        body,
    };
    Ok(Some((request, used)))
}

/// Whether the agent waits for `100 Continue` before it sends the body of the request in `read`.
pub fn expects_continue(read: &[u8]) -> bool {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut parsed = httparse::Request::new(&mut headers);
    if !matches!(parsed.parse(read), Ok(httparse::Status::Complete(_))) {
        return false;
    }
    parsed
        .headers
        .iter()
        .any(|header| header.name.eq_ignore_ascii_case("expect") && header.value.eq_ignore_ascii_case(b"100-continue"))
}

/// A chunked body, once it has all come, and how many bytes it took. Its chunks are only copied
/// once it has.
fn dechunk(read: &[u8], max_body: usize) -> anyhow::Result<Option<(Vec<u8>, usize)>> {
    let mut chunks = Vec::new();
    let mut length = 0;
    let mut at = 0;
    loop {
        let Some(line_end) = find_line(&read[at..]) else { return Ok(None) };
        let line = std::str::from_utf8(&read[at..at + line_end]).context("A chunk's size isn't text.")?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or_default().trim(), 16)
            .context("A chunk's size isn't one.")?;
        at += line_end + 2;
        if size == 0 {
            // Trailers, up to an empty line.
            loop {
                let Some(line_end) = find_line(&read[at..]) else { return Ok(None) };
                at += line_end + 2;
                if line_end == 0 {
                    let body = chunks.into_iter().flat_map(|(start, size)| &read[start..start + size]).copied();
                    return Ok(Some((body.collect(), at)));
                }
            }
        }
        if size > max_body - length {
            bail!("The request is too large.");
        }
        if read.len() < at + size + 2 {
            return Ok(None);
        }
        if &read[at + size..at + size + 2] != b"\r\n" {
            bail!("A chunk doesn't end where its size says.");
        }
        chunks.push((at, size));
        length += size;
        at += size + 2;
    }
}

fn find_line(read: &[u8]) -> Option<usize> {
    read.windows(2).position(|pair| pair == b"\r\n")
}

/// How a response's body goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Framing {
    Chunked,
    /// Until the connection closes.
    UntilClose,
    /// None at all, as for a 204.
    Empty,
}

impl Framing {
    /// How the body of a response with `status` goes, to a request for its head only when `bodiless`.
    pub fn of(status: u16, keep_alive: bool, bodiless: bool) -> Self {
        match status {
            _ if bodiless => Framing::Empty,
            100..=199 | 204 | 304 => Framing::Empty,
            _ if keep_alive => Framing::Chunked,
            _ => Framing::UntilClose,
        }
    }

    /// What `bytes` of the body are written as.
    pub fn encode(self, bytes: &[u8], out: &mut Vec<u8>) {
        match self {
            Framing::Chunked if !bytes.is_empty() => {
                out.extend_from_slice(format!("{:x}\r\n", bytes.len()).as_bytes());
                out.extend_from_slice(bytes);
                out.extend_from_slice(b"\r\n");
            }
            Framing::UntilClose => out.extend_from_slice(bytes),
            _ => {}
        }
    }

    /// What ends the body.
    pub fn end(self, out: &mut Vec<u8>) {
        if self == Framing::Chunked {
            out.extend_from_slice(b"0\r\n\r\n");
        }
    }
}

fn status_line(status: u16) -> String {
    let reason = StatusCode::from_u16(status).ok().and_then(|status| status.canonical_reason()).unwrap_or("Status");
    format!("HTTP/1.1 {status} {reason}\r\n")
}

/// A response's head, for a body that goes as `framing`.
pub fn head(status: u16, headers: &[(String, String)], framing: Framing, keep_alive: bool, out: &mut Vec<u8>) {
    out.extend_from_slice(status_line(status).as_bytes());
    for (name, value) in headers {
        if value.contains(['\r', '\n']) || name.contains(['\r', '\n', ':']) {
            continue;
        }
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    if framing == Framing::Chunked {
        out.extend_from_slice(b"transfer-encoding: chunked\r\n");
    }
    if !keep_alive {
        out.extend_from_slice(b"connection: close\r\n");
    }
    out.extend_from_slice(b"\r\n");
}

/// A whole response with `body`.
pub fn whole(status: u16, headers: &[(String, String)], body: &[u8], keep_alive: bool) -> Vec<u8> {
    let mut out = status_line(status).into_bytes();
    for (name, value) in headers {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(format!("content-length: {}\r\n", body.len()).as_bytes());
    if !keep_alive {
        out.extend_from_slice(b"connection: close\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_taken_once_its_body_has_come_whole_by_length_or_in_chunks() {
        let sent = b"POST /claude/v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhel";
        assert!(take_request(sent, 100).unwrap().is_none());
        let mut whole_request = sent.to_vec();
        whole_request.extend_from_slice(b"loGET");
        let (request, used) = take_request(&whole_request, 100).unwrap().unwrap();
        assert_eq!(
            (request.method.as_str(), request.path(), request.body.as_slice()),
            ("POST", "/claude/v1/messages", &b"hello"[..])
        );
        assert_eq!(&whole_request[used..], b"GET");
        assert!(request.keep_alive);
        assert_eq!(request.header("host"), Some("x"));

        let chunked = b"POST /mcp/x HTTP/1.1\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n3\r\nhel\r\n2\r\nlo\r\n0\r\n\r\n";
        assert!(take_request(&chunked[..chunked.len() - 2], 100).unwrap().is_none());
        let (request, used) = take_request(chunked, 100).unwrap().unwrap();
        assert_eq!((request.body.as_slice(), used, request.keep_alive), (&b"hello"[..], chunked.len(), false));
        assert!(take_request(chunked, 4).is_err());
        let huge = b"POST /mcp/x HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n3\r\nhel\r\nffffffffffffffff\r\n";
        assert!(take_request(huge, 100).is_err());
        let both = b"POST /mcp/x HTTP/1.1\r\ntransfer-encoding: chunked\r\ncontent-length: 5\r\n\r\n";
        assert!(take_request(both, 100).is_err());
        let zipped = b"POST /mcp/x HTTP/1.1\r\ntransfer-encoding: gzip, chunked\r\n\r\n";
        assert!(take_request(zipped, 100).is_err());
        let two = b"POST /mcp/x HTTP/1.1\r\ncontent-length: 5\r\ncontent-length: 6\r\n\r\nhello!";
        assert!(take_request(two, 100).is_err());
        let off = b"POST /mcp/x HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n3\r\nhelXX0\r\n\r\n";
        assert!(take_request(off, 100).is_err());
    }

    #[test]
    fn an_old_client_gets_its_connection_closed_and_one_that_asks_to_continue_is_told_to() {
        let old = b"GET /claude/x HTTP/1.0\r\nconnection: keep-alive\r\n\r\n";
        assert!(!take_request(old, 100).unwrap().unwrap().0.keep_alive);
        let twice = b"GET /claude/x HTTP/1.1\r\nconnection: keep-alive\r\nconnection: close\r\n\r\n";
        assert!(!take_request(twice, 100).unwrap().unwrap().0.keep_alive);
        let waits = b"POST /claude/x HTTP/1.1\r\nexpect: 100-continue\r\ncontent-length: 5\r\n\r\n";
        assert!(take_request(waits, 100).unwrap().is_none());
        assert!(expects_continue(waits));
        assert!(!expects_continue(&waits[..20]));
    }

    #[test]
    fn a_body_goes_in_chunks_on_a_kept_connection_and_as_it_is_on_one_that_closes() {
        let mut out = Vec::new();
        Framing::of(200, true, false).encode(b"hello", &mut out);
        Framing::of(200, true, false).encode(b"", &mut out);
        Framing::of(200, true, false).end(&mut out);
        assert_eq!(out, b"5\r\nhello\r\n0\r\n\r\n");
        let mut out = Vec::new();
        Framing::of(200, false, false).encode(b"hello", &mut out);
        Framing::of(200, false, false).end(&mut out);
        assert_eq!(out, b"hello");
        assert_eq!(Framing::of(204, true, false), Framing::Empty);
        assert_eq!(Framing::of(200, true, true), Framing::Empty);
    }
}
