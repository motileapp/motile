//! Messages on a stream: a four-byte big-endian length, then JSON. A length with its top bit set
//! says the JSON is compressed with zstd, which only a peer that speaks `PACKED_ALPN` is sent.

use std::io;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_FRAME: u32 = 64 * 1024 * 1024;
const PACKED: u32 = 1 << 31;
/// Smaller messages gain too little from compressing to be worth it.
const PACK_FROM: usize = 512;
const PACK_LEVEL: i32 = 3;
/// Longer messages are compressed on a blocking thread, so that the runtime goes on meanwhile.
const PACK_OFF_RUNTIME_FROM: usize = 64 * 1024;

pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(writer: &mut W, message: &T) -> io::Result<()> {
    write_frame_packed(writer, message, false).await
}

/// Writes the message, compressed when `pack` and it is long enough to gain from it.
pub async fn write_frame_packed<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    message: &T,
    pack: bool,
) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let pack = pack && body.len() >= PACK_FROM;
    write_body(writer, body, pack).await
}

/// Writes the message, compressed from `from` bytes on. One too large to go plain is refused however
/// small it packs, as its reader would refuse it.
pub async fn write_frame_packed_from<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    message: &T,
    from: usize,
) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_FRAME as usize {
        return Err(too_large());
    }
    let pack = body.len() >= from;
    write_body(writer, body, pack).await
}

fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "message too large")
}

async fn write_body<W: AsyncWrite + Unpin>(writer: &mut W, body: Vec<u8>, pack: bool) -> io::Result<()> {
    let (body, packed) = match (pack, body.len()) {
        (true, PACK_OFF_RUNTIME_FROM..) => {
            let packing = tokio::task::spawn_blocking(move || zstd::bulk::compress(&body, PACK_LEVEL));
            (packing.await.map_err(io::Error::other)??, PACKED)
        }
        (true, _) => (zstd::bulk::compress(&body, PACK_LEVEL)?, PACKED),
        (false, _) => (body, 0),
    };
    let length = u32::try_from(body.len()).ok().filter(|length| *length <= MAX_FRAME);
    let Some(length) = length else {
        return Err(too_large());
    };
    writer.write_all(&(length | packed).to_be_bytes()).await?;
    writer.write_all(&body).await
}

/// `None` when the stream ended cleanly between messages.
pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(reader: &mut R) -> io::Result<Option<T>> {
    let Some(body) = read_body(reader).await? else { return Ok(None) };
    Ok(Some(serde_json::from_slice(&body)?))
}

/// A message's JSON as it came, for a reader that wants to look into one it couldn't read.
pub async fn read_body<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let header = u32::from_be_bytes(header);
    let length = header & !PACKED;
    if length > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    let mut body = vec![0u8; length as usize];
    reader.read_exact(&mut body).await?;
    if header & PACKED == 0 {
        return Ok(Some(body));
    }
    match unpack(&body) {
        Ok(json) if json.len() <= MAX_FRAME as usize => Ok(Some(json)),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidData, "message too large")),
        Err(error) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("a message can't be unpacked: {error}"))),
    }
}

fn unpack(body: &[u8]) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut json = Vec::new();
    zstd::stream::read::Decoder::new(body)?.take(u64::from(MAX_FRAME) + 1).read_to_end(&mut json)?;
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn packed_and_plain_messages_read_back_the_same() {
        let long = serde_json::json!({"text": "all work and no play ".repeat(200)});
        let longer = serde_json::json!({"text": "all work and no play ".repeat(20_000)});
        let short = serde_json::json!({"text": "hi"});
        let mut stream = Vec::new();
        write_frame_packed(&mut stream, &long, true).await.unwrap();
        let packed_length = stream.len();
        write_frame_packed(&mut stream, &short, true).await.unwrap();
        write_frame(&mut stream, &long).await.unwrap();
        write_frame_packed(&mut stream, &longer, true).await.unwrap();
        assert!(packed_length < serde_json::to_vec(&long).unwrap().len() / 4);

        let mut reader = stream.as_slice();
        for expected in [&long, &short, &long, &longer] {
            let read: serde_json::Value = read_frame(&mut reader).await.unwrap().unwrap();
            assert_eq!(&read, expected);
        }
        assert!(read_frame::<_, serde_json::Value>(&mut reader).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_message_is_packed_from_the_length_asked_for_and_refused_when_too_large_to_go_plain() {
        let message = serde_json::json!({"text": "all work and no play ".repeat(200)});
        let length = serde_json::to_vec(&message).unwrap().len();
        let (mut plain, mut below, mut at) = (Vec::new(), Vec::new(), Vec::new());
        write_frame(&mut plain, &message).await.unwrap();
        write_frame_packed_from(&mut below, &message, length + 1).await.unwrap();
        write_frame_packed_from(&mut at, &message, length).await.unwrap();
        assert_eq!(below, plain);
        assert!(at.len() < plain.len() / 4);
        assert_eq!(read_frame::<_, serde_json::Value>(&mut at.as_slice()).await.unwrap(), Some(message));

        let mut refused = Vec::new();
        let error = write_frame_packed_from(&mut refused, &" ".repeat(MAX_FRAME as usize), 1).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(refused.is_empty());
    }

    #[tokio::test]
    async fn a_packed_message_that_unpacks_beyond_the_limit_is_refused() {
        let bomb = zstd::bulk::compress(&vec![b' '; MAX_FRAME as usize + 1], PACK_LEVEL).unwrap();
        let mut stream = ((bomb.len() as u32) | PACKED).to_be_bytes().to_vec();
        stream.extend(bomb);
        let error = read_body(&mut stream.as_slice()).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
