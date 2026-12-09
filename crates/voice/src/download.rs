//! Fetching a model's files into its folder: each into a `.part` file that a later attempt goes on
//! from, checked against its SHA-256 before it takes its place.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::catalog::{Model, ModelFile};

/// How often the progress is told at most.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// Where the model's file or folder is, under `dir`.
pub fn entry_path(model: &Model, dir: &Path) -> PathBuf {
    dir.join(model.id).join(model.entry)
}

fn file_path(model: &Model, dir: &Path, file: &ModelFile) -> PathBuf {
    match file.path.is_empty() {
        true => entry_path(model, dir),
        false => entry_path(model, dir).join(file.path),
    }
}

fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

pub fn is_complete(model: &Model, dir: &Path) -> bool {
    model
        .files
        .iter()
        .all(|file| std::fs::metadata(file_path(model, dir, file)).is_ok_and(|meta| meta.len() == file.size))
}

/// How much of the model is here, whole files and the parts of others.
pub fn received(model: &Model, dir: &Path) -> u64 {
    let have = |file: &ModelFile| {
        let path = file_path(model, dir, file);
        let whole = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        let part = std::fs::metadata(unfinished(&path)).map(|meta| meta.len()).unwrap_or(0);
        whole.max(part).min(file.size)
    };
    model.files.iter().map(have).sum()
}

pub fn remove(model: &Model, dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join(model.id));
}

/// What went wrong, as a sentence to show.
pub fn failure_text(error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<reqwest::Error>()
        && (error.is_connect() || error.is_timeout() || error.is_request() || error.is_body())
    {
        return "The connection dropped. It goes on from where it stopped.".to_string();
    }
    if let Some(error) = error.downcast_ref::<std::io::Error>()
        && error.kind() == std::io::ErrorKind::StorageFull
    {
        return "There isn't enough space on this machine.".to_string();
    }
    motile_protocol::error_text(error)
}

/// Fetches what isn't here of the model from `url`, telling `progress` how much of it is here at
/// most every `PROGRESS_EVERY`.
pub async fn fetch(model: &Model, url: &str, dir: &Path, mut progress: impl FnMut(u64)) -> anyhow::Result<()> {
    motile_protocol::tls::install();
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()?;
    let mut done = 0;
    let mut told = Instant::now();
    for file in model.files {
        let path = file_path(model, dir, file);
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() == file.size) {
            done += file.size;
            continue;
        }
        let address = match (file.from, file.path.is_empty()) {
            (Some(from), _) => format!("{from}{}", file.path),
            (None, true) => format!("{url}{}", model.entry),
            (None, false) => format!("{url}{}/{}", model.entry, file.path),
        };
        let each = |received: u64| {
            if told.elapsed() < PROGRESS_EVERY {
                return;
            }
            told = Instant::now();
            progress(done + received);
        };
        fetch_file(&client, &address, &path, file, each).await?;
        done += file.size;
    }
    Ok(())
}

/// Fetches one file to its place, going on from the part an earlier attempt left.
async fn fetch_file(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    file: &ModelFile,
    mut progress: impl FnMut(u64),
) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = unfinished(path);
    let mut have = tokio::fs::metadata(&part).await.map(|meta| meta.len()).unwrap_or(0);
    if have > file.size {
        tokio::fs::remove_file(&part).await?;
        have = 0;
    }
    let mut request = client.get(url);
    if have > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let mut response = request.send().await?;
    let status = response.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        tokio::fs::remove_file(&part).await?;
        response = client.get(url).send().await?;
    } else if !status.is_success() {
        bail!("Hugging Face answered {status}.");
    }
    let resumed = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut out =
        tokio::fs::OpenOptions::new().create(true).append(resumed).write(true).truncate(!resumed).open(&part).await?;
    if !resumed {
        have = 0;
    }
    while let Some(chunk) = response.chunk().await? {
        out.write_all(&chunk).await?;
        have += chunk.len() as u64;
        progress(have);
    }
    out.flush().await?;
    drop(out);
    if have != file.size {
        bail!("The download stopped early. Try again.");
    }
    let checked = part.clone();
    let digest = tokio::task::spawn_blocking(move || sha256(&checked)).await??;
    if digest != file.sha256 {
        let _ = tokio::fs::remove_file(&part).await;
        bail!("The download was damaged. Try again.");
    }
    tokio::fs::rename(&part, path).await.context("The model couldn't be put in its place.")?;
    Ok(())
}

fn sha256(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Serves `body` at any path, honouring `Range`, and records the ranges asked for.
    pub async fn serve(body: Vec<u8>) -> (String, Arc<Mutex<Vec<String>>>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let asked = ranges.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let mut request = vec![0; 4096];
                let read = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..read]).to_lowercase();
                let from = request
                    .lines()
                    .find_map(|line| line.strip_prefix("range: bytes="))
                    .and_then(|range| range.trim_end_matches('-').parse::<usize>().ok());
                asked.lock().unwrap().push(from.map(|from| from.to_string()).unwrap_or_default());
                let (status, part) = match from {
                    Some(from) => ("206 Partial Content", &body[from..]),
                    None => ("200 OK", &body[..]),
                };
                let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", part.len());
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(part).await;
            }
        });
        (url, ranges)
    }

    pub fn test_model(id: &'static str, body: &[u8]) -> &'static Model {
        let files = Box::leak(Box::new([ModelFile {
            path: "",
            size: body.len() as u64,
            sha256: Box::leak(hex::encode(Sha256::digest(body)).into_boxed_str()),
            from: None,
        }]));
        Box::leak(Box::new(Model { id, name: "Test", languages: &[], url: "", entry: "model.bin", files }))
    }

    #[tokio::test]
    async fn a_download_goes_on_from_the_part_left() {
        let body: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let (url, ranges) = serve(body.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let model = test_model("test", &body);
        std::fs::create_dir_all(dir.path().join("test")).unwrap();
        std::fs::write(dir.path().join("test/model.bin.part"), &body[..40_000]).unwrap();
        assert_eq!(received(model, dir.path()), 40_000);

        fetch(model, &url, dir.path(), |_| {}).await.unwrap();

        assert_eq!(std::fs::read(dir.path().join("test/model.bin")).unwrap(), body);
        assert_eq!(*ranges.lock().unwrap(), vec!["40000".to_string()]);
        assert!(is_complete(model, dir.path()));
    }

    #[tokio::test]
    async fn a_damaged_download_fails_and_is_dropped() {
        let (url, _) = serve(vec![8u8; 10_000]).await;
        let dir = tempfile::tempdir().unwrap();
        let model = test_model("test", &[7u8; 10_000]);

        let error = fetch(model, &url, dir.path(), |_| {}).await.unwrap_err();

        assert_eq!(failure_text(&error), "The download was damaged. Try again.");
        assert!(!dir.path().join("test/model.bin.part").exists());
        assert!(!is_complete(model, dir.path()));
    }
}
