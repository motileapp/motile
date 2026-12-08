#![allow(clippy::disallowed_methods)]
//! The real server, updated while its agent works: the new program takes over the process with the
//! agent, and the turn ends as if nothing had happened.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use motile_core::connection::{Connection, Follow, ServerAddr, bind};
use motile_protocol::identity::DeviceKey;
use motile_protocol::wire::{Access as AgentAccess, Agent, ItemKind, Message, NewThread, Request, RestartWhen, Thread};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TIMEOUT: Duration = Duration::from_secs(60);

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path).canonicalize().unwrap()
}

fn archive_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "motile-x86_64-unknown-linux-musl.tar.gz",
        ("linux", "aarch64") => "motile-aarch64-unknown-linux-musl.tar.gz",
        _ => "motile-aarch64-apple-darwin.tar.gz",
    }
}

/// Serves the release, the test's own program, to every request.
async fn serve_release(folder: &Path) -> String {
    let staged = folder.join("staged");
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_motile"), staged.join("motile")).unwrap();
    let archive = folder.join(archive_name());
    let packed = Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&staged).arg("motile").status().unwrap();
    assert!(packed.success());
    let body = std::fs::read(&archive).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let body = body.clone();
            tokio::spawn(async move {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request).await;
                let header = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });
    format!("http://{address}")
}

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Server {
    process: Child,
    log: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe { libc::kill(self.process.id() as i32, libc::SIGTERM) };
        let _ = self.process.wait();
    }
}

impl Server {
    fn log(&self) -> String {
        let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
        format!("{}{}", read(&self.log), read(&self.log.with_extension("err")))
    }
}

async fn dial(address: &ServerAddr, key: &DeviceKey, server: &Server) -> Connection {
    let started = Instant::now();
    loop {
        let endpoint = bind(key, true).await.unwrap();
        match Connection::dial(&endpoint, address).await {
            Ok(connection) if connection.request(&Request::Ping).await.is_ok() => return connection,
            _ if started.elapsed() > TIMEOUT => panic!("the server didn't answer: {}", server.log()),
            _ => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
}

async fn next(follow: &mut Follow) -> Message {
    let message = tokio::time::timeout(TIMEOUT, follow.next()).await.expect("the server went quiet");
    message.unwrap().expect("the stream ended")
}

async fn thread_where(list: &mut Follow, wanted: impl Fn(&Thread) -> bool) -> Thread {
    loop {
        match next(list).await {
            Message::ThreadUpsert { thread } if wanted(&thread) => return thread,
            Message::Welcome { threads, .. } => {
                if let Some(thread) = threads.into_iter().find(&wanted) {
                    return thread;
                }
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn an_update_takes_over_a_working_agent_without_cutting_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let program = root.join("bin/motile");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_motile"), &program).unwrap();
    let download_url = serve_release(&root.join("release")).await;
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let server_key = DeviceKey::load_or_create(&data.join("device.key")).unwrap();
    let app_key = DeviceKey::generate();
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("greet.py"), "print('hello')\n").unwrap();
    let port = free_port();
    let fake_agent = repo_file("scripts/fake-agent");
    let log = root.join("server.log");
    let process = Command::new(&program)
        .arg("--data-dir")
        .arg(&data)
        .args(["run", "--local", "--port", &port.to_string(), "--allow-key", &app_key.public()])
        .env("HOME", &root)
        .env("MOTILE_CLAUDE_PATH", &fake_agent)
        .env("MOTILE_CODEX_PATH", &fake_agent)
        .env("MOTILE_ANTIGRAVITY_PATH", &fake_agent)
        .env("FAKE_AGENT_FIXTURE", repo_file("fixtures/read-and-bash.jsonl"))
        .env("FAKE_AGENT_DELAY", "0")
        .env("FAKE_AGENT_CHILD_STEP", "1")
        .env("FAKE_AGENT_ARGUMENTS_FILE", root.join("arguments.txt"))
        .env("MOTILE_DOWNLOAD_URL", &download_url)
        .env("MOTILE_SCREEN_STAND_IN", root.join("screen"))
        .env("MOTILE_CUA_DRIVER", repo_file("scripts/fake-cua-driver"))
        .env("RUST_LOG", "info,iroh=warn")
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&log).unwrap())
        .stderr(std::fs::File::create(log.with_extension("err")).unwrap())
        .spawn()
        .unwrap();
    let mut server = Server { process, log };
    let pid = server.process.id();
    let address: ServerAddr = format!("{}@127.0.0.1:{port}", server_key.public()).parse().unwrap();

    let connection = dial(&address, &app_key, &server).await;
    let added = connection.request(&Request::AddProject { path: project.to_string_lossy().into_owned() }).await;
    assert_eq!(added.unwrap(), Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let project_id = projects.into_iter().find(|kept| Path::new(&kept.path) == project).unwrap().id;
    let new_thread = NewThread {
        id: None,
        project_id,
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: None,
        from: None,
        side_chat_of: None,
    };
    let sent = Request::Send {
        thread_id: None,
        new_thread: Some(new_thread),
        text: "Look over greet.py".to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
    };
    let Message::Sent { thread_id } = connection.request(&sent).await.unwrap() else { panic!("the message was sent") };
    thread_where(&mut list, |thread| thread.id == thread_id && thread.running).await;

    let mut updating = connection.follow(&Request::UpdateServer { when: Some(RestartWhen::Idle) }).await.unwrap();
    // The server hangs up as the new program takes over, which may be before its answer arrives.
    while let Ok(Ok(Some(message))) = tokio::time::timeout(TIMEOUT, updating.next()).await {
        match message {
            Message::Updating { .. } => {}
            Message::Ok => break,
            other => panic!("the update answered {other:?}: {}", server.log()),
        }
    }

    let connection = dial(&address, &app_key, &server).await;
    assert!(server.process.try_wait().unwrap().is_none(), "the server's process ended: {}", server.log());
    assert!(server.log().contains("taking over from the previous program"), "{}", server.log());
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let ended = thread_where(&mut list, |thread| thread.id == thread_id && !thread.running).await;
    assert_eq!(ended.interruption, None, "{}", server.log());

    let mut opened = connection.follow(&Request::Open { thread_id: thread_id.clone(), since: 0 }).await.unwrap();
    let mut items = Vec::new();
    loop {
        match next(&mut opened).await {
            Message::Items { items: more } => items.extend(more),
            Message::Synced { .. } => break,
            _ => {}
        }
    }
    let errors: Vec<_> = items.iter().filter(|item| matches!(item.kind, ItemKind::Error { .. })).collect();
    assert!(errors.is_empty(), "the turn was cut: {errors:?}");
    assert!(items.iter().any(|item| matches!(item.kind, ItemKind::Assistant { .. })), "the agent answered: {items:?}");
    let turns = std::fs::read_to_string(root.join("arguments.txt")).unwrap();
    // Only a turn's agent is started with the user's messages replayed to it.
    let started = turns.lines().filter(|line| line.contains("--replay-user-messages")).count();
    assert_eq!(started, 1, "the agent started once: {turns}");
    assert_eq!(server.process.id(), pid);
}
