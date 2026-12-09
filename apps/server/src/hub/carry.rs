//! What the threads and the hub hold, as an update in place carries it to the new program, and
//! taking it up there.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::bail;
use motile_protocol::wire::{Activity, Actor, Agent, ContextUsed, Item, ItemKind, Queued, SkillMention, ToolStatus};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use super::driver::{Carried, Driver, Order};
use super::{Hub, Live, RESTING_PROCESS_STAYS, Run, Seen, StartedTurn};
use crate::activity::Tally;
use crate::agents::Background;
use crate::cutover::reaper;
use crate::mcp::McpAccess;

/// A turn that was to start while the server was frozen, which starts once it goes on.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) enum Deferred {
    Turn(String),
    Agent { prompt: String, retried: bool },
}

#[derive(Serialize, Deserialize)]
pub(super) struct CarriedTurn {
    prompt_id: String,
    prompt: String,
    message_seq: u64,
    retried: bool,
    accepted: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct CarriedRun {
    process_id: u32,
    started_ago_ms: u64,
    interrupted: bool,
    received_result: bool,
    resting_ago_ms: Option<u64>,
    takes_input: bool,
    background: Background,
    turn_id: Option<String>,
    mcp: Option<McpAccess>,
    instructed: bool,
    stale: bool,
    signed_out: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct CarriedThread {
    id: String,
    session_id: Option<String>,
    open: HashMap<String, Item>,
    held: HashMap<String, String>,
    last_delivery_ago_ms: Option<u64>,
    activity: Activity,
    parent: Option<String>,
    run: Option<CarriedRun>,
    ended: Option<String>,
    stopped_by: Actor,
    moved_by: Actor,
    queued: Vec<Queued>,
    given: Vec<Queued>,
    title_needs_refinement: bool,
    cost_usd: Option<f64>,
    last_message_seq: Option<u64>,
    turn: Option<CarriedTurn>,
    retry: Option<String>,
    fork_from: Option<String>,
    mcp_token: Option<String>,
    session_model: Option<String>,
    handoff_item: Option<String>,
    skills: Vec<SkillMention>,
    told_ask: Option<String>,
    told_limit: bool,
    limited_ago_ms: Option<u64>,
    context: Option<ContextUsed>,
    tools: Option<u64>,
    move_after_turn: Option<String>,
    tally: Option<Tally>,
    deferred: Option<Deferred>,
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct CarriedSeen {
    checks_running: bool,
    failing: HashSet<String>,
    conflicting: bool,
    said: HashSet<String>,
}

/// The threads, locked from the moment they were carried.
pub struct Held(#[allow(dead_code)] Vec<tokio::sync::OwnedMutexGuard<Live>>);

/// Everything the hub holds that isn't on disk.
#[derive(Serialize, Deserialize, Default)]
pub struct CarriedHub {
    threads: Vec<CarriedThread>,
    drivers: Vec<Carried>,
    /// The hashes of the agents' tokens, by thread.
    tokens: Vec<(String, String)>,
    started: Vec<(String, String, String)>,
    watched: Vec<(String, CarriedSeen)>,
    tunnel: CarriedTunnel,
    linear: Option<(String, String)>,
    ricrac: Option<(String, String)>,
}

/// The gateway's pins, the accounts that answered and the limits' resets, until the new program
/// serves the way to the gateway.
#[derive(Serialize, Deserialize, Default)]
pub struct CarriedTunnel {
    pins: HashMap<String, String>,
    placed: HashMap<String, String>,
    limit_resets: HashMap<String, f64>,
    /// The gateway's MCP servers, which the agents started before it lists them again are given.
    #[serde(default)]
    mcp_servers: Vec<String>,
}

impl CarriedTunnel {
    /// Takes up the tunnel's state, and answers with the gateway's MCP servers.
    pub(super) fn adopt_into(self, tunnel: &crate::gateway::Tunnel) -> Vec<String> {
        tunnel.adopt(self.pins, self.placed, self.limit_resets);
        self.mcp_servers
    }
}

impl CarriedHub {
    pub fn thread_ids(&self) -> HashSet<String> {
        self.threads.iter().map(|thread| thread.id.clone()).collect()
    }

    /// The files the new program takes over.
    pub fn fds(&self) -> Vec<RawFd> {
        self.drivers.iter().flat_map(Carried::fds).collect()
    }
}

fn ago(at: Instant) -> u64 {
    at.elapsed().as_millis() as u64
}

fn since(ago_ms: u64) -> Instant {
    Instant::now().checked_sub(Duration::from_millis(ago_ms)).unwrap_or_else(Instant::now)
}

impl Hub {
    fn order_drivers(&self) -> Vec<(u32, mpsc::UnboundedSender<Order>)> {
        self.drivers().iter().map(|(pid, orders)| (*pid, orders.clone())).collect()
    }

    /// Stops every driver between two lines and waits until no turn is being ended. `false` when
    /// that took longer than `within`.
    pub(crate) async fn park(&self, within: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        let mut parked: HashSet<u32> = HashSet::new();
        loop {
            let unparked: Vec<_> = self.order_drivers().into_iter().filter(|(pid, _)| !parked.contains(pid)).collect();
            let finishing = self.finishing.load(Ordering::SeqCst);
            if unparked.is_empty() && finishing == 0 {
                return true;
            }
            for (pid, orders) in unparked {
                let (said, heard) = oneshot::channel();
                if orders.send(Order::Park(said)).is_err() {
                    continue;
                }
                match tokio::time::timeout_at(deadline, heard).await {
                    Ok(Ok(())) => {
                        parked.insert(pid);
                    }
                    Ok(Err(_)) => {}
                    Err(_) => return false,
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Lets the drivers go on: the update was given up, or the new program took them over.
    pub(crate) fn resume_drivers(&self) {
        for (_, orders) in self.order_drivers() {
            let _ = orders.send(Order::Resume);
        }
    }

    /// Waits for the parents to hear of their agents.
    pub(crate) async fn settle(&self, within: Duration) -> anyhow::Result<()> {
        let deadline = Instant::now() + within;
        while self.children_pending.load(Ordering::SeqCst) > 0 {
            if Instant::now() >= deadline {
                bail!("The agents' parents are still being told of them.");
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Ok(())
    }

    /// Everything the hub holds, from its threads and its parked drivers. The threads are locked
    /// first and stay locked until the new program starts, so that nothing changes them or writes
    /// to an agent once it is carried. Fails when a thread holds what can't be carried.
    pub(crate) async fn carry(&self) -> anyhow::Result<(CarriedHub, Held)> {
        let mut held = self.every_thread().await;
        for live in &mut held {
            let live = &mut **live;
            let id = &live.stored.thread.id;
            if live.preparing.is_some() {
                bail!("The folder of thread {id} is being prepared.");
            }
            if !live.server_asks.is_empty() {
                bail!("Thread {id} waits for the user's approval of what the server asks.");
            }
            if live.moving {
                bail!("Thread {id} is moving to another server.");
            }
            live.flush(&self.store)?;
            live.save_queued(&self.store)?;
            self.store.save_thread(&live.stored)?;
        }
        let mut drivers = Vec::new();
        for (pid, orders) in self.order_drivers() {
            let (said, heard) = oneshot::channel();
            if orders.send(Order::Carry(said)).is_err() {
                bail!("The driver of process {pid} has gone.");
            }
            drivers.push(heard.await?);
        }
        let mut threads = Vec::new();
        for live in &mut held {
            threads.push(carry_thread(live));
        }
        let tokens = self.mcp_tokens.carried();
        let started =
            self.lock_started().iter().map(|((by, id), thread)| (by.clone(), id.clone(), thread.clone())).collect();
        let watched = self.lock_watched().iter().map(|(id, seen)| (id.clone(), carry_seen(seen))).collect();
        let tunnel = match self.gateway.get() {
            Some(way) => {
                let (pins, placed, limit_resets) = way.tunnel.carried();
                let mcp_servers = way.mcp_servers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                CarriedTunnel { pins, placed, limit_resets, mcp_servers }
            }
            None => CarriedTunnel::default(),
        };
        let (linear, ricrac) = (self.linear.carried(), self.ricrac.carried());
        let carried = CarriedHub { threads, drivers, tokens, started, watched, tunnel, linear, ricrac };
        Ok((carried, Held(held)))
    }

    /// Takes up what the previous program carried, once the threads are loaded: the drivers start
    /// parked, until `release`.
    pub async fn adopt(self: &Arc<Self>, carried: CarriedHub) -> anyhow::Result<()> {
        let CarriedHub { threads, drivers, tokens, started, watched, tunnel, linear, ricrac } = carried;
        self.mcp_tokens.adopt(tokens);
        self.lock_started().extend(started.into_iter().map(|(by, id, thread)| ((by, id), thread)));
        self.lock_watched().extend(watched.into_iter().map(|(id, seen)| (id, adopt_seen(seen))));
        *self.carried_tunnel.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(tunnel);
        self.linear.adopt(linear);
        self.ricrac.adopt(ricrac);
        let mut lines = HashMap::new();
        let mut interrupted = HashMap::new();
        for thread in threads {
            let Some(slot) = self.slot(&thread.id) else { continue };
            let mut live = slot.live.lock().await;
            let read = adopt_thread(&mut live, thread);
            if let (Some(run), Some(read)) = (&live.run, read) {
                interrupted.insert(run.process_id, run.interrupted.clone());
                lines.insert(run.process_id, read);
            }
        }
        for process in drivers {
            let pid = process.pid;
            let thread_id = process.thread_id.clone();
            let agent = process.agent;
            let lines = lines.remove(&pid).unwrap_or_else(|| mpsc::unbounded_channel().1);
            let interrupted =
                interrupted.remove(&pid).unwrap_or_else(|| Arc::new(AtomicBool::new(process.interrupted)));
            let driver = Driver::adopted(thread_id, agent, process, lines, interrupted)?;
            self.start_driving(driver);
        }
        Ok(())
    }

    /// What the server does now that can't be carried, which an update in place waits for.
    pub(crate) async fn busy_with(&self) -> Option<String> {
        let working = crate::cutover::working();
        if !working.is_empty() {
            return Some(working.join(", "));
        }
        self.blocked_besides_work().await
    }

    /// What can't be carried that holding new work back doesn't end.
    pub(crate) async fn blocked_besides_work(&self) -> Option<String> {
        if let (_, Some(gateway)) = self.listeners()
            && gateway.upgraded() > 0
        {
            return Some("an agent's WebSocket to the gateway".to_string());
        }
        if self.has_own_screen() {
            return Some("the computer use driver's own screen".to_string());
        }
        // Only Claude Code takes up the computer use driver that starts again after the update, and
        // not in the middle of one of its calls.
        if self.computer_use.access().is_some() {
            let driver_tools = format!("mcp__{}__", crate::computer_use::SERVER_NAME);
            let others = self
                .each_thread(|live| {
                    let running = live.run.as_ref().is_some_and(|run| run.input.is_some());
                    let calling = live.open.values().any(|item| {
                        matches!(&item.kind, ItemKind::Tool { call }
                            if call.status == ToolStatus::Running && call.name.starts_with(&driver_tools))
                    });
                    (running && (live.stored.thread.agent != Agent::Claude || calling)).then_some(())
                })
                .await;
            if !others.is_empty() {
                return Some("computer use, for an agent that can't take it up again".to_string());
            }
        }
        let busy = self
            .each_thread(|live| {
                let busy = live.preparing.is_some() || !live.server_asks.is_empty() || live.moving;
                busy.then(|| live.stored.thread.id.clone())
            })
            .await;
        busy.first().map(|thread_id| format!("thread {thread_id}"))
    }

    pub(crate) fn has_own_screen(&self) -> bool {
        self.computer_use.access().is_some_and(|access| access.own_display.is_some())
    }

    pub(crate) async fn park_terminals(&self) {
        self.terminals.park_all().await;
    }

    pub(crate) fn unpark_terminals(&self) {
        self.terminals.unpark_all();
    }

    pub(crate) fn terminal_snapshots(&self) -> Vec<(String, String, crate::terminal::SessionSnapshot)> {
        self.terminals.snapshot_all()
    }

    /// Takes up the terminals the previous program carried, once it is released.
    pub async fn adopt_terminals(self: &Arc<Self>, snapshots: Vec<(String, String, crate::terminal::SessionSnapshot)>) {
        let exited = |shell: i32| -> crate::terminal::Exited {
            let exit = reaper::exit_of(shell);
            Box::pin(async move { exit.await.code() })
        };
        let adopted = self.terminals.adopt_all(snapshots, exited);
        // The threads were read from the database, which doesn't keep their terminals.
        let threads: BTreeSet<String> = adopted.iter().map(|(thread_id, ..)| thread_id.clone()).collect();
        for thread_id in &threads {
            self.announce_terminals(thread_id).await;
        }
        for (thread_id, terminal_id, session) in adopted {
            let hub = self.clone();
            tokio::spawn(async move {
                session.ended().await;
                let forgotten = hub.terminals.remove(&thread_id, &terminal_id);
                if forgotten.is_some_and(|forgotten| Arc::ptr_eq(&forgotten, &session)) {
                    hub.announce_terminals(&thread_id).await;
                }
            });
        }
    }

    /// The processes the drivers carry, which aren't strays.
    pub fn carried_pids(carried: &CarriedHub) -> Vec<i32> {
        carried.drivers.iter().map(|driver| driver.pid as i32).collect()
    }

    /// Lets everything the previous program carried go on: the drivers read and write again, the
    /// resting processes are let go in time, and the turns that waited for the update start.
    pub async fn release(self: &Arc<Self>) {
        self.resume_drivers();
        self.after_freeze().await;
    }

    /// Starts what waited while the server was frozen, and keeps the resting processes' time.
    pub(crate) async fn after_freeze(self: &Arc<Self>) {
        let slots: Vec<_> = self.lock_threads().values().cloned().collect();
        for slot in slots {
            let mut live = slot.live.lock().await;
            let live = &mut *live;
            if live.deleted {
                continue;
            }
            if let Some(since) = live.run.as_ref().and_then(|run| run.resting) {
                let left = RESTING_PROCESS_STAYS.saturating_sub(since.elapsed());
                self.let_go_once_rested(live.stored.thread.id.clone(), since, left);
            }
            // A process asked to stop is still signalled if it doesn't.
            if let Some(run) =
                live.run.as_ref().filter(|run| run.resting.is_none() && run.interrupted.load(Ordering::Relaxed))
            {
                self.end_process(&live.stored.thread.id, run.process_id);
            }
            let Some(deferred) = live.deferred.take() else { continue };
            let started = match deferred {
                Deferred::Turn(prompt) => self.start_turn(live, prompt),
                Deferred::Agent { prompt, retried } => self.start_agent(live, prompt, retried),
            };
            if let Err(error) = started {
                let thread_id = &live.stored.thread.id;
                tracing::error!(thread_id, "couldn't start a turn after the update: {error:#}");
            }
        }
    }
}

fn carry_seen(seen: &Seen) -> CarriedSeen {
    let Seen { checks_running, failing, conflicting, said } = seen.clone();
    CarriedSeen { checks_running, failing, conflicting, said }
}

fn adopt_seen(seen: CarriedSeen) -> Seen {
    let CarriedSeen { checks_running, failing, conflicting, said } = seen;
    Seen { checks_running, failing, conflicting, said }
}

fn carry_thread(live: &mut Live) -> CarriedThread {
    let Live {
        stored,
        media: _,
        open,
        unsaved: _,
        last_flush: _,
        held,
        last_delivery,
        activity,
        updates: _,
        parent,
        run,
        preparing: _,
        ended,
        stopped_by,
        moved_by,
        queued,
        given,
        title_needs_refinement,
        cost_usd,
        last_message_seq,
        turn,
        retry,
        fork_from,
        mcp_token,
        session_model,
        handoff_item,
        skills,
        told_ask,
        told_limit,
        limited_at,
        context,
        tools,
        deleted: _,
        server_asks: _,
        moving: _,
        move_after_turn,
        tally,
        deferred,
    } = live;
    let run = run.as_ref().map(|run| {
        let Run {
            process_id,
            started,
            interrupted,
            received_result,
            resting,
            input,
            background,
            turn_id,
            mcp,
            instructed,
            stale,
            signed_out,
        } = run;
        CarriedRun {
            process_id: *process_id,
            started_ago_ms: ago(*started),
            interrupted: interrupted.load(Ordering::Relaxed),
            received_result: *received_result,
            resting_ago_ms: resting.map(ago),
            takes_input: input.is_some(),
            background: *background,
            turn_id: turn_id.clone(),
            mcp: mcp.clone(),
            instructed: *instructed,
            stale: *stale,
            signed_out: *signed_out,
        }
    });
    let turn = turn.as_ref().map(|turn| {
        let StartedTurn { prompt_id, prompt, message_seq, retried, accepted } = turn;
        CarriedTurn {
            prompt_id: prompt_id.clone(),
            prompt: prompt.clone(),
            message_seq: *message_seq,
            retried: *retried,
            accepted: *accepted,
        }
    });
    CarriedThread {
        id: stored.thread.id.clone(),
        session_id: stored.session_id.clone(),
        open: open.clone(),
        held: held.clone(),
        last_delivery_ago_ms: last_delivery.map(ago),
        activity: activity.clone(),
        parent: parent.clone(),
        run,
        ended: ended.clone(),
        stopped_by: stopped_by.clone(),
        moved_by: moved_by.clone(),
        queued: queued.clone(),
        given: given.clone(),
        title_needs_refinement: *title_needs_refinement,
        cost_usd: *cost_usd,
        last_message_seq: *last_message_seq,
        turn,
        retry: retry.clone(),
        fork_from: fork_from.clone(),
        mcp_token: mcp_token.clone(),
        session_model: session_model.clone(),
        handoff_item: handoff_item.clone(),
        skills: skills.clone(),
        told_ask: told_ask.clone(),
        told_limit: *told_limit,
        limited_ago_ms: limited_at.map(ago),
        context: *context,
        tools: *tools,
        move_after_turn: move_after_turn.clone(),
        tally: tally.clone(),
        deferred: deferred.clone(),
    }
}

/// Puts what the thread carried back into it, and gives its run a new way to its process, whose
/// end its driver reads.
fn adopt_thread(live: &mut Live, carried: CarriedThread) -> Option<mpsc::UnboundedReceiver<String>> {
    let CarriedThread {
        id: _,
        session_id,
        open,
        held,
        last_delivery_ago_ms,
        activity,
        parent,
        run,
        ended,
        stopped_by,
        moved_by,
        queued,
        given,
        title_needs_refinement,
        cost_usd,
        last_message_seq,
        turn,
        retry,
        fork_from,
        mcp_token,
        session_model,
        handoff_item,
        skills,
        told_ask,
        told_limit,
        limited_ago_ms,
        context,
        tools,
        move_after_turn,
        tally,
        deferred,
    } = carried;
    live.stored.session_id = session_id;
    live.open = open;
    live.held = held;
    live.last_delivery = last_delivery_ago_ms.map(since);
    live.activity = activity;
    live.parent = parent;
    live.ended = ended;
    live.stopped_by = stopped_by;
    live.moved_by = moved_by;
    live.queued = queued;
    live.given = given;
    live.title_needs_refinement = title_needs_refinement;
    live.cost_usd = cost_usd;
    live.last_message_seq = last_message_seq;
    live.turn = turn.map(|turn| {
        let CarriedTurn { prompt_id, prompt, message_seq, retried, accepted } = turn;
        StartedTurn { prompt_id, prompt, message_seq, retried, accepted }
    });
    live.retry = retry;
    live.fork_from = fork_from;
    live.mcp_token = mcp_token;
    live.session_model = session_model;
    live.handoff_item = handoff_item;
    live.skills = skills;
    live.told_ask = told_ask;
    live.told_limit = told_limit;
    live.limited_at = limited_ago_ms.map(since);
    live.context = context;
    live.tools = tools;
    live.move_after_turn = move_after_turn;
    live.tally = tally;
    live.deferred = deferred;
    let run = run?;
    let CarriedRun {
        process_id,
        started_ago_ms,
        interrupted,
        received_result,
        resting_ago_ms,
        takes_input,
        background,
        turn_id,
        mcp,
        instructed,
        stale,
        signed_out,
    } = run;
    let (input, lines) = mpsc::unbounded_channel();
    let input = takes_input.then_some(input);
    live.run = Some(Run {
        process_id,
        started: since(started_ago_ms),
        interrupted: Arc::new(AtomicBool::new(interrupted)),
        received_result,
        resting: resting_ago_ms.map(since),
        input,
        background,
        turn_id,
        mcp,
        instructed,
        stale,
        signed_out,
    });
    Some(lines)
}
