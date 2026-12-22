//! Signs an account of an agent in for a client, with the account's folder. Claude Code's
//! `claude auth login` and Antigravity's `agy acp --login` link to a page whose code comes back to
//! them; Codex's `codex login --device-auth` links to a page to enter its own code on, and
//! finishes by itself. OpenCode's server signs in to a provider of its models.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use motile_protocol::wire::{Agent, Message, SignInEnd};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex, mpsc};

use crate::agents::antigravity;
use crate::agents::environment::Environment;
use crate::agents::opencode::sign_in::Attempt;

const LINK_WITHIN: Duration = Duration::from_secs(30);
const KEPT_WITHIN: Duration = Duration::from_secs(60);
/// How long finishing a Codex sign-in waits for the code to be entered on its page.
const ENTERED_WITHIN: Duration = Duration::from_secs(15);
/// How long a sign-in waits for its code.
const WAITS_FOR: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct SignIns {
    running: Mutex<HashMap<String, Running>>,
    saved: Mutex<HashMap<String, Saved>>,
}

/// What a sign-in was answered with once it was saved. A page can be finished twice at once: a client
/// waits for it to finish by itself while its user pastes the address it ended with.
type Saved = Arc<Mutex<Option<Message>>>;

enum Running {
    Cli(Box<Cli>),
    OpenCode(Page),
}

struct Cli {
    agent: Agent,
    child: Child,
    stdin: ChildStdin,
    /// What the CLI says after the link, a line at a time.
    said: mpsc::UnboundedReceiver<String>,
    environment: Environment,
    /// The account's folder, as the account was when it started.
    folder: String,
}

#[derive(Clone)]
struct Page {
    attempt: Arc<Attempt>,
    environment: Environment,
    folder: String,
}

/// The page a sign-in links to, and the code to enter there when the agent has one.
pub struct Started {
    pub id: String,
    pub url: String,
    pub code: Option<String>,
    pub ends_with: SignInEnd,
    pub notice: Option<String>,
}

impl SignIns {
    /// Starts signing `agent` in to `folder` in `environment`, and answers with the page to sign
    /// in on. Antigravity won't sign a folder in over a sign-in of `agy login`, so that one is
    /// signed out first: signing in again replaces it either way.
    pub async fn start(
        self: &Arc<Self>,
        agent: Agent,
        environment: Environment,
        folder: String,
    ) -> anyhow::Result<Started> {
        let name = crate::agent_accounts::agent_name(agent);
        let launched = match launch(agent, &environment).await? {
            Err(said)
                if agent == Agent::Antigravity
                    && said.iter().any(|line| line.contains(antigravity::CLI_SIGN_IN_ACTIVE)) =>
            {
                tracing::info!("signing Antigravity out of its `agy login` sign-in to sign it in again");
                antigravity::sign_out(&environment).await.map_err(|error| {
                    anyhow::anyhow!(
                        "Antigravity is signed in with `agy login`, and won't sign in again until it signs out, which \
                         didn't work: {error:#}. Run `agy logout` on the server, then sign in."
                    )
                })?;
                launch(agent, &environment).await?
            }
            launched => launched,
        };
        let Linked { child, stdin, said, url, code } =
            launched.map_err(|said| anyhow::anyhow!("{}", no_page(name, &said)))?;
        let id = self.keep(Running::Cli(Box::new(Cli { agent, child, stdin, said, environment, folder }))).await;
        Ok(Started { id, url, code, ends_with: SignInEnd::Code, notice: None })
    }

    /// Keeps an OpenCode account's sign-in to a provider until its page is done.
    pub async fn keep_page(self: &Arc<Self>, attempt: Attempt, environment: Environment, folder: String) -> Started {
        let (url, code) = (attempt.url.clone(), attempt.code.clone());
        let (ends_with, notice) = (attempt.ends_with, attempt.notice.clone());
        let id = self.keep(Running::OpenCode(Page { attempt: Arc::new(attempt), environment, folder })).await;
        Started { id, url, code, ends_with, notice }
    }

    async fn keep(self: &Arc<Self>, running: Running) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.running.lock().await.insert(id.clone(), running);
        self.saved.lock().await.insert(id.clone(), Saved::default());
        let sign_ins = self.clone();
        let waiting = id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(WAITS_FOR).await;
            sign_ins.cancel(&waiting).await;
            sign_ins.saved.lock().await.remove(&waiting);
        });
        id
    }

    /// Finishes the sign-in to `folder`: Claude Code's and Antigravity's with the code its page
    /// showed, Codex's once its code was entered on its page, OpenCode's as its page ends. Answers
    /// with the agent and the environment it signed in once the agent kept the sign-in, and who
    /// the CLI says signed in.
    pub async fn finish(
        &self,
        id: &str,
        code: &str,
        folder: &str,
    ) -> anyhow::Result<(Agent, Environment, Option<String>)> {
        let page = match self.running.lock().await.get(id) {
            Some(Running::OpenCode(page)) => Some(page.clone()),
            _ => None,
        };
        if let Some(page) = page {
            return self.finish_page(id, page, code, folder).await;
        }
        let Some(Running::Cli(mut running)) = self.running.lock().await.remove(id) else {
            anyhow::bail!("That sign-in stopped. Sign in again.");
        };
        if running.folder != folder {
            anyhow::bail!("The folder changed since the sign-in started. Sign in again.");
        }
        let name = crate::agent_accounts::agent_name(running.agent);
        let status = match running.agent {
            Agent::Claude | Agent::Antigravity | Agent::OpenCode => {
                running.stdin.write_all(format!("{}\n", code.trim()).as_bytes()).await?;
                let waited = tokio::time::timeout(KEPT_WITHIN, running.child.wait()).await;
                waited.map_err(|_| anyhow::anyhow!("{name} didn't finish signing in. Sign in again."))??
            }
            Agent::Codex => match tokio::time::timeout(ENTERED_WITHIN, running.child.wait()).await {
                Ok(status) => status?,
                Err(_) => {
                    self.running.lock().await.insert(id.to_string(), Running::Cli(running));
                    anyhow::bail!("Codex is still waiting. Enter the code on the page, then sign in.");
                }
            },
        };
        let Cli { agent, mut said, environment, .. } = *running;
        let mut output = Vec::new();
        while let Ok(line) = said.try_recv() {
            output.push(plain(&line));
        }
        if status.success() {
            return Ok((agent, environment, output.iter().find_map(|line| signed_in_as(line))));
        }
        tracing::warn!("{name} didn't sign in: {}", output.join(" / "));
        let said = last_said(&output).map(|said| format!(" {name} said: {said}")).unwrap_or_default();
        match agent {
            Agent::Claude | Agent::Antigravity | Agent::OpenCode => {
                anyhow::bail!("That code didn't work. Sign in again.{said}")
            }
            Agent::Codex => anyhow::bail!("Codex didn't sign in. Sign in again.{said}"),
        }
    }

    /// Answers with what `save` does with the finished sign-in, which it does once however often the
    /// sign-in is finished.
    pub async fn save_once(
        &self,
        id: &str,
        finished: impl Future<Output = anyhow::Result<(Agent, Environment, Option<String>)>>,
        save: impl AsyncFnOnce(Agent, Environment, Option<String>) -> anyhow::Result<Message>,
    ) -> anyhow::Result<Message> {
        let saved = self.saved.lock().await.get(id).cloned().unwrap_or_default();
        if let Some(message) = &*saved.lock().await {
            return Ok(message.clone());
        }
        let finished = finished.await;
        let mut saved = saved.lock().await;
        if let Some(message) = &*saved {
            return Ok(message.clone());
        }
        let (agent, environment, said) = finished?;
        let message = save(agent, environment, said).await?;
        *saved = Some(message.clone());
        self.running.lock().await.remove(id);
        Ok(message)
    }

    /// It stays kept until it is saved, so that cancelling reaches it.
    async fn finish_page(
        &self,
        id: &str,
        page: Page,
        code: &str,
        folder: &str,
    ) -> anyhow::Result<(Agent, Environment, Option<String>)> {
        if page.folder != folder {
            self.cancel(id).await;
            anyhow::bail!("The folder changed since the sign-in started. Sign in again.");
        }
        let finished = page.attempt.finish(code).await;
        if finished.as_ref().is_err_and(|error| error.to_string().ends_with("Sign in again.")) {
            self.running.lock().await.remove(id);
        }
        finished.map(|()| (Agent::OpenCode, page.environment, None))
    }

    pub async fn cancel(&self, id: &str) {
        let running = self.running.lock().await.remove(id);
        if let Some(Running::OpenCode(page)) = running {
            page.attempt.cancel().await;
        }
    }
}

/// An agent's sign-in that gave the page to sign in on.
struct Linked {
    child: Child,
    stdin: ChildStdin,
    said: mpsc::UnboundedReceiver<String>,
    url: String,
    code: Option<String>,
}

/// Runs the agent's sign-in and waits for the page it links to, or answers with what it said
/// before it exited without one or went quiet.
async fn launch(agent: Agent, environment: &Environment) -> anyhow::Result<Result<Linked, Vec<String>>> {
    let name = crate::agent_accounts::agent_name(agent);
    let executable = environment.executable(agent).with_context(|| format!("{name} isn't installed."))?;
    let arguments = match agent {
        Agent::Claude => ["auth", "login"],
        Agent::Codex => ["login", "--device-auth"],
        Agent::Antigravity => ["acp", "--login"],
        Agent::OpenCode => anyhow::bail!("Pick what to sign OpenCode in to."),
    };
    let mut command = crate::platform::command(executable);
    command.args(arguments);
    if agent == Agent::Antigravity {
        antigravity::prepare(&mut command, environment);
    }
    let mut child = command
        .current_dir(std::env::temp_dir())
        .env_clear()
        .envs(&environment.variables)
        .env("BROWSER", crate::platform::no_browser())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdin = child.stdin.take().context("no stdin")?;
    let (lines, mut said) = mpsc::unbounded_channel();
    forward(child.stdout.take().context("no stdout")?, lines.clone());
    forward(child.stderr.take().context("no stderr")?, lines);
    let mut heard = Vec::new();
    let shown = tokio::time::timeout(LINK_WITHIN, async {
        let mut link = None;
        while let Some(line) = said.recv().await {
            let line = plain(&line);
            if let Some(found) = line.split_whitespace().find(|word| word.starts_with("https://")) {
                if agent != Agent::Codex {
                    return Some((found.to_string(), None));
                }
                link = Some(found.to_string());
            }
            if let (Some(link), Some(code)) = (&link, device_code(&line)) {
                return Some((link.clone(), Some(code)));
            }
            heard.push(line);
        }
        None
    })
    .await;
    Ok(match shown {
        Ok(Some((url, code))) => Ok(Linked { child, stdin, said, url, code }),
        Ok(None) | Err(_) => Err(heard),
    })
}

/// Why there is no page to sign in on, with the last thing the agent said, which says why.
fn no_page(name: &str, heard: &[String]) -> String {
    match last_said(heard) {
        Some(said) => format!("{name} didn't give a page to sign in on. It said: {said}"),
        None => format!("{name} didn't give a page to sign in on."),
    }
}

/// The last line the agent said, without the `Error: ` it may start with.
fn last_said(heard: &[String]) -> Option<String> {
    let line = heard.iter().map(|line| line.trim()).rfind(|line| !line.is_empty())?;
    Some(line.strip_prefix("Error: ").unwrap_or(line).to_string())
}

/// The line without the colours a terminal would show.
fn plain(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            plain.push(character);
            continue;
        }
        for following in characters.by_ref() {
            if following.is_ascii_alphabetic() {
                break;
            }
        }
    }
    plain
}

/// Who Antigravity says it signed in: `Logged in as someone@gmail.com.`
fn signed_in_as(line: &str) -> Option<String> {
    let email = line.trim().strip_prefix("Logged in as ")?.trim_end_matches('.');
    email.contains('@').then(|| email.to_string())
}

/// The one-time code Codex shows to enter on its page: letters and digits around a dash.
fn device_code(line: &str) -> Option<String> {
    let word = line.trim();
    let (before, after) = word.split_once('-')?;
    let part = |part: &str| (4..=6).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric());
    (part(before) && part(after) && !word.contains(' ')).then(|| word.to_string())
}

fn forward(output: impl AsyncRead + Unpin + Send + 'static, lines: mpsc::UnboundedSender<String>) {
    tokio::spawn(async move {
        let mut output = BufReader::new(output).lines();
        while let Ok(Some(line)) = output.next_line().await {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_says_who_signed_in() {
        assert_eq!(signed_in_as("Logged in as someone@gmail.com.").as_deref(), Some("someone@gmail.com"));
        assert_eq!(signed_in_as("Then paste the authorization code"), None);
    }

    #[test]
    fn a_sign_in_without_a_page_says_what_the_agent_said() {
        let heard = [
            "".to_string(),
            "Error: unified Google session is active; run 'agy login' to sign in again".into(),
            " ".into(),
        ];
        assert_eq!(
            no_page("Antigravity", &heard),
            "Antigravity didn't give a page to sign in on. It said: unified Google session is active; run 'agy login' \
             to sign in again"
        );
        assert_eq!(no_page("Claude Code", &[]), "Claude Code didn't give a page to sign in on.");
    }

    #[test]
    fn codex_s_code_is_found_in_what_it_prints() {
        let printed = [
            "Welcome to Codex [v\u{1b}[90m0.167.1\u{1b}[0m]",
            "   \u{1b}[94m1Z22-2JRJI\u{1b}[0m",
            "2. Enter this one-time code",
        ];
        let found: Vec<Option<String>> = printed.iter().map(|line| device_code(&plain(line))).collect();
        assert_eq!(found, [None, Some("1Z22-2JRJI".to_string()), None]);
        assert_eq!(
            plain("   \u{1b}[94mhttps://auth.openai.com/codex/device\u{1b}[0m").trim(),
            "https://auth.openai.com/codex/device"
        );
    }
}
