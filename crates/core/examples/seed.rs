//! Signs a data folder in with the dev login and fills its account's server with a project, a
//! few finished threads and a few bots: two awake, one that asks the user, one asleep. Scout checks
//! the deploys every morning and watches their log, and its nightly CI sweep has run once and saved
//! its "CI health" page; Ledger's hourly look for invoices has run once and found nothing new, and
//! every bot has "Tidy memory". Scout and Ledger share the group chat "Scout & Ledger", where both
//! answered the user and Scout handed over to Ledger. `apps/macos/scripts/dev-app.sh` runs
//! it once; the client it then opens on the same data folder is signed in.
//!
//!     cargo run -p motile-core --example seed -- <data dir> <auth url> <project folder>

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use motile_core::api::{Command, Config, Event};
use motile_core::core::Handle;
use motile_core::link::State;
use motile_protocol::wire::{
    Access, Agent, BotColor, BotFace, BotShape, MissedRuns, NewBot, NewGroup, NewRoutine, NewThread, Request, Trigger,
    WatchCheck,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

const EMAIL: &str = "demo@motile.app";
const PROMPTS: [&str; 3] = [
    "Add a rate limiter to the API",
    "Show the screenshot of the new dashboard",
    "Change greet.py to use an f-string, then run greet.py.",
];

/// A bot to make: its name, face, what the user tells it, and whether it then sleeps.
struct SeedBot {
    name: &'static str,
    face: BotFace,
    said: &'static [&'static str],
    asleep: bool,
}

const BOTS: [SeedBot; 4] = [
    SeedBot {
        name: "Scout",
        face: BotFace { shape: BotShape::Circle, color: BotColor::Blue },
        said: &[
            "You are for watching the deploys",
            "Remember that the deploys go out at 9",
            "Check the deploys every morning at 9",
        ],
        asleep: false,
    },
    SeedBot {
        name: "Ledger",
        face: BotFace { shape: BotShape::Square, color: BotColor::Amber },
        said: &["You are for keeping an eye on the invoices"],
        asleep: false,
    },
    SeedBot {
        name: "Painter",
        face: BotFace { shape: BotShape::Blob, color: BotColor::Pink },
        said: &["You are for picking the colours", "Which color should the button be?"],
        asleep: false,
    },
    SeedBot {
        name: "Nap",
        face: BotFace { shape: BotShape::Cloud, color: BotColor::Purple },
        said: &["You are for the weekly digest"],
        asleep: true,
    },
];

/// What the user says in the group chat of Scout and Ledger.
const GROUP_SAID: [&str; 2] = ["Morning both, how do things look?", "@Scout check the deploys and hand over"];

/// The routines to make for the bot besides what it makes itself, each with whether it runs now.
fn routines_of(bot: &str) -> Vec<(NewRoutine, bool)> {
    let routine = |name: &str, prompt: &str, trigger| NewRoutine {
        id: None,
        name: name.to_string(),
        prompt: prompt.to_string(),
        trigger,
        time_zone: None,
        missed: MissedRuns::RunOnce,
    };
    match bot {
        "Scout" => {
            let check = WatchCheck::Command("tail -n 5 deploys.log".to_string());
            let trigger = Trigger::Watch { check, every_minutes: 15 };
            let sweep = "Look over last night's CI runs and update the CI health page.";
            vec![
                (routine("Watch the deploy log", "Tell me what the new lines of the deploy log say.", trigger), false),
                (routine("Nightly CI sweep", sweep, Trigger::Daily { at: "02:00".to_string() }), true),
            ]
        }
        "Ledger" => {
            let prompt = "Look for new invoices; there is nothing new today.";
            let every_three_days = Trigger::Every { minutes: 3 * 1440, at: Some("09:00".to_string()) };
            vec![
                (routine("Look for new invoices", prompt, Trigger::Every { minutes: 60, at: None }), true),
                (routine("Chase unpaid invoices", "List the invoices that are still unpaid.", every_three_days), false),
            ]
        }
        _ => Vec::new(),
    }
}

struct Seed {
    handle: Handle,
    events: UnboundedReceiver<Event>,
    next_id: u64,
}

impl Seed {
    /// The first event the closure makes something of.
    async fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> anyhow::Result<T> {
        let found = async {
            loop {
                let event = self.events.recv().await.context("The core stopped.")?;
                if let Some(value) = pick(&event) {
                    return anyhow::Ok(value);
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), found)
            .await
            .with_context(|| format!("Timed out waiting for {what}."))?
    }

    async fn command(&mut self, command: Command) -> anyhow::Result<serde_json::Value> {
        self.next_id += 1;
        let sent = self.next_id;
        self.handle.send(sent, command);
        let (ok, value) = self
            .wait("an answer", |event| match event {
                Event::Reply { id, ok, value, .. } if *id == sent => Some((*ok, value.clone())),
                _ => None,
            })
            .await?;
        if !ok {
            bail!("{value}");
        }
        Ok(value)
    }
}

impl Seed {
    async fn bot(&mut self, server_id: &str, bot: &SeedBot) -> anyhow::Result<String> {
        let new = NewBot {
            id: None,
            name: bot.name.to_string(),
            face: bot.face,
            agent: Agent::Claude,
            agent_account: None,
            model: None,
            effort: None,
            access: Access::Auto,
            time_zone: jiff::tz::TimeZone::system().iana_name().unwrap_or("UTC").to_string(),
        };
        let request = Request::CreateBot { bot: new };
        let created = self.command(Command::Request { server_id: server_id.to_string(), request }).await?;
        let bot_id = created["bot"]["id"].as_str().context("The server made no bot.")?.to_string();
        let chat_id = created["bot"]["chat_id"].as_str().unwrap_or_default().to_string();
        let mut ended = self.bot_rested(&bot_id, 0.0).await?;
        for said in bot.said {
            let asks = said.to_lowercase().contains("which color");
            self.command(Command::Send {
                server_id: server_id.to_string(),
                thread_id: Some(chat_id.clone()),
                new_thread: None,
                text: said.to_string(),
                attachments: Vec::new(),
                now: false,
                shown: serde_json::Value::Null,
                side_chat_of: None,
            })
            .await?;
            if asks {
                self.wait("the bot to ask", |event| match event {
                    Event::BotUpsert { bot } if bot.bot.id == bot_id => bot.bot.asking.map(|_| ()),
                    _ => None,
                })
                .await?;
                continue;
            }
            ended = self.bot_rested(&bot_id, ended).await?;
        }
        for (routine, runs) in routines_of(bot.name) {
            let name = routine.name.clone();
            let request = Request::CreateRoutine { bot_id: bot_id.clone(), routine };
            let created = self.command(Command::Request { server_id: server_id.to_string(), request }).await?;
            let routine_id = created["routine"]["id"].as_str().context("The server made no routine.")?.to_string();
            if runs {
                let request = Request::RunRoutine { bot_id: bot_id.clone(), routine_id };
                self.command(Command::Request { server_id: server_id.to_string(), request }).await?;
                self.routine_ran(&bot_id, &name).await?;
            }
        }
        if bot.asleep {
            let request = Request::SleepBot { bot_id: bot_id.clone() };
            self.command(Command::Request { server_id: server_id.to_string(), request }).await?;
        }
        Ok(bot_id)
    }

    /// The group chat "Scout & Ledger", where both answer the user and Scout hands over to Ledger.
    async fn group(&mut self, server_id: &str, members: Vec<String>) -> anyhow::Result<()> {
        let request = Request::CreateGroup { group: NewGroup { id: None, title: None, members } };
        let created = self.command(Command::Request { server_id: server_id.to_string(), request }).await?;
        let group_id = created["group"]["id"].as_str().context("The server made no group chat.")?.to_string();
        let chat_id = created["group"]["chat_id"].as_str().unwrap_or_default().to_string();
        let mut ended = 0.0;
        for said in GROUP_SAID {
            self.command(Command::Send {
                server_id: server_id.to_string(),
                thread_id: Some(chat_id.clone()),
                new_thread: None,
                text: said.to_string(),
                attachments: Vec::new(),
                now: false,
                shown: serde_json::Value::Null,
                side_chat_of: None,
            })
            .await?;
            ended = self
                .wait("the group chat's members to answer", |event| match event {
                    Event::GroupUpsert { group } if group.group.id == group_id && !group.group.running => {
                        group.group.turn_ended_at.filter(|at| *at > ended)
                    }
                    _ => None,
                })
                .await?;
        }
        Ok(())
    }

    /// Waits for the run of the bot's routine to end.
    async fn routine_ran(&mut self, bot_id: &str, name: &str) -> anyhow::Result<()> {
        self.wait("the routine's run to end", |event| match event {
            Event::BotUpsert { bot } if bot.bot.id == bot_id => {
                let routine = bot.routines.iter().find(|routine| routine.routine.name == name);
                routine.and_then(|routine| routine.routine.last_run).map(|_| ())
            }
            _ => None,
        })
        .await
    }

    /// Waits for the bot's turn that ends after `after`, and says when it did.
    async fn bot_rested(&mut self, bot_id: &str, after: f64) -> anyhow::Result<f64> {
        self.wait("the bot's turn to end", |event| match event {
            Event::BotUpsert { bot } if bot.bot.id == bot_id && !bot.bot.running => {
                bot.bot.turn_ended_at.filter(|ended| *ended > after)
            }
            _ => None,
        })
        .await
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [data_dir, auth_url, folder] = arguments.as_slice() else {
        bail!("usage: seed <data dir> <auth url> <project folder>");
    };
    let config = Config {
        data_dir: data_dir.into(),
        auth_url: auth_url.clone(),
        device_name: "Dev Mac".to_string(),
        platform: std::env::consts::OS.to_string(),
        local_only: std::env::var("MOTILE_LOCAL").is_ok(),
        direct_addr: std::env::var("MOTILE_SERVER_ADDR").ok(),
        direct_addrs: Default::default(),
        media_limit: None,
        client: None,
    };
    let (sender, events) = unbounded_channel();
    let handle = motile_core::core::start(
        config,
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    )?;
    let mut seed = Seed { handle, events, next_id: 0 };

    seed.command(Command::DevSignIn { email: EMAIL.to_string() }).await?;
    let server_id = seed
        .wait("the server to connect", |event| match event {
            Event::Servers { servers } => {
                servers.iter().find(|server| server.state == State::Connected).map(|server| server.id.clone())
            }
            _ => None,
        })
        .await?;

    let request = Request::AddProject { path: folder.clone() };
    seed.command(Command::Request { server_id: server_id.clone(), request }).await?;
    let project_id = seed
        .wait("the project", |event| match event {
            Event::Projects { projects, .. } => projects
                .iter()
                .find(|project| &project.project.path == folder)
                .map(|project| project.project.id.clone()),
            _ => None,
        })
        .await?;

    for prompt in PROMPTS {
        let new_thread = NewThread {
            id: None,
            project_id: project_id.clone(),
            agent: Agent::Claude,
            agent_account: None,
            model: None,
            effort: None,
            access: Access::Full,
            worktree: None,
            from: None,
            side_chat_of: None,
            server_group: None,
        };
        let sent = seed
            .command(Command::Send {
                server_id: server_id.clone(),
                thread_id: None,
                new_thread: Some(new_thread),
                text: prompt.to_string(),
                attachments: Vec::new(),
                now: false,
                shown: serde_json::Value::Null,
                side_chat_of: None,
            })
            .await?;
        let thread_id = sent["thread_id"].as_str().unwrap_or_default().to_string();
        seed.wait("the turn to end", |event| match event {
            Event::ThreadUpsert { thread } if thread.thread.id == thread_id => {
                (!thread.thread.running && thread.thread.turn_ended_at.is_some()).then_some(())
            }
            _ => None,
        })
        .await?;
        println!("seeded: {prompt}");
    }

    let mut bot_ids = Vec::new();
    for bot in &BOTS {
        bot_ids.push(seed.bot(&server_id, bot).await?);
        println!("seeded the bot {}", bot.name);
    }
    seed.group(&server_id, bot_ids[..2].to_vec()).await?;
    println!("seeded the group chat Scout & Ledger");

    seed.handle.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    Ok(())
}
