//! The gateway's state: its accounts, where its threads are, and what it keeps on the
//! volume. Everything that reads or changes an account goes through here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use anyhow::Context;
use motile_protocol::gateway_wire::{AccountChange, AccountStatus, Capture, GatewayAccount, GatewayState};
use motile_protocol::wire::{Agent, AgentLimits};
use motile_protocol::{now, resets};

use crate::accounts::{Account, Tokens};
use crate::config::Upstreams;
use crate::limits::{self, Reading};
use crate::mcp::McpServers;
use crate::oauth::{self, RenewError, SignIns, Signed};
use crate::pricing::{self, Prices};
use crate::router::{self, Evidence, Facts, Moved, Placing, Router, ThreadKey};
use crate::seal::Seal;
use crate::store::{Captured, Record, Store};

/// An account's tokens are renewed when they expire within this.
const RENEW_BEFORE: f64 = 10.0 * 60.0;
const RENEW_CHECK: Duration = Duration::from_secs(60);
/// How often every account's usage page is read, however busy the account is: responses only carry
/// some of its windows, and none of its resets.
const POLL_EVERY: f64 = 120.0;
const POLL_CHECK: Duration = Duration::from_secs(30);
const PRICES_EVERY: Duration = Duration::from_secs(86400);
const TIDY_EVERY: Duration = Duration::from_secs(600);
const PRUNE_SLOW: Duration = Duration::from_secs(1);
/// A reading of an account whose windows didn't change is kept at most this often.
const READING_EVERY: f64 = 300.0;
const CAPTURE_LASTS: f64 = 24.0 * 3600.0;
/// Codex's prompt cache outlives a pause this long, by OpenAI's account of it.
pub const CODEX_CACHE: f64 = 30.0 * 60.0;
/// Claude's, unless a request asks for an hour.
pub const CLAUDE_CACHE: f64 = 5.0 * 60.0;
pub const CLAUDE_LONG_CACHE: f64 = 3600.0;
const CAPTURE: &str = "capture";
const ACCOUNT_NAME: &str = "Gateway";
/// The ChatGPT backend's list of the account's limit resets.
const CODEX_RESETS: &str = "/wham/rate-limit-reset-credits";

/// What a thread's request asks of `Gateway::choose`.
pub struct Asked<'a> {
    pub agent: Agent,
    pub model: Option<&'a str>,
    pub cache_lifetime: f64,
    /// The account the thread is pinned to.
    pub pin: Option<&'a str>,
}

pub struct Gateway {
    pub store: Store,
    pub(crate) seal: Seal,
    pub upstreams: Upstreams,
    pub http: reqwest::Client,
    accounts: RwLock<Vec<Account>>,
    /// One renewal at a time: a refresh token works once.
    renewing: tokio::sync::Mutex<()>,
    router: Mutex<Router>,
    pub sign_ins: SignIns,
    prices: RwLock<Prices>,
    capture: Mutex<(Capture, Option<f64>)>,
    data_dir: PathBuf,
    pub mcp_servers: McpServers,
    /// The version of Claude Code whose requests came last, which Claude is told the gateway's own are.
    claude_code: Mutex<Option<String>>,
}

impl Gateway {
    pub fn open(data_dir: PathBuf, device_key: &[u8; 32], upstreams: Upstreams) -> anyhow::Result<Arc<Self>> {
        std::fs::create_dir_all(&data_dir)?;
        let database = data_dir.join("gateway.sqlite");
        if !database.exists() {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::rename(
                    data_dir.join(format!("proxy.sqlite{suffix}")),
                    data_dir.join(format!("gateway.sqlite{suffix}")),
                );
            }
        }
        let store = Store::open(&database).context("The gateway's database couldn't be opened.")?;
        let seal = Seal::new(device_key);
        let accounts = store.accounts(&seal)?;
        let mcp_servers = McpServers::new(store.mcp_servers(&seal)?);
        let capture = store.setting(CAPTURE).unwrap_or((Capture::Off, None));
        let prices = pricing::read_kept(&data_dir.join("prices.json")).unwrap_or_default();
        let http = reqwest::Client::builder()
            .user_agent(concat!("Motile/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(600))
            .build()?;
        let gateway = Self {
            store,
            seal,
            upstreams,
            http,
            accounts: RwLock::new(accounts),
            renewing: tokio::sync::Mutex::new(()),
            router: Mutex::default(),
            sign_ins: SignIns::default(),
            prices: RwLock::new(prices),
            capture: Mutex::new(capture),
            data_dir,
            mcp_servers,
            claude_code: Mutex::default(),
        };
        gateway.pick_threads_up(now());
        Ok(Arc::new(gateway))
    }

    /// Puts the threads of the last days back where the log says they were.
    fn pick_threads_up(&self, now: f64) {
        let replayed = match self.store.replay(now - 7.0 * 86400.0) {
            Ok(replayed) => replayed,
            Err(error) => return tracing::warn!("couldn't read the log back: {error:#}"),
        };
        let mut router = self.router();
        for request in replayed {
            let key = ThreadKey { server: request.server, thread: request.thread };
            let lifetime = match request.agent {
                Agent::Claude => CLAUDE_LONG_CACHE,
                Agent::Codex => CODEX_CACHE,
                Agent::Antigravity | Agent::OpenCode => unreachable!("{}", not_proxied(request.agent)),
            };
            router.touch(&key, request.agent, request.model.as_deref(), lifetime, request.at);
            if let Some(account) = &request.account {
                router.assign(&key, account, 0.0, request.at);
            }
            router.mark(&key, request.at);
            router.spent(&key, request.cost, request.finished_at);
            router.tidy(request.at);
        }
        router.tidy(now);
    }

    fn router(&self) -> MutexGuard<'_, Router> {
        self.router.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_prices(&self, prices: Prices) {
        *self.prices.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = prices;
    }

    pub fn cost(&self, spent: &crate::usage::Spent) -> f64 {
        self.prices.read().unwrap_or_else(|poisoned| poisoned.into_inner()).cost(spent)
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.accounts.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    pub fn account(&self, id: &str) -> Option<Account> {
        self.accounts().into_iter().find(|account| account.id == id)
    }

    /// Changes an account and keeps the change.
    fn change(&self, id: &str, change: impl FnOnce(&mut Account)) -> Option<Account> {
        let changed = {
            let mut accounts = self.accounts.write().unwrap_or_else(|poisoned| poisoned.into_inner());
            let account = accounts.iter_mut().find(|account| account.id == id)?;
            change(account);
            account.clone()
        };
        self.keep_account(id);
        Some(changed)
    }

    /// Writes the account as it is when its turn comes, never while its list is held.
    fn keep_account(&self, id: &str) {
        if let Err(error) = self.store.save_account(id, || self.account(id), &self.seal) {
            tracing::warn!("couldn't keep a change to an account: {error:#}");
        }
    }

    /// Adds an account that signed in, or gives one already there its new tokens.
    pub fn signed_in(&self, signed: Signed) -> Account {
        let now = now();
        let mut accounts = self.accounts.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let index = accounts.iter().position(|account| account.id == signed.id && account.agent == signed.agent);
        let account = match index {
            Some(index) => {
                let account = &mut accounts[index];
                account.tokens = signed.tokens;
                account.email = signed.email.or(account.email.take());
                account.plan = signed.plan.or(account.plan.take());
                account.status = AccountStatus::Ready;
                account.clone()
            }
            None => {
                let name = signed.email.clone().unwrap_or_else(|| agent_title(signed.agent).to_string());
                let account = Account {
                    id: signed.id,
                    agent: signed.agent,
                    name,
                    email: signed.email,
                    plan: signed.plan,
                    priority: 0,
                    enabled: true,
                    status: AccountStatus::Ready,
                    tokens: signed.tokens,
                    windows: vec![],
                    read_at: None,
                    polled_at: None,
                    resets: vec![],
                    created_at: now,
                };
                accounts.push(account.clone());
                account
            }
        };
        drop(accounts);
        self.keep_account(&account.id);
        account
    }

    pub fn update_account(&self, id: &str, change: AccountChange) -> anyhow::Result<()> {
        let changed = self.change(id, |account| match change {
            AccountChange::Name { name } => account.name = name.trim().to_string(),
            AccountChange::Priority { priority } => account.priority = priority,
            AccountChange::Enabled { enabled } => account.enabled = enabled,
        });
        changed.map(|_| ()).context("There is no such account.")
    }

    pub fn remove_account(&self, id: &str) -> anyhow::Result<()> {
        self.accounts.write().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|account| account.id != id);
        self.store.save_account(id, || self.account(id), &self.seal)
    }

    pub fn set_capture(&self, capture: Capture) -> anyhow::Result<()> {
        let until = (capture != Capture::Off).then(|| now() + CAPTURE_LASTS);
        *self.capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = (capture, until);
        self.keep_capture()
    }

    /// Writes the capture as it is when its turn comes, so that writes that cross each other never keep
    /// an older one.
    fn keep_capture(&self) -> anyhow::Result<()> {
        self.store.set_setting(CAPTURE, || self.capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone())
    }

    /// Whether a request of the thread is captured in full; counts it against `Next`.
    pub fn capturing(&self, server: &str, thread: &str) -> bool {
        let mut capture = self.capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = capture.clone();
        if capture.1.is_some_and(|until| until < now()) {
            *capture = (Capture::Off, None);
        }
        let captured = match &mut capture.0 {
            Capture::Off => false,
            Capture::Thread { server: of, thread: which } => of == server && which == thread,
            Capture::Next { left } => {
                *left = left.saturating_sub(1);
                true
            }
        };
        if capture.0 == (Capture::Next { left: 0 }) {
            *capture = (Capture::Off, None);
        }
        let changed = *capture != before;
        drop(capture);
        if changed && let Err(error) = self.keep_capture() {
            tracing::warn!("couldn't keep the capture: {error:#}");
        }
        captured
    }

    /// The account the thread's request goes to: the one it is pinned to, or its own while it can take
    /// it, else the first by the rank, leaving out those `tried` already.
    pub fn choose(&self, key: &ThreadKey, request: Asked, tried: &[String], now: f64) -> Option<Account> {
        let Asked { agent, model, cache_lifetime, pin } = request;
        let accounts = self.accounts();
        let open =
            |account: &&Account| account.agent == agent && account.available(now) && !tried.contains(&account.id);
        if let Some(pin) = pin {
            return self.pinned(
                accounts.iter().filter(open).find(|account| account.id == pin)?,
                key,
                model,
                cache_lifetime,
                now,
            );
        }
        let current = {
            let mut router = self.router();
            router.touch(key, agent, model, cache_lifetime, now);
            let thread = router.thread(key)?;
            let current = thread.account.clone();
            let stays = current.as_ref().filter(|_| !thread.cache_lapsed(now));
            if let Some(account) = stays.and_then(|id| accounts.iter().filter(open).find(|account| &account.id == id)) {
                router.mark(key, now);
                return Some(account.clone());
            }
            current
        };
        let order = self.rank(&accounts, agent, model, current.as_deref(), tried, now);
        let account = accounts.into_iter().find(|account| Some(&account.id) == order.first())?;
        let mut router = self.router();
        let expected = router.expected(agent, model);
        router.assign(key, &account.id, expected, now);
        router.mark(key, now);
        let moved = current.is_some_and(|current| current != account.id);
        if moved && let Some(thread) = router.thread_mut(key) {
            thread.moved = Moved::Pending;
        }
        Some(account)
    }

    /// Keeps a pinned thread on its account, which counts what it is expected to spend there.
    fn pinned(
        &self,
        account: &Account,
        key: &ThreadKey,
        model: Option<&str>,
        cache_lifetime: f64,
        now: f64,
    ) -> Option<Account> {
        let mut router = self.router();
        router.touch(key, account.agent, model, cache_lifetime, now);
        let current = router.thread(key).and_then(|thread| thread.account.clone());
        if current.as_deref() != Some(account.id.as_str()) {
            let expected = router.expected(account.agent, model);
            router.assign(key, &account.id, expected, now);
        }
        router.mark(key, now);
        Some(account.clone())
    }

    /// The available accounts of the agent, the one a thread should start on first.
    fn rank(
        &self,
        accounts: &[Account],
        agent: Agent,
        model: Option<&str>,
        current: Option<&str>,
        tried: &[String],
        now: f64,
    ) -> Vec<String> {
        let of_agent: Vec<&Account> = accounts.iter().filter(|account| account.agent == agent).collect();
        let facts: Vec<Facts> = of_agent.iter().map(|account| self.facts(account, now)).collect();
        let open: Vec<usize> = (0..of_agent.len())
            .filter(|index| of_agent[*index].available(now) && !tried.contains(&of_agent[*index].id))
            .collect();
        let router = self.router();
        let placing = Placing { agent, model, current, expected: router.expected(agent, model), now };
        let candidates = router::candidates(
            &router,
            &open.iter().map(|index| facts[*index].clone()).collect::<Vec<_>>(),
            &facts,
            &placing,
        );
        let horizon = router.horizon();
        motile_protocol::select::rank(&candidates, now, horizon)
            .into_iter()
            .map(|index| of_agent[open[index]].id.clone())
            .collect()
    }

    fn facts<'a>(&self, account: &'a Account, now: f64) -> Facts<'a> {
        let since = now - router::EVIDENCE;
        let readings = self.store.readings(&account.id, since).unwrap_or_default();
        let costs = self.store.costs(&account.id, since).unwrap_or_default();
        let evidence: HashMap<String, Evidence> = account
            .windows
            .iter()
            .map(|window| (window.label.clone(), Evidence::read(&readings, &costs, &window.label)))
            .collect();
        Facts {
            id: &account.id,
            plan: account.plan.as_deref(),
            priority: account.priority,
            windows: &account.windows,
            read_at: account.read_at,
            reset_credits: account.usable_resets(),
            evidence,
        }
    }

    /// Whether another account than `except` could take the thread's next request.
    pub fn has_other(&self, agent: Agent, except: &str, now: f64) -> bool {
        self.accounts().iter().any(|account| account.agent == agent && account.id != except && account.available(now))
    }

    /// How many of the request's input items came from another account than the thread's own: all of
    /// them on its first request after a move, as many as that one had after it.
    pub fn moved_items(&self, key: &ThreadKey, items: usize) -> Option<usize> {
        let mut router = self.router();
        let thread = router.thread_mut(key)?;
        match thread.moved {
            Moved::Never => None,
            Moved::Pending => {
                thread.moved = Moved::Items(items);
                Some(items)
            }
            Moved::Items(before) => Some(before),
        }
    }

    pub fn observe(&self, id: &str, reading: &Reading, now: f64) {
        let mut stored = None;
        self.change(id, |account| {
            let before = account.windows.clone();
            let stale = account.read_at.is_none_or(|at| now - at >= READING_EVERY);
            account.read(reading, now);
            if stale || !same_use(&before, &account.windows) {
                stored = Some(account.windows.clone());
            }
        });
        if let Some(windows) = stored
            && let Err(error) = self.store.add_reading(id, now, &windows)
        {
            tracing::warn!("couldn't keep a reading: {error:#}");
        }
    }

    pub fn rest(&self, id: &str, until: f64) {
        tracing::info!(account = id, until, "an account reached its limit and rests");
        self.change(id, |account| account.status = AccountStatus::Resting { until: Some(until) });
    }

    pub fn sign_in_again(&self, id: &str) {
        tracing::warn!(account = id, "an account's tokens stopped working; it has to be signed in again");
        self.change(id, |account| account.status = AccountStatus::SignInAgain);
    }

    /// The account's tokens, renewed first if they are about to expire.
    pub async fn tokens(&self, id: &str) -> Option<Tokens> {
        let account = self.account(id)?;
        if account.tokens.expires_at - now() > RENEW_BEFORE {
            return Some(account.tokens);
        }
        self.renew(id, &account.tokens.access).await
    }

    /// Renews the account's tokens, unless another renewal already replaced `stale`. An account whose
    /// refresh token was refused has to be signed in again.
    pub async fn renew(&self, id: &str, stale: &str) -> Option<Tokens> {
        let _renewing = self.renewing.lock().await;
        let account = self.account(id)?;
        if account.tokens.access != stale {
            return Some(account.tokens);
        }
        match oauth::renew(&self.http, &self.upstreams, account.agent, &account.tokens).await {
            Ok(renewed) => {
                let tokens = renewed.tokens.clone();
                self.change(id, |account| {
                    account.tokens = renewed.tokens;
                    account.plan = renewed.plan.or(account.plan.take());
                    if account.status == AccountStatus::SignInAgain {
                        account.status = AccountStatus::Ready;
                    }
                });
                tracing::info!(account = id, "renewed an account's tokens");
                Some(tokens)
            }
            Err(RenewError::Dead) => {
                self.sign_in_again(id);
                None
            }
            Err(RenewError::Failed(error)) => {
                tracing::warn!(account = id, "couldn't renew an account's tokens: {error:#}");
                None
            }
        }
    }

    pub fn record(&self, key: &ThreadKey, record: Record, captured: Option<Captured>) {
        self.router().spent(key, record.cost, record.finished_at);
        if let Err(error) = self.store.record(&record, captured.as_ref()) {
            tracing::warn!("couldn't log a request: {error:#}");
        }
    }

    pub fn state(&self) -> GatewayState {
        let now = now();
        let accounts = self.accounts();
        let next: Vec<String> = [Agent::Claude, Agent::Codex]
            .into_iter()
            .filter_map(|agent| self.rank(&accounts, agent, None, None, &[], now).into_iter().next())
            .collect();
        let router = self.router();
        let accounts: Vec<GatewayAccount> = accounts
            .into_iter()
            .map(|account| GatewayAccount {
                threads: router.working(&account.id, now),
                next: next.contains(&account.id),
                status: account.status(now),
                id: account.id,
                agent: account.agent,
                name: account.name,
                email: account.email,
                plan: account.plan,
                priority: account.priority,
                enabled: account.enabled,
                reset_credits: account.resets.iter().map(|reset| reset.left).sum(),
                windows: account.windows,
                resets: account.resets,
            })
            .collect();
        drop(router);
        let (capture, capture_until) = self.capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let log_head = self.store.log_head().unwrap_or_default();
        GatewayState {
            version: env!("CARGO_PKG_VERSION").to_string(),
            accounts,
            capture,
            capture_until,
            log_head,
            mcp_servers: Some(self.mcp_servers.views()),
            calls_head: self.store.calls_head().unwrap_or_default(),
        }
    }

    /// The account a new thread of the agent starts on, or the one that rests the shortest while when
    /// none can take one, and whether one can.
    fn pool_account(&self, agent: Agent) -> Option<(Account, bool)> {
        let accounts = self.accounts();
        let first = self.rank(&accounts, agent, None, None, &[], now()).into_iter().next();
        if let Some(account) = first.and_then(|id| accounts.iter().find(|account| account.id == id)) {
            return Some((account.clone(), true));
        }
        let usable = accounts.iter().filter(|account| account.agent == agent && account.enabled);
        usable.min_by(|a, b| rest_end(a).total_cmp(&rest_end(b))).map(|account| (account.clone(), false))
    }

    /// The limits of the account a new thread of the agent starts on, or of the account that rests the
    /// shortest while when none can take one.
    pub fn pool(&self, agent: Agent) -> Option<AgentLimits> {
        let (account, ranked) = self.pool_account(agent)?;
        let error = (!ranked)
            .then(|| format!("Every {} account of your gateway is at its limit or signed out.", agent_title(agent)));
        Some(AgentLimits {
            agent,
            account_name: ACCOUNT_NAME.to_string(),
            account: account.email.clone(),
            plan: account.plan.clone(),
            windows: account.windows.clone(),
            resets: account.resets.clone(),
            error,
            next_account: Some(account.name.clone()),
        })
    }

    pub fn start_background(self: &Arc<Self>, fetch_prices: bool) {
        let gateway = self.clone();
        tokio::spawn(async move {
            loop {
                gateway.renew_expiring().await;
                tokio::time::sleep(RENEW_CHECK).await;
            }
        });
        let gateway = self.clone();
        tokio::spawn(async move {
            loop {
                gateway.poll_due().await;
                tokio::time::sleep(POLL_CHECK).await;
            }
        });
        let gateway = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(TIDY_EVERY).await;
                let now = now();
                gateway.router().tidy(now);
                let pruning = gateway.clone();
                let started = Instant::now();
                match tokio::task::spawn_blocking(move || pruning.store.prune(now)).await {
                    Ok(Err(error)) => tracing::warn!("couldn't prune the log: {error:#}"),
                    Err(error) => tracing::warn!("pruning the log failed: {error}"),
                    Ok(Ok(())) if started.elapsed() > PRUNE_SLOW => {
                        tracing::warn!(took_ms = started.elapsed().as_millis() as u64, "pruned the log slowly");
                    }
                    Ok(Ok(())) => {}
                }
            }
        });
        if !fetch_prices {
            return;
        }
        let gateway = self.clone();
        tokio::spawn(async move {
            loop {
                match pricing::fetch(&gateway.http, &gateway.upstreams.prices).await {
                    Ok(prices) => {
                        pricing::keep(&gateway.data_dir.join("prices.json"), &prices);
                        gateway.set_prices(prices);
                    }
                    Err(error) => tracing::warn!("couldn't fetch the price list: {error:#}"),
                }
                tokio::time::sleep(PRICES_EVERY).await;
            }
        });
    }

    async fn renew_expiring(&self) {
        let now = now();
        let expiring = self.accounts().into_iter().filter(|account| {
            account.status != AccountStatus::SignInAgain && account.tokens.expires_at - now < RENEW_BEFORE
        });
        for account in expiring {
            let _ = self.renew(&account.id, &account.tokens.access).await;
        }
    }

    /// Reads the usage page of every account whose page wasn't read lately.
    async fn poll_due(&self) {
        let now = now();
        let due = self.accounts().into_iter().filter(|account| {
            account.enabled
                && account.status != AccountStatus::SignInAgain
                && account.polled_at.is_none_or(|at| now - at >= POLL_EVERY)
        });
        for account in due {
            self.change(&account.id, |account| account.polled_at = Some(now));
            if let Err(error) = self.poll(&account).await {
                tracing::warn!(account = account.id, "couldn't read an account's limits: {error:#}");
            }
        }
    }

    /// Asks every account's usage page for its limits and resets at once.
    pub async fn read_limits(&self) {
        let usable = self
            .accounts()
            .into_iter()
            .filter(|account| account.enabled && account.status != AccountStatus::SignInAgain);
        let polls = usable.map(|account| async move {
            if let Err(error) = self.poll(&account).await {
                tracing::debug!(account = account.id, "couldn't read an account's limits: {error:#}");
            }
        });
        futures_util::future::join_all(polls).await;
    }

    /// Asks the agent's usage page what the account has used, and which limit resets it has.
    pub async fn poll(&self, account: &Account) -> anyhow::Result<()> {
        let Some(tokens) = self.tokens(&account.id).await else { return Ok(()) };
        let path = match account.agent {
            Agent::Claude => format!("/api/oauth/usage?{}", resets::CLAUDE_USAGE_QUERY),
            Agent::Codex => "/wham/usage".to_string(),
            Agent::Antigravity | Agent::OpenCode => anyhow::bail!(not_proxied(account.agent)),
        };
        let usage = self.ask(account, &tokens, reqwest::Method::GET, &path, None).await?;
        let now = now();
        match account.agent {
            Agent::Claude => self.observe(&account.id, &limits::from_claude_usage(&usage, now), now),
            Agent::Codex => {
                let (mut reading, plan) = limits::from_codex_usage(&usage);
                if reading.resets.as_ref().is_some_and(|resets| !resets.is_empty()) {
                    let listed = self.ask(account, &tokens, reqwest::Method::GET, CODEX_RESETS, None).await;
                    match listed {
                        Ok(listed) => reading.resets = Some(resets::codex(&listed)),
                        Err(error) => tracing::debug!(account = account.id, "couldn't list its resets: {error:#}"),
                    }
                }
                self.observe(&account.id, &reading, now);
                if plan.is_some() {
                    self.change(&account.id, |account| account.plan = plan);
                }
            }
            Agent::Antigravity | Agent::OpenCode => unreachable!("{}", not_proxied(account.agent)),
        }
        Ok(())
    }

    /// Spends one of the account's limit resets, then reads its limits again. One that rested at its
    /// limit takes threads again.
    pub async fn use_reset(&self, id: &str, reset: &str) -> anyhow::Result<()> {
        let account = self.account(id).context("There is no such account.")?;
        let held = account.resets.iter().find(|held| held.id == reset);
        anyhow::ensure!(held.is_some_and(|held| held.left > 0), "This account no longer has that reset.");
        let tokens = self.tokens(id).await.context("Sign in to this account again to use its resets.")?;
        let request = uuid::Uuid::new_v4().to_string();
        let used = match account.agent {
            Agent::Claude => {
                let organization = id.rsplit('/').next().unwrap_or(id);
                let path = format!("/api/organizations/{organization}/reset_rate_limits");
                let body = resets::claude_claim(reset, &request);
                let answer = self.ask(&account, &tokens, reqwest::Method::POST, &path, Some(body)).await?;
                resets::claude_claimed(&answer).map(|()| Some(limits::claude_cleared(&answer)))
            }
            Agent::Codex => {
                let body = resets::codex_consume(reset, &request);
                let path = format!("{CODEX_RESETS}/consume");
                let answer = self.ask(&account, &tokens, reqwest::Method::POST, &path, Some(body)).await?;
                resets::codex_consumed(answer["code"].as_str().unwrap_or_default()).map(|()| None)
            }
            Agent::Antigravity | Agent::OpenCode => anyhow::bail!(not_proxied(account.agent)),
        };
        // What it refilled shows as refilled at once, as Claude Code shows it, whether or not the usage
        // page can be read right after.
        if let Ok(cleared) = &used {
            tracing::info!(account = id, "used a limit reset");
            self.change(id, |account| {
                let refilled = account
                    .windows
                    .iter_mut()
                    .filter(|window| cleared.as_ref().is_none_or(|cleared| cleared.contains(&window.label.as_str())));
                refilled.for_each(|window| window.used_percent = 0.0);
                if matches!(account.status, AccountStatus::Resting { .. }) {
                    account.status = AccountStatus::Ready;
                }
            });
        }
        if let Err(error) = self.poll(&account).await {
            tracing::warn!(account = id, "couldn't read its limits after a reset: {error:#}");
        }
        used.map(|_| ()).map_err(anyhow::Error::msg)
    }

    /// The account a server's reset is for: the one its threads are pinned to, or else the one whose
    /// limits its Gateway account shows.
    pub fn reset_account(&self, agent: Agent, pinned: Option<&str>) -> Option<String> {
        match pinned {
            Some(pinned) => Some(pinned.to_string()),
            None => self.pool_account(agent).map(|(account, _)| account.id),
        }
    }

    /// Notes the version of Claude Code that sent a thread's request.
    pub fn saw_claude_code(&self, user_agent: &str) {
        let Some(version) = resets::claude_code_version(user_agent) else { return };
        *self.claude_code.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(version.to_string());
    }

    /// The agent's backend's JSON answer to a request of the account's.
    async fn ask(
        &self,
        account: &Account,
        tokens: &Tokens,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> anyhow::Result<serde_json::Value> {
        let request = match account.agent {
            Agent::Claude => {
                let version = self.claude_code.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                let request = self
                    .http
                    .request(method, format!("{}{path}", self.upstreams.anthropic))
                    .header("anthropic-beta", oauth::CLAUDE_OAUTH_BETA);
                resets::claude_code_headers(version.as_deref())
                    .into_iter()
                    .fold(request, |request, (name, value)| request.header(name, value))
            }
            Agent::Codex => self
                .http
                .request(method, format!("{}{path}", self.upstreams.chatgpt))
                .header("chatgpt-account-id", tokens.chatgpt_account.clone().unwrap_or_default()),
            Agent::Antigravity | Agent::OpenCode => anyhow::bail!(not_proxied(account.agent)),
        };
        let request = match body {
            Some(body) => request.json(&body),
            None => request,
        };
        let response = request.bearer_auth(&tokens.access).timeout(Duration::from_secs(25)).send().await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let _ = self.renew(&account.id, &tokens.access).await;
            anyhow::bail!("Its token was refused. Try again in a moment.");
        }
        if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            anyhow::bail!("{} is turning requests away for now. Try again in a moment.", agent_title(account.agent));
        }
        Ok(response.error_for_status()?.json().await?)
    }
}

fn same_use(before: &[motile_protocol::wire::LimitWindow], after: &[motile_protocol::wire::LimitWindow]) -> bool {
    before.len() == after.len()
        && before
            .iter()
            .zip(after)
            .all(|(a, b)| a.label == b.label && a.used_percent == b.used_percent && a.resets_at == b.resets_at)
}

fn rest_end(account: &Account) -> f64 {
    match account.status {
        AccountStatus::Resting { until } => until.unwrap_or(0.0),
        AccountStatus::SignInAgain => f64::INFINITY,
        AccountStatus::Ready => 0.0,
    }
}

pub fn agent_title(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude",
        Agent::Codex => "Codex",
        Agent::Antigravity => "Antigravity",
        Agent::OpenCode => "OpenCode",
    }
}

/// Why the gateway refuses every request that names the agent. Google suspends the accounts whose
/// Antigravity sign-in is passed through a proxy, and OpenCode signs in to its providers itself.
pub fn not_proxied(agent: Agent) -> &'static str {
    match agent {
        Agent::OpenCode => "Your gateway doesn't serve OpenCode, which signs in to its providers on your server.",
        _ => "Your gateway doesn't serve Antigravity: Google allows it only through its own sign-in on your server.",
    }
}
