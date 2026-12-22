//! What stands in for a process of its own when a thread runs OpenCode: lines go in and lines come
//! out, as with the other agents' CLIs, but behind them are requests to the account's server and
//! the events of the thread's sessions.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};

use super::server::{Lease, Server, refusal};
use crate::agents::environment::Environment;

/// How long everything the thread runs may take to stop. OpenCode gives a command 3 seconds.
const STOPS_WITHIN: Duration = Duration::from_secs(8);
/// How long a request that was already sent is waited for before what it started is stopped.
const SENT_ANSWERS_WITHIN: Duration = Duration::from_secs(2);
const CLEANS_UP_WITHIN: Duration = Duration::from_secs(3);

const STILL_RUNS: &str = "OpenCode didn't stop everything this thread runs. Restart the server to be sure of it.";

/// A line for the link.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// Sends the requests at once and answers them in their order once all of them are answered.
    Ask { requests: Vec<Request> },
    /// Has the events of the session and its subagents come out from here on.
    Follow { session: String },
    /// Requests to send when the link closes.
    AtEnd { requests: Vec<Request> },
    /// Sets what the session and its subagents may do. A subagent has the rules its parent had when
    /// it was made, and can be given more to do under others.
    Allow { session: String, rules: Vec<Value> },
    /// Says what the session and its subagents still do, after a while.
    Check { session: String, after_ms: u64 },
    /// Gives the line back, for the parser to turn into requests.
    Tell { line: Value },
    /// Stops all the thread runs. The link does nothing more after it.
    Stop,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Request {
    /// What the answer is known by.
    pub id: String,
    pub method: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub body: Value,
    /// Asked again while it lists nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filled: bool,
}

impl Request {
    pub fn new(id: &str, method: &str, path: impl Into<String>) -> Self {
        Self { id: id.to_string(), method: method.to_string(), path: path.into(), body: Value::Null, filled: false }
    }

    pub fn with(self, body: Value) -> Self {
        Self { body, ..self }
    }

    pub fn filled(self) -> Self {
        Self { filled: true, ..self }
    }
}

impl Command {
    pub fn line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default() + "\n"
    }
}

/// Whether the link is to end now, and what then happens to the messages the agent hasn't read.
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    No,
    DropsUnread,
    KeepsUnread,
}

/// What the hub holds the link of a thread by, to end one that doesn't end by itself.
#[derive(Clone)]
pub struct Cutter {
    how: Arc<watch::Sender<Cut>>,
    server: Arc<OnceLock<Weak<Server>>>,
}

impl Cutter {
    /// The server the thread's sessions run on, while it runs.
    pub fn server(&self) -> Option<Arc<Server>> {
        self.server.get()?.upgrade()
    }

    pub fn cut(&self) {
        self.set(Cut::DropsUnread);
    }

    /// The agent reads what it was given and hasn't read once the thread goes on.
    pub fn cut_keeping_unread(&self) {
        self.set(Cut::KeepsUnread);
    }

    fn set(&self, how: Cut) {
        self.how.send_if_modified(|cut| {
            let first = *cut == Cut::No;
            if first {
                *cut = how;
            }
            first
        });
    }
}

/// Opens a link for a thread, with the lines that come out of it. They end once the link has
/// closed, which it does when `input` is dropped.
pub fn open(
    environment: Environment,
    shell_variables: HashMap<String, String>,
    input: mpsc::UnboundedReceiver<String>,
) -> (mpsc::UnboundedReceiver<String>, Cutter) {
    let (output, lines) = mpsc::unbounded_channel();
    let (how, cut) = watch::channel(Cut::No);
    let cutter = Cutter { how: Arc::new(how), server: Arc::default() };
    tokio::spawn(run(environment, shell_variables, input, output, cut, cutter.server.clone()));
    (lines, cutter)
}

async fn run(
    environment: Environment,
    shell_variables: HashMap<String, String>,
    mut input: mpsc::UnboundedReceiver<String>,
    output: mpsc::UnboundedSender<String>,
    mut cut: watch::Receiver<Cut>,
    leased_from: Arc<OnceLock<Weak<Server>>>,
) {
    let leased = tokio::select! {
        leased = environment.opencode.lease(&environment) => leased,
        _ = cut.wait_for(|cut| *cut != Cut::No) => return,
    };
    let lease = match leased {
        Ok(lease) => lease,
        Err(error) => {
            let _ = output.send(json!({ "gone": format!("{error:#}") }).to_string());
            return;
        }
    };
    let thread = lease.attach(output.clone(), shell_variables);
    let server = lease.clone_server();
    let _ = leased_from.set(Arc::downgrade(&server));
    let mut link = Link { lease, thread, output, root: None, at_end: Vec::new(), check: None, stopped: false };
    tokio::select! {
        _ = link.work(&mut input) => {}
        _ = server.ended() => {}
        _ = cut.wait_for(|cut| *cut != Cut::No) => {}
    }
    let keeps_unread = *cut.borrow() == Cut::KeepsUnread;
    link.close(keeps_unread).await;
}

struct Link {
    lease: Lease,
    thread: u64,
    output: mpsc::UnboundedSender<String>,
    /// The thread's own session, once it is followed.
    root: Option<String>,
    at_end: Vec<Request>,
    check: Option<AbortHandle>,
    stopped: bool,
}

impl Link {
    /// Does what the lines say, one after the other, until there are no more. A stop goes before
    /// everything that waits.
    async fn work(&mut self, input: &mut mpsc::UnboundedReceiver<String>) {
        let mut waiting: VecDeque<Command> = VecDeque::new();
        loop {
            let next = match waiting.pop_front() {
                Some(next) => next,
                None => match input.recv().await {
                    Some(lines) => {
                        waiting.extend(commands(&lines));
                        continue;
                    }
                    None => return,
                },
            };
            if next == Command::Stop {
                return self.stop(input).await;
            }
            let doing = self.perform(next);
            tokio::pin!(doing);
            loop {
                tokio::select! {
                    biased;
                    _ = &mut doing => break,
                    lines = input.recv() => match lines {
                        Some(lines) => waiting.extend(commands(&lines)),
                        // Nobody waits for the answer; what it started is stopped as the link closes.
                        None => {
                            let _ = tokio::time::timeout(SENT_ANSWERS_WITHIN, &mut doing).await;
                            return;
                        }
                    },
                }
                if waiting.contains(&Command::Stop) {
                    let _ = tokio::time::timeout(SENT_ANSWERS_WITHIN, &mut doing).await;
                    waiting = VecDeque::from([Command::Stop]);
                    break;
                }
            }
        }
    }

    async fn stop(&mut self, input: &mut mpsc::UnboundedReceiver<String>) {
        // What didn't stop is asked once more as the link closes.
        if !self.stop_sessions(false).await {
            return;
        }
        self.say(json!({ "stopped": true }));
        while input.recv().await.is_some() {}
    }

    /// True once nothing of the thread runs.
    async fn stop_sessions(&mut self, keeps_unread: bool) -> bool {
        if let Some(check) = self.check.take() {
            check.abort();
        }
        let Some(root) = self.root.as_deref().filter(|_| !self.stopped) else { return true };
        self.stopped = self.lease.stop_all_of(root, keeps_unread, STOPS_WITHIN).await;
        self.stopped
    }

    async fn perform(&mut self, command: Command) {
        match command {
            Command::Ask { requests } => {
                for answer in ask_all(&self.lease, requests).await {
                    self.say(answer);
                }
            }
            Command::Follow { session } => {
                self.root = Some(session.clone());
                if let Err(error) = self.lease.follow(self.thread, &session).await {
                    self.say(json!({ "gone": format!("{error:#}") }));
                }
            }
            Command::Allow { session, rules } => {
                let (status, body) = match self.lease.allow(self.thread, &session, &rules).await {
                    Ok(answer) => answer,
                    Err(error) => (0, json!({ "message": format!("{error:#}") })),
                };
                self.say(json!({"answer": "rules", "status": status, "body": body}));
            }
            Command::AtEnd { requests } => self.at_end = requests,
            Command::Tell { line } => self.say(line),
            Command::Check { session, after_ms } => {
                if let Some(before) = self.check.take() {
                    before.abort();
                }
                let (server, thread, output) = (self.lease.clone_server(), self.thread, self.output.clone());
                let checking = tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(after_ms)).await;
                    let found = check(&server, thread, &session).await;
                    let found = found.unwrap_or_else(|error| json!({ "error": format!("{error:#}") }));
                    let _ = output.send(json!({ "check": found }).to_string());
                });
                self.check = Some(checking.abort_handle());
            }
            Command::Stop => {}
        }
    }

    async fn close(mut self, keeps_unread: bool) {
        if !self.lease.is_gone() {
            if !self.stop_sessions(keeps_unread).await {
                self.say(json!({ "gone": STILL_RUNS }));
            }
            let _ =
                tokio::time::timeout(CLEANS_UP_WITHIN, ask_all(&self.lease, std::mem::take(&mut self.at_end))).await;
        }
        self.lease.detach(self.thread);
    }

    fn say(&self, line: Value) {
        let _ = self.output.send(line.to_string());
    }
}

fn commands(lines: &str) -> Vec<Command> {
    lines.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

async fn ask_all(server: &Arc<Server>, requests: Vec<Request>) -> Vec<Value> {
    let mut asking = JoinSet::new();
    for (index, request) in requests.into_iter().enumerate() {
        let server = server.clone();
        asking.spawn(async move { (index, ask(&server, request).await) });
    }
    let mut answers: Vec<(usize, Value)> = Vec::new();
    while let Some(answered) = asking.join_next().await {
        answers.extend(answered.ok());
    }
    answers.sort_by_key(|(index, _)| *index);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

/// The answer as the line that says it; its status is 0 when none came.
async fn ask(server: &Arc<Server>, request: Request) -> Value {
    if request.filled {
        let listed = server.get_filled(&request.path).await.unwrap_or_default();
        return json!({"answer": request.id, "status": 200, "body": {"data": listed}});
    }
    let method = request.method.parse().unwrap_or(reqwest::Method::GET);
    let body = Some(&request.body).filter(|body| !body.is_null());
    match server.ask(method, &request.path, body).await {
        Ok((status, body)) => json!({"answer": request.id, "status": status, "body": body}),
        Err(error) => json!({"answer": request.id, "status": 0, "body": {"message": format!("{error:#}")}}),
    }
}

/// What the thread's sessions do now: which of them work, what the agent still has to read, what
/// runs in the background, and what waits for the user.
async fn check(server: &Arc<Server>, thread: u64, root: &str) -> anyhow::Result<Value> {
    // Asked in this order, as what ends in the background is first given to the agent and only then
    // sets it to work.
    let jobs = server.jobs(root).await?;
    let inbox = server.inbox(root).await?;
    let active = server.get("/api/session/active").await?;
    let mut permissions = Vec::new();
    let mut forms = Vec::new();
    let followed = server.followed(thread);
    for session in &followed {
        for (kind, found) in [("permission", &mut permissions), ("form", &mut forms)] {
            let (status, waiting) =
                server.ask(reqwest::Method::GET, &format!("/api/session/{session}/{kind}"), None).await?;
            // A subagent's session may be deleted by now.
            if status == 404 && session != root {
                continue;
            }
            anyhow::ensure!(status < 400, "{}", refusal(status, &waiting));
            found.extend(waiting["data"].as_array().cloned().unwrap_or_default());
        }
    }
    let active: Vec<&String> = followed.iter().filter(|session| active.get(session.as_str()).is_some()).collect();
    Ok(json!({"active": active, "inbox": inbox, "jobs": jobs, "permissions": permissions, "forms": forms}))
}
