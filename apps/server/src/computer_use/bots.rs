//! The bots' computer use, which reaches the driver through the server. Where the server can give
//! them screens (Linux), each bot has one of its own with a driver of its own, started once the bot
//! needs it and stopped once nothing used it for a while. Elsewhere the bots share the server's one
//! screen, which it lends to one bot at a time.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, bail};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResponse, Tool};
use rmcp::service::{RoleClient, RunningService};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex, watch};
use tokio::time::Instant;

use super::{
    ComputerUse, DriverAccess, HIDDEN_TOOLS, Runtime, endpoint, mcp_arguments, runtime_folder, serve_arguments,
};

/// The displays the bots' screens of their own take, apart from the server's own screen's.
pub const DISPLAYS: RangeInclusive<u32> = 100..=199;
/// How long a bot waits for the screen another bot holds.
const WAITS: Duration = Duration::from_secs(3 * 60);
/// A bot that holds the screen but hasn't used it for this long lets it go to a bot that waits.
const HELD_IDLE: Duration = Duration::from_secs(2 * 60);
/// A bot's screen of its own that nothing used for this long stops.
const STOPS_AFTER: Duration = Duration::from_secs(10 * 60);
const LOOKED_AT_EVERY: Duration = Duration::from_secs(30);

/// Why a bot's call didn't reach the driver.
pub enum Refused {
    /// Another bot held the server's screen all the while it waited.
    Held {
        by: String,
    },
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for Refused {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed(error)
    }
}

pub struct BotScreens {
    computer_use: Arc<ComputerUse>,
    own: AtomicBool,
    lease: Lease,
    screens: Mutex<HashMap<String, OwnScreen>>,
    /// The display each bot's screen takes, kept while the server runs, so that its agent's shell
    /// finds it again after it stopped for a while.
    numbers: std::sync::Mutex<HashMap<String, u32>>,
    /// The bots whose turn runs, whose screens stay up.
    busy: std::sync::Mutex<HashSet<String>>,
    /// The client of the server's own driver, with what it reached the driver with.
    shared: Mutex<Option<(DriverAccess, Arc<Client>)>>,
}

impl BotScreens {
    pub fn new(computer_use: Arc<ComputerUse>) -> Arc<Self> {
        Arc::new(Self {
            computer_use,
            own: AtomicBool::new(cfg!(target_os = "linux")),
            lease: Lease::default(),
            screens: Mutex::default(),
            numbers: std::sync::Mutex::default(),
            busy: std::sync::Mutex::default(),
            shared: Mutex::default(),
        })
    }

    /// Whether each bot has a screen of its own.
    pub fn own(&self) -> bool {
        self.own.load(Ordering::Relaxed)
    }

    /// Gives each bot a screen of its own, or has them share the server's: a Linux server does
    /// the first, any other the second. For the tests, which try both anywhere.
    pub fn set_own(&self, own: bool) {
        self.own.store(own, Ordering::Relaxed);
    }

    /// The bot that holds the server's screen.
    pub fn holder(&self) -> Option<String> {
        self.lease.holder()
    }

    pub fn holder_changes(&self) -> watch::Receiver<Option<String>> {
        self.lease.changes()
    }

    /// What the bot's agent is given of the driver: the server's address that passes its calls on,
    /// and the screen its shell starts apps on.
    pub fn access(&self, bot_id: &str, driver: DriverAccess, through: String) -> DriverAccess {
        let lent = !self.own();
        let (screen, own_display) = match self.own() {
            true => self.own_variables(bot_id),
            false => (driver.screen.clone(), driver.own_display.clone()),
        };
        DriverAccess { screen, own_display, through: Some(through), lent, ..driver }
    }

    #[cfg(target_os = "linux")]
    fn own_variables(&self, bot_id: &str) -> (Vec<(String, String)>, Option<String>) {
        if super::stand_in() {
            return (Vec::new(), None);
        }
        let Some(number) = self.number(bot_id) else { return (Vec::new(), None) };
        let Ok(runtime) = runtime_of(&self.computer_use, number) else { return (Vec::new(), None) };
        (super::linux::own_variables(number, &runtime), Some(format!(":{number}")))
    }

    #[cfg(not(target_os = "linux"))]
    fn own_variables(&self, _bot_id: &str) -> (Vec<(String, String)>, Option<String>) {
        (Vec::new(), None)
    }

    /// The bot's display: the one it had, or a free one no other bot keeps.
    fn number(&self, bot_id: &str) -> Option<u32> {
        let mut numbers = self.numbers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(number) = numbers.get(bot_id) {
            return Some(*number);
        }
        let kept: HashSet<u32> = numbers.values().copied().collect();
        let number = free_display(DISPLAYS, &kept, display_is_free)?;
        numbers.insert(bot_id.to_string(), number);
        Some(number)
    }

    /// The driver's tools the bots' agents get.
    pub async fn tools(&self) -> anyhow::Result<Vec<Tool>> {
        let client = self.shared_client().await?;
        let tools = client.service.list_all_tools().await.context("The computer use driver didn't list its tools.")?;
        Ok(tools.into_iter().filter(|tool| !HIDDEN_TOOLS.contains(&tool.name.as_ref())).collect())
    }

    /// Passes the bot's call on to its driver: on its own screen, or on the server's once the bot
    /// holds it.
    pub async fn call(&self, bot_id: &str, call: CallToolRequestParams) -> Result<CallToolResponse, Refused> {
        if HIDDEN_TOOLS.contains(&call.name.as_ref()) {
            return Err(anyhow::anyhow!("{} isn't for the agents.", call.name).into());
        }
        let client = match self.own() {
            true => self.own_client(bot_id).await?,
            false => {
                self.lease.take(bot_id, WAITS, HELD_IDLE).await.map_err(|by| Refused::Held { by })?;
                self.shared_client().await?
            }
        };
        let answered = client.service.call_tool_once(call).await;
        self.used(bot_id).await;
        Ok(answered.context("The computer use driver didn't answer.")?)
    }

    async fn used(&self, bot_id: &str) {
        match self.own() {
            true => {
                if let Some(screen) = self.screens.lock().await.get(bot_id) {
                    screen.activity.touch();
                }
            }
            false => self.lease.touch(bot_id),
        }
    }

    /// Whether the bot's turn runs. Its own screen stays up while it does, and the server's screen
    /// goes back once it ends.
    pub fn set_busy(&self, bot_id: &str, busy: bool) {
        let mut kept = self.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match busy {
            true => kept.insert(bot_id.to_string()),
            false => kept.remove(bot_id),
        };
        drop(kept);
        if !busy {
            self.lease.release(bot_id);
        }
    }

    /// The bot is gone: its screen stops and the server's goes back.
    pub async fn forget(&self, bot_id: &str) {
        self.set_busy(bot_id, false);
        self.screens.lock().await.remove(bot_id);
        self.numbers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(bot_id);
    }

    /// Starts the bot's screen of its own, if it isn't up, and keeps it up while the client watches:
    /// what reaches it, until the `Watching` is dropped.
    pub async fn watch(&self, bot_id: &str) -> anyhow::Result<Watching> {
        let mut screens = self.screens.lock().await;
        let screen = self.own_screen(&mut screens, bot_id).await?;
        screen.activity.watchers.fetch_add(1, Ordering::Relaxed);
        Ok(Watching { variables: screen.screen.variables.clone(), activity: screen.activity.clone() })
    }

    /// Starts the bot's screen of its own, if it isn't up, as its agent starts.
    pub async fn prepare(&self, bot_id: &str) {
        let mut screens = self.screens.lock().await;
        match self.own_screen(&mut screens, bot_id).await {
            Ok(screen) => screen.activity.touch(),
            Err(error) => tracing::info!(bot_id, "a bot's screen didn't start: {error:#}"),
        }
    }

    /// Stops the screens nothing used for a while, every so often.
    pub fn keep_tidy(self: &Arc<Self>) {
        let screens = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(LOOKED_AT_EVERY).await;
                let Some(this) = screens.upgrade() else { return };
                this.stop_idle().await;
            }
        });
    }

    async fn stop_idle(&self) {
        let busy = self.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let off = self.computer_use.access().is_none();
        self.screens.lock().await.retain(|bot_id, screen| {
            let watched = screen.activity.watchers.load(Ordering::Relaxed) > 0;
            watched || (!off && (busy.contains(bot_id) || screen.activity.since_used() < STOPS_AFTER))
        });
    }

    async fn own_client(&self, bot_id: &str) -> anyhow::Result<Arc<Client>> {
        let driver = self.computer_use.access().context("Computer use is off on this server.")?;
        let mut screens = self.screens.lock().await;
        let screen = self.own_screen(&mut screens, bot_id).await?;
        screen.activity.touch();
        if let Some(own) = screen.driver.as_ref().filter(|own| own.from == driver && !own.client.closed()) {
            return Ok(own.client.clone());
        }
        screen.driver = None;
        let own =
            OwnDriver::start(&self.computer_use, &driver, bot_id, &screen.runtime.0, &screen.screen.variables).await?;
        let client = own.client.clone();
        screen.driver = Some(own);
        Ok(client)
    }

    /// The bot's screen of its own, started if it isn't up.
    async fn own_screen<'a>(
        &self,
        screens: &'a mut HashMap<String, OwnScreen>,
        bot_id: &str,
    ) -> anyhow::Result<&'a mut OwnScreen> {
        if !self.own() {
            bail!("The bots share this server's screen.");
        }
        if self.computer_use.access().is_none() {
            bail!("Turn on computer use to give the bots screens of their own.");
        }
        if !screens.contains_key(bot_id) {
            let started = self.start_screen(bot_id).await?;
            screens.insert(bot_id.to_string(), started);
        }
        screens.get_mut(bot_id).context("The bot's screen stopped as it started.")
    }

    async fn start_screen(&self, bot_id: &str) -> anyhow::Result<OwnScreen> {
        let mut number = self.number(bot_id).context("Every display the bots' screens take is taken.")?;
        if !display_is_free(number) {
            self.numbers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(bot_id);
            number = self.number(bot_id).context("Every display the bots' screens take is taken.")?;
        }
        let runtime = Runtime(runtime_of(&self.computer_use, number)?);
        let screen = self.screen_on(number, &runtime).await?;
        Ok(OwnScreen { driver: None, screen, runtime, activity: Arc::new(Activity::new()) })
    }

    #[cfg(target_os = "linux")]
    async fn screen_on(&self, number: u32, runtime: &Runtime) -> anyhow::Result<super::Screen> {
        if super::stand_in() {
            return Ok(super::Screen::default());
        }
        let screen = super::linux::own_screen(number, &runtime.0, self.computer_use.path()).await?;
        Ok(super::Screen {
            variables: screen.variables.clone(),
            own_display: screen.own_display.clone(),
            _kept: Some(screen),
        })
    }

    #[cfg(not(target_os = "linux"))]
    async fn screen_on(&self, _number: u32, _runtime: &Runtime) -> anyhow::Result<super::Screen> {
        Ok(super::Screen::default())
    }

    async fn shared_client(&self) -> anyhow::Result<Arc<Client>> {
        let access = self.computer_use.access().context("Computer use is off on this server.")?;
        let mut shared = self.shared.lock().await;
        if let Some((reached, client)) = shared.as_ref()
            && *reached == access
            && !client.closed()
        {
            return Ok(client.clone());
        }
        let client = Arc::new(Client::start(&access).await?);
        *shared = Some((access, client.clone()));
        Ok(client)
    }
}

/// What a client watching a bot's screen is shown, which stays up until this is dropped.
pub struct Watching {
    pub variables: Vec<(String, String)>,
    activity: Arc<Activity>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.activity.watchers.fetch_sub(1, Ordering::Relaxed);
        self.activity.touch();
    }
}

/// A bot's screen of its own. The driver stops before the screen.
struct OwnScreen {
    driver: Option<OwnDriver>,
    screen: super::Screen,
    runtime: Runtime,
    activity: Arc<Activity>,
}

struct Activity {
    used: std::sync::Mutex<Instant>,
    watchers: AtomicUsize,
}

impl Activity {
    fn new() -> Self {
        Self { used: std::sync::Mutex::new(Instant::now()), watchers: AtomicUsize::new(0) }
    }

    fn touch(&self) {
        *self.used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
    }

    fn since_used(&self) -> Duration {
        self.used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).elapsed()
    }
}

/// A driver that runs on a bot's screen, with the client its calls go through.
struct OwnDriver {
    /// The run of the server's driver it was started like, which it stops with.
    from: DriverAccess,
    client: Arc<Client>,
    _process: Child,
    /// It stops when its input ends.
    _input: Option<ChildStdin>,
}

impl OwnDriver {
    async fn start(
        computer_use: &ComputerUse,
        driver: &DriverAccess,
        bot_id: &str,
        runtime: &std::path::Path,
        screen: &[(String, String)],
    ) -> anyhow::Result<Self> {
        let socket = endpoint(runtime);
        let _ = std::fs::remove_file(&socket);
        let state = computer_use.folder.join("bots").join(bot_id);
        let variables: Vec<(String, String)> =
            computer_use.login.iter().chain(screen).cloned().chain(computer_use.driver_variables_in(&state)).collect();
        // What runs the driver's program, as the agents' MCP servers are run: before its `mcp`.
        let command = driver.command.clone();
        let before: Vec<String> = driver.arguments.iter().take_while(|argument| *argument != "mcp").cloned().collect();
        let mut process = crate::platform::command(&command)
            .args(&before)
            .args(serve_arguments(&socket, driver.answers_dialogs))
            .env_clear()
            .envs(variables.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("The bot's computer use driver couldn't be started.")?;
        let input = process.stdin.take();
        super::wait_for_endpoint(&socket, &mut process).await?;
        let arguments = [before, mcp_arguments(&socket)].concat();
        let reached = DriverAccess { command, arguments, variables, ..driver.clone() };
        let client = Arc::new(Client::start(&reached).await?);
        Ok(Self { from: driver.clone(), client, _process: process, _input: input })
    }
}

/// A connection to a driver's MCP server, which the bots' calls go through.
struct Client {
    service: RunningService<RoleClient, ()>,
    _process: Child,
}

impl Client {
    async fn start(access: &DriverAccess) -> anyhow::Result<Self> {
        let mut process = crate::platform::command(&access.command)
            .args(&access.arguments)
            .env_clear()
            .envs(access.variables.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("The computer use driver couldn't be reached.")?;
        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            bail!("The computer use driver couldn't be reached.");
        };
        let service = ().serve((output, input)).await.context("The computer use driver didn't answer.")?;
        Ok(Self { service, _process: process })
    }

    fn closed(&self) -> bool {
        self.service.is_transport_closed()
    }
}

/// The folder of the socket and the session bus of the bot's screen on display `number`.
fn runtime_of(computer_use: &ComputerUse, number: u32) -> anyhow::Result<std::path::PathBuf> {
    runtime_folder(&computer_use.folder.join(format!("display-{number}")))
}

#[cfg(target_os = "linux")]
fn display_is_free(number: u32) -> bool {
    super::linux::display_is_free(number)
}

#[cfg(not(target_os = "linux"))]
fn display_is_free(_number: u32) -> bool {
    true
}

/// The first display of `range` that no bot keeps and no X server takes.
fn free_display(range: RangeInclusive<u32>, kept: &HashSet<u32>, is_free: impl Fn(u32) -> bool) -> Option<u32> {
    range.into_iter().find(|number| !kept.contains(number) && is_free(*number))
}

/// The server's one screen, lent to one bot at a time.
#[derive(Default)]
struct Lease {
    held: std::sync::Mutex<Option<Hold>>,
    holder: watch::Sender<Option<String>>,
}

struct Hold {
    bot_id: String,
    used: Instant,
}

impl Lease {
    fn holder(&self) -> Option<String> {
        self.holder.borrow().clone()
    }

    fn changes(&self) -> watch::Receiver<Option<String>> {
        self.holder.subscribe()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Hold>> {
        self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes the screen for `bot_id`, once no other bot holds it or the one that does left it alone
    /// for `idle`. The bot that held it all the while, after `wait`.
    async fn take(&self, bot_id: &str, wait: Duration, idle: Duration) -> Result<(), String> {
        let deadline = Instant::now() + wait;
        let mut changes = self.holder.subscribe();
        loop {
            changes.borrow_and_update();
            let (holder, free_at) = {
                let mut held = self.lock();
                match held.as_ref() {
                    Some(hold) if hold.bot_id != bot_id && hold.used.elapsed() < idle => {
                        (hold.bot_id.clone(), hold.used + idle)
                    }
                    _ => {
                        *held = Some(Hold { bot_id: bot_id.to_string(), used: Instant::now() });
                        drop(held);
                        self.holder.send_if_modified(|holder| {
                            let changed = holder.as_deref() != Some(bot_id);
                            *holder = Some(bot_id.to_string());
                            changed
                        });
                        return Ok(());
                    }
                }
            };
            if Instant::now() >= deadline {
                return Err(holder);
            }
            tokio::select! {
                _ = changes.changed() => {}
                _ = tokio::time::sleep_until(free_at.min(deadline)) => {}
            }
        }
    }

    fn touch(&self, bot_id: &str) {
        if let Some(hold) = self.lock().as_mut().filter(|hold| hold.bot_id == bot_id) {
            hold.used = Instant::now();
        }
    }

    fn release(&self, bot_id: &str) {
        let mut held = self.lock();
        if held.as_ref().is_none_or(|hold| hold.bot_id != bot_id) {
            return;
        }
        *held = None;
        drop(held);
        self.holder.send_replace(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bots_display_is_the_first_no_bot_keeps_and_no_x_server_takes() {
        let kept = HashSet::from([100, 101]);
        assert_eq!(free_display(100..=105, &kept, |number| number != 102), Some(103));
        assert_eq!(free_display(100..=101, &kept, |_| true), None, "every display is kept");
        assert_eq!(free_display(100..=105, &HashSet::new(), |_| false), None, "every display is taken");
    }

    #[tokio::test(start_paused = true)]
    async fn the_screen_is_lent_to_one_bot_at_a_time_and_goes_to_the_next_once_given_back() {
        let lease = Arc::new(Lease::default());
        let changes = lease.changes();
        lease.take("atlas", WAITS, HELD_IDLE).await.unwrap();
        assert_eq!(lease.holder().as_deref(), Some("atlas"));
        assert!(changes.has_changed().unwrap());
        lease.take("atlas", WAITS, HELD_IDLE).await.expect("the bot that holds it uses it again at once");

        let waiting = {
            let lease = lease.clone();
            tokio::spawn(async move { lease.take("scout", WAITS, HELD_IDLE).await })
        };
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(!waiting.is_finished(), "another bot waits");
        lease.release("scout");
        assert_eq!(lease.holder().as_deref(), Some("atlas"), "only the bot that holds it gives it back");
        lease.release("atlas");
        waiting.await.unwrap().unwrap();
        assert_eq!(lease.holder().as_deref(), Some("scout"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_bot_that_waits_too_long_hears_who_holds_the_screen_and_one_left_alone_is_taken() {
        let lease = Lease::default();
        lease.take("atlas", WAITS, HELD_IDLE).await.unwrap();
        let started = Instant::now();
        let held = lease.take("scout", Duration::from_secs(60), HELD_IDLE).await;
        assert_eq!(held, Err("atlas".to_string()));
        assert_eq!(started.elapsed(), Duration::from_secs(60));

        lease.touch("atlas");
        let started = Instant::now();
        lease.take("scout", WAITS, HELD_IDLE).await.expect("a bot that left the screen alone lets it go");
        assert_eq!(started.elapsed(), HELD_IDLE);
        assert_eq!(lease.holder().as_deref(), Some("scout"));
    }
}
