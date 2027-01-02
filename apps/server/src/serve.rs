//! The iroh endpoint clients connect to. A connection is accepted only from a device linked to the
//! server's account; every stream on it carries one request. The account's other servers connect on
//! `LINK_ALPN`, for what their agents do here and this server's agents do there.

use std::net::{IpAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, SecretKey, TransportAddr};
use motile_protocol::activity;
use motile_protocol::frame::{read_frame, write_frame, write_frame_packed};
use motile_protocol::identity::DeviceKey;
use motile_protocol::link::{LINK_ALPN, LinkReply, LinkRequest};
use motile_protocol::voice::ModelAction;
use motile_protocol::wire::{
    Actor, ClientRecord, ConnectionPath, Highlight, ItemKind, Message, Request, RestartWhen, RoutineChange,
    ServerUpdate, ToolStatus, WriterPurpose,
};
use motile_protocol::{ALPN, PACKED_ALPN, RESTARTING_CLOSE, error_text, now};
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};

use crate::access::Access;
use crate::activity::{self as kept, Sender};
use crate::alerts::{Alerts, ConnectionActivity};
use crate::backup::Backup;
use crate::hub::{FolderTaken, GitRun, Hub, NewMessage, ThreadSubscription};
use crate::terminal::Shown;
use crate::{files, history, linear, pacing, ricrac, stats, ui_tools, update};

const NOT_LINKED: u32 = 403;
const RECHECK_ACCESS_EVERY: Duration = Duration::from_secs(30);
/// Longest the server waits for the updating client to acknowledge `Ok` before restarting.
const RESTART_AFTER: Duration = Duration::from_millis(500);
/// Longest `close_endpoint` waits for QUIC connections to drain so unreachable peers don't hold up
/// a restart.
const CLOSE_ENDPOINT_WITHIN: Duration = Duration::from_millis(250);
/// How often an installed update looks whether the agents have finished.
const IDLE_CHECK: Duration = Duration::from_secs(2);
/// A long transcript is sent in pieces so the client can show the first ones while the rest travel.
const ITEMS_PER_MESSAGE: usize = 200;
/// A request that takes longer than this to answer is logged.
const SLOW_REQUEST: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct BindOptions {
    /// No relays and no address lookup: reachable only at the addresses it is bound to.
    pub local_only: bool,
    pub port: Option<u16>,
    /// Preferred IPv4 UDP port to reuse across restarts; falls back to a random port if taken.
    pub preferred_port: Option<u16>,
    /// The account's relay to start with instead of Motile's.
    pub relay: Option<String>,
}

pub async fn bind(key: &DeviceKey, options: &BindOptions) -> anyhow::Result<Endpoint> {
    if options.port.is_none()
        && let Some(preferred) = options.preferred_port
    {
        match bind_with_port(key, options, Some(preferred)).await {
            Ok(endpoint) => return Ok(endpoint),
            Err(error) => tracing::debug!(port = preferred, "couldn't reuse the last UDP port: {error:#}"),
        }
    }
    bind_with_port(key, options, options.port).await
}

async fn bind_with_port(key: &DeviceKey, options: &BindOptions, port: Option<u16>) -> anyhow::Result<Endpoint> {
    let builder = match options.local_only {
        true => Endpoint::builder(presets::Minimal),
        false => Endpoint::builder(presets::N0),
    };
    let mut builder = builder.secret_key(SecretKey::from_bytes(&key.to_bytes())).alpns(vec![
        PACKED_ALPN.to_vec(),
        ALPN.to_vec(),
        LINK_ALPN.to_vec(),
    ]);
    if !options.local_only {
        builder = builder.relay_mode(motile_protocol::relay::relay_mode(options.relay.as_deref()));
    }
    if let Some(port) = port {
        builder = builder.bind_addr(format!("0.0.0.0:{port}"))?;
    }
    builder.bind().await.context("The network endpoint couldn't be opened.")
}

/// The client a stream came from: its device, and the connection, which says how it is reached.
struct Caller {
    device: String,
    connection: Connection,
    /// The client speaks `PACKED_ALPN`, and with it this server's protocol: it reads compressed
    /// messages and `TextDone`.
    packed: bool,
    /// What it told of the user being active.
    active: ConnectionActivity,
}

impl Caller {
    /// The client runs on this machine, so its browser reaches what listens here.
    fn is_on_this_machine(&self) -> bool {
        self.connection.paths().iter().any(|path| match path.remote_addr() {
            TransportAddr::Ip(address) => is_own_address(address.ip()),
            _ => false,
        })
    }

    fn sender(&self) -> Sender {
        let paths = self.connection.paths();
        let selected = paths.iter().find(|path| path.is_selected());
        Sender {
            device: self.device.clone(),
            path: selected
                .as_ref()
                .map(|path| if path.is_relay() { ConnectionPath::Relay } else { ConnectionPath::Direct }),
            rtt_ms: selected.map(|path| path.rtt().as_millis().min(u128::from(u32::MAX)) as u32),
        }
    }
}

/// Only an address of this machine can be listened on.
fn is_own_address(address: IpAddr) -> bool {
    UdpSocket::bind((address.to_canonical(), 0)).is_ok()
}

/// Active client connections, so a planned restart can close them with `RESTARTING_CLOSE`.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<Vec<Connection>>>);

impl Clients {
    fn add(&self, connection: &Connection) {
        let mut kept = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.retain(|existing| existing.close_reason().is_none());
        kept.push(connection.clone());
    }

    fn remove(&self, connection: &Connection) {
        let id = connection.stable_id();
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|kept| kept.stable_id() != id);
    }

    pub fn close_all(&self, restarting: bool) {
        let connections = std::mem::take(&mut *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        let (code, reason): (u32, &[u8]) = match restarting {
            true => (RESTARTING_CLOSE, b"Your server is restarting."),
            false => (0, b"Your server stopped."),
        };
        for connection in connections {
            connection.close(code.into(), reason);
        }
    }
}

/// Closes the iroh endpoint without stalling on sleeping or unreachable peers draining.
pub async fn close_endpoint(endpoint: &Endpoint) {
    let _ = tokio::time::timeout(CLOSE_ENDPOINT_WITHIN, endpoint.close()).await;
}

#[derive(Clone)]
pub struct Server {
    pub hub: Arc<Hub>,
    pub access: Arc<Access>,
    pub alerts: Arc<Alerts>,
    pub attachments: PathBuf,
    pub backup: Arc<Backup>,
    pub voice: Arc<crate::voice::Voice>,
    pub clients: Clients,
}

impl Server {
    pub async fn run(self, endpoint: Endpoint) {
        tokio::spawn(self.clone().keep_deleted_dropped());
        stats::start();
        while let Some(incoming) = endpoint.accept().await {
            let server = self.clone();
            tokio::spawn(async move {
                let Ok(connection) = incoming.await else { return };
                server.handle_connection(connection).await;
            });
        }
    }

    /// Drops the copies of the servers the account deleted completely, as soon as the account says.
    async fn keep_deleted_dropped(self) {
        loop {
            tokio::time::sleep(RECHECK_ACCESS_EVERY).await;
            let deleted = self.access.deleted().await;
            if deleted.is_empty() {
                continue;
            }
            let hub = self.hub.clone();
            if let Ok(Err(error)) = tokio::task::spawn_blocking(move || hub.store().drop_origins(&deleted)).await {
                tracing::warn!("couldn't drop the copies of deleted servers: {error:#}");
            }
        }
    }

    async fn handle_connection(self, connection: Connection) {
        if connection.alpn() == LINK_ALPN {
            return self.handle_link(connection).await;
        }
        let device = connection.remote_id().to_string();
        if !self.access.allows(&device).await {
            tracing::warn!(device, "refused a device that isn't linked");
            connection.close(NOT_LINKED.into(), b"This device isn't linked to the server's account.");
            return;
        }
        tracing::info!(device, "client connected");
        self.clients.add(&connection);
        self.hub.client_connected(&device);
        let packed = connection.alpn() == PACKED_ALPN;
        let caller = Arc::new(Caller {
            device: device.clone(),
            connection: connection.clone(),
            packed,
            active: ConnectionActivity::default(),
        });
        let mut recheck = tokio::time::interval(RECHECK_ACCESS_EVERY);
        let reason = loop {
            tokio::select! {
                stream = connection.accept_bi() => {
                    let (send, recv) = match stream {
                        Ok(stream) => stream,
                        Err(error) => break error.to_string(),
                    };
                    let (server, caller) = (self.clone(), caller.clone());
                    tokio::spawn(async move {
                        if let Err(error) = server.handle_stream(&caller, send, recv).await {
                            tracing::debug!("stream ended: {error:#}");
                        }
                    });
                }
                _ = recheck.tick() => {
                    if !self.access.is_listed(&device).await {
                        tracing::warn!(device, "closed a device that was removed from the account");
                        connection.close(NOT_LINKED.into(), b"This device is no longer linked to the server's account.");
                        break "removed from the account".to_string();
                    }
                }
            }
        };
        tracing::info!(device, reason, "client disconnected");
        self.clients.remove(&connection);
        self.hub.client_disconnected(&device);
        self.alerts.left(&device, &caller.active, true);
    }

    /// Serves another server of the account, which says what it wants on a stream for each request.
    async fn handle_link(self, connection: Connection) {
        let server = connection.remote_id().to_string();
        let is_me = self.hub.links().is_some_and(|links| links.me() == server);
        if is_me || !self.access.allows_server(&server).await {
            tracing::warn!(server, "refused a link from a device that isn't another server of the account");
            connection.close(NOT_LINKED.into(), b"This device isn't another server of the account.");
            return;
        }
        let mut recheck = tokio::time::interval(RECHECK_ACCESS_EVERY);
        loop {
            tokio::select! {
                stream = connection.accept_bi() => {
                    let Ok((send, recv)) = stream else { return };
                    let (hub, server) = (self.hub.clone(), server.clone());
                    tokio::spawn(async move {
                        if let Err(error) = answer_link(hub, &server, send, recv).await {
                            tracing::debug!("a link's stream ended: {error:#}");
                        }
                    });
                }
                _ = recheck.tick() => {
                    if !self.access.account_servers().await.contains_key(&server) {
                        connection.close(NOT_LINKED.into(), b"This server is no longer in the account.");
                        return;
                    }
                }
            }
        }
    }

    /// Takes over a removed server's bots, then fetches the media their chats show from the
    /// bucket before answering, so that this server keeps its own once that server's backup is
    /// deleted.
    async fn restore_bots(
        &self,
        hub: &Arc<Hub>,
        device: &str,
        origin: &str,
        bot_ids: &[String],
    ) -> anyhow::Result<Vec<String>> {
        if !self.access.checked().await {
            anyhow::bail!("Couldn't reach your account to check that server is unlinked. Try again in a minute.");
        }
        if !self.access.is_listed(device).await {
            anyhow::bail!("This device is no longer linked to the server's account.");
        }
        if !self.access.is_removed(origin).await {
            anyhow::bail!("Only the bots of a server unlinked from your account can be taken over.");
        }
        let bucket = self.backup.bucket().context("Back this server up to your bucket to take over bots.")?;
        if !self.backup.copied_all_of(origin).await? {
            anyhow::bail!("This server is still copying that server's chats from your bucket. Try again in a minute.");
        }
        let restored = hub.restore_bots(origin, bot_ids, bucket).await?;
        let origins = [origin.to_string()];
        for id in restored.media.iter().filter(|id| !hub.media.has(id)) {
            for tries in 1.. {
                match self.backup.fetch_media_from(&origins, id).await {
                    Ok(true) => break,
                    Ok(false) => tracing::warn!(id, "the bucket has no copy of a restored bot's file"),
                    Err(error) if tries < 3 => {
                        tracing::debug!(id, "couldn't fetch a restored bot's file, trying again: {error:#}");
                        tokio::time::sleep(Duration::from_secs(tries)).await;
                        continue;
                    }
                    Err(error) => tracing::warn!(id, "couldn't fetch a restored bot's file from the bucket: {error:#}"),
                }
                break;
            }
        }
        Ok(restored.bot_ids)
    }

    async fn handle_stream(self, caller: &Caller, mut send: SendStream, mut recv: RecvStream) -> anyhow::Result<()> {
        let request: Request = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
        let hub = &self.hub;
        let (kind, asked) = (kind_of(&request), Instant::now());
        let mut uses = activity::uses(&request);
        // A message is kept by the thread once it is sure it isn't one sent again; these end the stream.
        if matches!(request, Request::Send { .. } | Request::GitRun { .. } | Request::UpdateServer { .. }) {
            let started = std::mem::take(&mut uses);
            if !matches!(request, Request::Send { .. }) {
                kept::keep_uses(hub, &caller.sender(), started, None).await;
            }
        }
        let reply = match request {
            Request::Ping => Ok(Message::Pong),
            Request::WatchStats => return follow_stats(send).await,
            Request::WatchAlerts => return follow_alerts(send, self.alerts.watch()).await,
            Request::Pressed { ago_secs } => {
                self.alerts.pressed(&caller.device, &caller.active, ago_secs);
                Ok(Message::Ok)
            }
            Request::Left => {
                self.alerts.left(&caller.device, &caller.active, false);
                Ok(Message::Ok)
            }
            Request::WatchSkills => return follow_skills(send, hub.watch_skills()).await,
            Request::WatchVoice => return self.voice.follow(send).await,
            Request::Voice { engine, language, translate, prompt } => {
                let options = motile_voice::Options { language, translate, prompt, preview: false };
                return self.voice.dictate(engine, options, send, recv).await;
            }
            Request::VoiceModel { action, model } => {
                let models = &self.voice.models;
                match action {
                    ModelAction::Download => models.download(&model),
                    ModelAction::Cancel => models.cancel(&model),
                    ModelAction::Remove => models.remove(&model),
                    ModelAction::Use => models.use_model(&model),
                }
                .map(|()| Message::Ok)
            }
            Request::VoiceUseExisting { path } => self.voice.models.use_existing(&path).map(|()| Message::Ok),
            Request::VoiceUnload => {
                self.voice.models.unload();
                Ok(Message::Ok)
            }
            Request::VoiceModelSettings { device, idle_unload_secs, streaming } => {
                self.voice.models.set(device, idle_unload_secs, streaming);
                Ok(Message::Ok)
            }
            Request::VoiceProviderSet { provider, key, model } => {
                self.voice.set_provider(provider, key, model).map(|()| Message::Ok)
            }
            Request::VoiceCleanup { text, draft, cue } => hub
                .clean_up_dictation(&text, draft.as_deref(), cue.as_deref())
                .await
                .map(|text| Message::VoiceCleaned { text }),
            Request::SetVoiceWords { project_id, words } => {
                hub.set_voice_words(&project_id, words).await.map(|()| Message::Ok)
            }
            Request::WatchScreen { width, height, bot_id } => {
                return hub.watch_screen(bot_id, width, height, send, recv).await;
            }
            Request::OpenTerminal { thread_id, terminal_id, cols, rows, create, project_id } => {
                let start = create.then_some(project_id);
                let shown = Shown { cols, rows, packs: caller.packed };
                return hub.open_terminal(&thread_id, &terminal_id, shown, start, send, recv).await;
            }
            Request::CloseTerminal { thread_id, terminal_id, force } => {
                Ok(hub.close_terminal(&thread_id, &terminal_id, force).await)
            }
            Request::Subscribe => return follow_list(send, hub, None, caller.packed).await,
            Request::SubscribeAfter { cursor } => return follow_list(send, hub, Some(&cursor), caller.packed).await,
            Request::UpdateServer { when } => return update_server(send, hub.clone(), when).await,
            Request::GitRun { project_id, action, thread_id, message, paths, new_branch } => {
                let run = GitRun { action, thread_id, message, paths, new_branch };
                return git_run(send, hub.clone(), project_id, run).await;
            }
            Request::Media { id } => return send_media(send, hub, &self.backup, &id).await,
            Request::SetBackup { bucket } => self.backup.set(bucket).await.map(|_| Message::Ok),
            Request::ReadFile { project_id, thread_id, path, blob } => {
                return send_file(send, hub, &project_id, thread_id.as_deref(), &path, blob.as_deref()).await;
            }
            Request::Open { thread_id, since } => match hub.open(&thread_id, since).await {
                Ok(subscription) => return follow_thread(send, subscription, caller.packed).await,
                Err(error) => Err(error),
            },
            Request::History { thread_id, page } => hub.history(&thread_id, &page).await,
            Request::FindInThread { thread_id, query } => tokio::select! {
                found = hub.find_in_thread(&thread_id, &query) => found,
                // The user typed on or closed the search.
                _ = send.stopped() => return Ok(()),
            },
            Request::ToolCall { thread_id, item_id } => hub.tool_call(&thread_id, &item_id).await,
            Request::WatchToolCall { thread_id, item_id } => return follow_tool(send, hub, &thread_id, &item_id).await,
            Request::ThreadMedia { thread_id, at, before, after, sent } => {
                hub.thread_media(&thread_id, at, before, after, sent).await
            }
            Request::Send {
                thread_id,
                new_thread,
                text,
                attachments,
                now,
                context,
                message_id,
                side_chats,
                time_zone,
                runs_with,
            } => {
                let message = NewMessage {
                    attachments,
                    now,
                    context,
                    message_id,
                    side_chats,
                    runs_with,
                    ..NewMessage::from_client(text, caller.sender())
                };
                if let Some(thread_id) = &thread_id {
                    if let Some(time_zone) = &time_zone {
                        hub.follow_user_zone(thread_id, time_zone);
                    }
                    hub.wake(thread_id).await;
                }
                hub.send(thread_id, new_thread.map(|new| *new), message)
                    .await
                    .map(|thread_id| Message::Sent { thread_id })
            }
            Request::ThreadHighlights { thread_id, before, count } => {
                hub.thread_highlights(&thread_id, before, count).await
            }
            Request::AddHighlight { thread_id, item_id, highlight_id, start, end, replaces } => {
                let by = Actor::device(&caller.device);
                let highlight = Highlight { id: highlight_id, start, end, by, at: now() };
                hub.add_highlight(&thread_id, &item_id, highlight, &replaces).await.map(|_| Message::Ok)
            }
            Request::RemoveHighlight { thread_id, item_id, highlight_id } => {
                hub.remove_highlight(&thread_id, &item_id, &highlight_id).await.map(|_| Message::Ok)
            }
            Request::SetUi { thread_id, item_id, block, state } => {
                hub.set_ui(&thread_id, &item_id, block, state).await.map(|_| Message::Ok)
            }
            Request::UiTool { thread_id, tool, args, confirmed } => {
                Ok(match ui_tools::call(hub, &thread_id, &tool, args, confirmed).await {
                    Ok(result) => Message::UiToolResult { result },
                    Err(failure) => Message::UiToolError { code: failure.code.to_string(), message: failure.message },
                })
            }
            Request::UiImages { thread_id, query } => {
                hub.ui_images(&thread_id, &query).await.map(|images| Message::UiImages { images })
            }
            Request::UiRoute { stops } => hub.lookups.route(&stops).await.map(|points| Message::UiRoute { points }),
            Request::Answer { thread_id, approval_id, allow, answers } => {
                let by = Actor::device(&caller.device);
                hub.answer(&thread_id, &approval_id, allow, answers, by).await.map(|_| Message::Ok)
            }
            Request::SendQueued { thread_id, message_id } => {
                hub.send_queued(&thread_id, &message_id).await.map(|_| Message::Ok)
            }
            Request::CancelQueued { thread_id, message_id } => {
                hub.cancel_queued(&thread_id, &message_id).await.map(|_| Message::Ok)
            }
            Request::Fork { id, at } => hub.fork(&id, &at).await.map(|thread_id| Message::Sent { thread_id }),
            Request::MergeBack { thread_id } => {
                hub.merge_back(&thread_id).await.map(|thread_id| Message::Sent { thread_id })
            }
            Request::Continue { thread_id, runs_with } => {
                hub.continue_thread(&thread_id, Ok(caller.sender()), runs_with).await.map(|_| Message::Ok)
            }
            Request::Stop { thread_id } => {
                hub.stop(&thread_id, Actor::device(&caller.device)).await;
                Ok(Message::Ok)
            }
            Request::Update { thread_id, change } => {
                hub.update(&thread_id, change, Actor::device(&caller.device)).await.map(|_| Message::Ok)
            }
            Request::Delete { thread_id } => hub.delete(&thread_id).await.map(|_| Message::Ok),
            Request::CreateBot { bot } => hub.create_bot(bot).await.map(|bot| Message::BotCreated { bot }),
            Request::UpdateBot { bot_id, change } => hub.update_bot(&bot_id, change).await.map(|_| Message::Ok),
            Request::SleepBot { bot_id } => hub.sleep_bot(&bot_id).await.map(|_| Message::Ok),
            Request::WakeBot { bot_id, keep_place } => hub.wake_bot(&bot_id, keep_place).await.map(|_| Message::Ok),
            Request::DeleteBot { bot_id } => hub.delete_bot(&bot_id).await.map(|_| Message::Ok),
            Request::CreateGroup { group } => {
                hub.create_group(group).await.map(|group| Message::GroupCreated { group })
            }
            Request::UpdateGroup { group_id, change } => hub.update_group(&group_id, change).await.map(|_| Message::Ok),
            Request::SleepGroup { group_id } => hub.sleep_group(&group_id).await.map(|_| Message::Ok),
            Request::WakeGroup { group_id, keep_place } => {
                hub.wake_group(&group_id, keep_place).await.map(|_| Message::Ok)
            }
            Request::DeleteGroup { group_id } => hub.delete_group(&group_id).await.map(|_| Message::Ok),
            Request::ReadBotFile { bot_id, file } => {
                hub.read_bot_file(&bot_id, file).map(|text| Message::BotFile { text })
            }
            Request::WriteBotFile { bot_id, file, text } => {
                hub.write_bot_file(&bot_id, file, &text).map(|_| Message::Ok)
            }
            Request::BotMemoryFiles { bot_id } => {
                hub.memory_files(&bot_id).map(|files| Message::BotMemoryFiles { files })
            }
            Request::ReadBotMemory { bot_id, path, entries } => hub
                .read_memory_file(&bot_id, &path, entries)
                .map(|(text, earlier)| Message::BotMemoryText { text, earlier }),
            Request::WriteBotMemory { bot_id, path, text, base } => {
                hub.write_memory_file(&bot_id, &path, &text, base.as_deref()).map(|_| Message::Ok)
            }
            Request::BotMemoryHistory { bot_id } => {
                hub.memory_history(&bot_id).map(|versions| Message::BotMemoryHistory { versions })
            }
            Request::ReadMemoryVersion { bot_id, version_id } => {
                hub.read_memory_version(&bot_id, version_id).map(|text| Message::BotFile { text })
            }
            Request::RestoreMemoryVersion { bot_id, version_id } => {
                hub.restore_memory_version(&bot_id, version_id).map(|_| Message::Ok)
            }
            Request::ListRoutines { bot_id } => hub.routines(&bot_id).map(|routines| Message::Routines { routines }),
            Request::CreateRoutine { bot_id, routine } => {
                hub.create_routine(&bot_id, routine).await.map(|(routine, _)| Message::RoutineCreated { routine })
            }
            Request::UpdateRoutine { bot_id, routine_id, change } => {
                hub.update_routine(&bot_id, &routine_id, change).await.map(|_| Message::Ok)
            }
            Request::EnableRoutine { bot_id, routine_id, enabled } => {
                let change = RoutineChange { enabled: Some(enabled), ..RoutineChange::default() };
                hub.update_routine(&bot_id, &routine_id, change).await.map(|_| Message::Ok)
            }
            Request::DeleteRoutine { bot_id, routine_id } => {
                hub.delete_routine(&bot_id, &routine_id).map(|_| Message::Ok)
            }
            Request::RunRoutine { bot_id, routine_id } => {
                hub.run_routine(&bot_id, &routine_id).await.map(|_| Message::Ok)
            }
            Request::ListPages { bot_id } => hub.pages(&bot_id).map(|pages| Message::Pages { pages }),
            Request::GetPage { bot_id, slug } => hub.page_program(&bot_id, &slug),
            Request::SetPageUi { bot_id, slug, state } => hub.set_page_ui(&bot_id, &slug, state).map(|_| Message::Ok),
            Request::AddProject { path } => hub.add_project(&path).await.map(|_| Message::Ok),
            Request::RemoveProject { project_id } => hub.remove_project(&project_id).await.map(|_| Message::Ok),
            Request::ProjectIcon { project_id } => hub.project_icon(&project_id).await,
            Request::SetProjectIcon { project_id, path } => {
                hub.set_project_icon(&project_id, path).await.map(|_| Message::Ok)
            }
            Request::ProjectImages { project_id } => hub.project_images(&project_id).await,
            Request::Branches { project_id } => hub.branches(&project_id).await,
            Request::SwitchBranch { project_id, branch, create } => {
                hub.switch_branch(&project_id, &branch, create).await.map(|_| Message::Ok)
            }
            Request::InitRepository { project_id } => hub.init_repository(&project_id).await.map(|_| Message::Ok),
            Request::WorktreeStart { project_id, base, fetch } => hub.worktree_start(&project_id, &base, fetch).await,
            Request::UpdateBase { project_id, base } => hub.update_base(&project_id, &base).await,
            Request::Skills { project_id, account } => hub.skills(&project_id, account.as_deref()).await,
            Request::GitStatus { project_id, thread_id, fetch } => {
                hub.refresh_icon_soon(&project_id);
                hub.git_status_shown(&project_id, thread_id.as_deref(), fetch).await
            }
            Request::Diff { project_id, thread_id, scope } => hub.diff(&project_id, thread_id.as_deref(), scope).await,
            Request::PullRequest { project_id, thread_id, number } => {
                hub.pull_request(&project_id, thread_id.as_deref(), number).await
            }
            Request::PullRequestEdit { project_id, thread_id, number, edit } => {
                hub.pull_request_edit(&project_id, thread_id.as_deref(), number, edit).await
            }
            Request::PullRequests { project_id, thread_id, state } => {
                hub.pull_requests(&project_id, thread_id.as_deref(), state).await
            }
            Request::WorkflowRuns { project_id, thread_id, workflow, this_branch, state } => {
                hub.workflow_runs(&project_id, thread_id.as_deref(), workflow, this_branch, state).await
            }
            Request::WorkflowRun { project_id, thread_id, id } => {
                hub.workflow_run(&project_id, thread_id.as_deref(), id).await
            }
            Request::JobLog { project_id, thread_id, job_id } => {
                hub.job_log(&project_id, thread_id.as_deref(), job_id).await
            }
            Request::WorkflowRunAction { project_id, thread_id, id, action } => {
                hub.workflow_run_action(&project_id, thread_id.as_deref(), id, action).await
            }
            Request::Usage { since, until, bucket_secs, utc_offset_secs, removed } => {
                let hub = hub.clone();
                tokio::task::spawn_blocking(move || hub.usage(since, until, bucket_secs, utc_offset_secs, &removed))
                    .await?
            }
            Request::ActivityReport { since, until, bucket_secs, utc_offset_secs, removed } => {
                let hub = hub.clone();
                tokio::task::spawn_blocking(move || hub.activity(since, until, bucket_secs, utc_offset_secs, &removed))
                    .await?
            }
            Request::Hello { client } => {
                let store = hub.store_arc();
                let record = ClientRecord { device: caller.device.clone(), client, seen_at: now(), connected: false };
                tokio::task::spawn_blocking(move || store.save_client(&record))
                    .await?
                    .map(|_| Message::Ok)
                    .map_err(Into::into)
            }
            Request::Engaged { stretches } => {
                let (store, device) = (hub.store_arc(), caller.device.clone());
                tokio::task::spawn_blocking(move || store.save_engaged(&device, &stretches))
                    .await?
                    .map(|_| Message::Ok)
                    .map_err(Into::into)
            }
            Request::Limits => Ok(hub.limits().await),
            Request::UseLimitReset { account_id, reset } => {
                hub.use_limit_reset(&account_id, &reset).await.map(|agents| Message::Limits { agents, age_secs: 0.0 })
            }
            Request::GatewayLimitReset { agent, account } => {
                let agents = hub.gateway_limit_reset(agent, account.as_deref()).await;
                Ok(Message::Limits { agents, age_secs: 0.0 })
            }
            Request::RefreshModels => {
                hub.refresh_models_soon();
                Ok(Message::Ok)
            }
            Request::SaveAgentAccount { account } => hub.save_agent_account(account).await.map(|_| Message::Ok),
            Request::RemoveAgentAccount { id } => hub.remove_agent_account(&id).await.map(|_| Message::Ok),
            Request::MakeAgentAccountDefault { id } => hub.make_agent_account_default(&id).map(|_| Message::Ok),
            Request::StartSignIn { account, provider } => {
                hub.start_sign_in(account, provider, caller.is_on_this_machine()).await
            }
            Request::SignInProviders { account } => hub.sign_in_providers(account).await,
            Request::SignOutOfProvider { account, provider } => hub.sign_out_of_provider(account, &provider).await,
            Request::FinishSignIn { id, code, account } => hub.finish_sign_in(&id, &code, account).await,
            Request::CancelSignIn { id } => {
                hub.cancel_sign_in(&id).await;
                Ok(Message::Ok)
            }
            Request::SearchThreads { query, limit, removed } => {
                let store = hub.clone();
                let found =
                    tokio::task::spawn_blocking(move || store.store().search_threads_with(&query, limit, &removed))
                        .await?;
                found.map(|matches| Message::ThreadMatches { matches }).map_err(Into::into)
            }
            Request::PlanAsk { question } => tokio::select! {
                plan = hub.plan_ask(&question) => plan.map(|plan| Message::AskPlanned { plan }),
                // The user closed the panel or asked something else.
                _ = send.stopped() => return Ok(()),
            },
            Request::LookUp { lookup, limit, origins } => {
                let hub = hub.clone();
                tokio::task::spawn_blocking(move || {
                    let found = hub.store().look_up(&lookup, limit, &origins)?;
                    Ok(Message::LookedUp { found, reading: hub.store().message_index_fills()? })
                })
                .await?
            }
            Request::Watermarks => {
                let (hub, deleted, bucket) = (hub.clone(), self.access.deleted().await, self.backup.origins());
                tokio::task::spawn_blocking(move || {
                    hub.store().drop_origins(&deleted)?;
                    hub.watermarks(bucket)
                })
                .await?
            }
            Request::Changes { origin, after, until } => {
                let hub = hub.clone();
                tokio::task::spawn_blocking(move || hub.changes(origin.as_deref(), after, until)).await?
            }
            Request::Apply { origin, name, platform, batch, reset, whole } => {
                if self.access.is_deleted(&origin).await {
                    Err(anyhow::anyhow!("That server was deleted completely."))
                } else if let Some(whole) = whole {
                    let (hub, bucket) = (hub.clone(), self.backup.origins());
                    tokio::task::spawn_blocking(move || {
                        hub.store().apply(&origin, &name, &platform, &batch, reset, whole)?;
                        hub.watermarks(bucket)
                    })
                    .await?
                } else {
                    Err(anyhow::anyhow!("Update this app to carry threads between your servers."))
                }
            }
            Request::Copies { origin } => {
                let hub = hub.clone();
                let copies = tokio::task::spawn_blocking(move || -> rusqlite::Result<_> {
                    let (projects, threads) = hub.store().copies(&origin)?;
                    Ok(Message::Copies {
                        projects,
                        threads,
                        bots: hub.store().copied_bots(&origin)?,
                        groups: hub.store().copied_groups(&origin)?,
                    })
                });
                copies.await?.map_err(Into::into)
            }
            Request::RestoreBots { origin, bot_ids } => self
                .restore_bots(hub, &caller.device, &origin, &bot_ids)
                .await
                .map(|bot_ids| Message::BotsRestored { bot_ids }),
            Request::OpenCopy { origin, thread_id } => {
                return open_copy(send, hub.clone(), origin, thread_id, caller.packed).await;
            }
            Request::DeleteCopy { origin, thread_id } => {
                if self.access.own_key().as_deref() == Some(origin.as_str()) {
                    Err(anyhow::anyhow!("That thread is this server's own."))
                } else {
                    let hub = hub.clone();
                    let deleted = tokio::task::spawn_blocking(move || hub.store().delete_copy(&origin, &thread_id));
                    deleted.await?.map(|_| Message::Ok)
                }
            }
            Request::LinkPullRequest { thread_id, number } => {
                hub.link_pull_request(&thread_id, number).await.map(|_| Message::Ok)
            }
            Request::WatchPullRequest { thread_id, watch } => {
                hub.watch_pull_request(&thread_id, watch).await.map(|_| Message::Ok)
            }
            Request::SetPullRequestSettings {
                done_on_merge,
                remove_merged_worktrees,
                clean_merged_worktrees,
                pull_default_branch,
            } => hub
                .set_pull_request_settings(
                    done_on_merge,
                    remove_merged_worktrees,
                    clean_merged_worktrees,
                    pull_default_branch,
                )
                .map(|_| Message::Ok),
            Request::PullRequestAction { project_id, thread_id, number, action, method, text } => {
                hub.pull_request_action(&project_id, thread_id.as_deref(), number, action, method, text.as_deref())
                    .await
            }
            Request::ListFiles { project_id, thread_id, path } => {
                hub.list_files(&project_id, thread_id.as_deref(), &path).await
            }
            Request::SearchPaths { project_id, thread_id, query, limit } => {
                hub.search_paths(&project_id, thread_id.as_deref(), &query, limit).await
            }
            Request::SearchContents { project_id, thread_id, query, options, limit } => {
                hub.search_contents(&project_id, thread_id.as_deref(), &query, options, limit).await
            }
            Request::SetTextModel { model } => hub.set_writer(WriterPurpose::Text, model, None).map(|_| Message::Ok),
            Request::SetWriter { purpose, model, effort } => {
                hub.set_writer(purpose, model, effort).map(|_| Message::Ok)
            }
            Request::SetContinueSettings { after_limits, after_restarts } => {
                hub.set_continue_settings(after_limits, after_restarts).map(|_| Message::Ok)
            }
            Request::SetAccountSwitching { new_threads, at_limits } => {
                hub.set_account_switching(new_threads, at_limits).map(|_| Message::Ok)
            }
            Request::SetComputerUse { enabled } => hub.set_computer_use(enabled).map(|_| Message::Ok),
            Request::SetAnswerDialogs { enabled } => hub.set_answer_dialogs(enabled).map(|_| Message::Ok),
            Request::SetAutoApprove { enabled } => hub.set_auto_approve(enabled).await.map(|_| Message::Ok),
            Request::OpenPrivacySettings { pane } => {
                crate::computer_use::open_privacy_settings(pane).await.map(|_| Message::Ok)
            }
            Request::SetAutoUpdate { enabled } => hub.set_auto_update(enabled).map(|_| Message::Ok),
            Request::UpdateAgent { agent } => {
                hub.update_agent(agent);
                Ok(Message::Ok)
            }
            Request::ReleaseFound => {
                hub.release_found();
                Ok(Message::Ok)
            }
            Request::SetAllServers { settings } => hub.set_all_servers(settings).await.map(|_| Message::Ok),
            Request::SetServerMap { map } => hub.set_server_map(map).map(|_| Message::Ok),
            Request::SetPreferences { preferences } => hub.set_preferences(preferences).map(|_| Message::Ok),
            Request::QueueUpdate { server, version } => hub.queue_update(&server, &version).map(|_| Message::Ok),
            Request::CancelQueuedUpdate { server } => hub.cancel_queued_update(&server).map(|_| Message::Ok),
            Request::RefreshAccess => {
                self.access.refresh().await;
                Ok(Message::Ok)
            }
            Request::MoveThread { thread_id, to } => {
                let by = Actor::device(&caller.device);
                hub.move_thread(&thread_id, &to, by).await.map(|thread_id| Message::Sent { thread_id })
            }
            Request::MoveToProject { thread_id, project_id } => {
                hub.move_to_project(&thread_id, &project_id).await.map(|_| Message::Ok)
            }
            Request::TurnIntoProject { thread_id } => {
                hub.turn_into_project(&thread_id).await.map(|project_id| Message::ProjectAdded { project_id })
            }
            Request::SetBranchInstructions { instructions } => {
                hub.set_branch_instructions(instructions).map(|_| Message::Ok)
            }
            Request::SetRandomBranchSuffix { enabled } => hub.set_random_branch_suffix(enabled).map(|_| Message::Ok),
            Request::SetProjectSetup { project_id, script } => {
                hub.set_project_setup(&project_id, script).await.map(|_| Message::Ok)
            }
            Request::NewProject { name, ask_when_taken } => match hub.new_project(&name).await {
                Ok(project_id) => Ok(Message::ProjectAdded { project_id }),
                Err(error) => FolderTaken::answer(error, ask_when_taken),
            },
            Request::GithubStatus => Ok(Message::Github { state: hub.github().await }),
            Request::GithubRepos => hub.github_repos().await,
            Request::CloneRepo { repo, folder, ask_when_taken } => match hub.clone_repo(&repo, folder.as_deref()).await
            {
                Ok(project_id) => Ok(Message::ProjectAdded { project_id }),
                Err(error) => FolderTaken::answer(error, ask_when_taken),
            },
            Request::LinearStatus => Ok(Message::Linear { connections: hub.linear.connections(hub.store()) }),
            Request::LinearConnect => hub.linear.connect().map(|url| Message::LinearAuthorize { url }),
            Request::LinearFinish { code, state } => {
                let connected = hub.linear.finish(hub.store(), &code, &state).await;
                connected.map(|connections| Message::Linear { connections })
            }
            Request::LinearDisconnect { workspace } => {
                let left = hub.linear.disconnect(hub.store(), &workspace).await;
                left.map(|connections| Message::Linear { connections })
            }
            Request::LinearTeams { workspace } => {
                let found = hub.linear.teams(hub.store(), &workspace).await;
                found.map(|(teams, users)| Message::LinearTeams { teams, users })
            }
            Request::LinearIssues { workspace, team, mine, closed, states, search } => {
                let wanted = linear::Wanted { team, mine, closed, states, search };
                let found = hub.linear.issues(hub.store(), &workspace, &wanted).await;
                found.map(|issues| Message::LinearIssues { issues })
            }
            Request::LinearIssue { workspace, issue } => {
                let read = hub.linear.issue(hub.store(), &workspace, &issue).await;
                read.map(|detail| Message::LinearIssueDetail { detail: Box::new(detail) })
            }
            Request::LinearUpdate { workspace, issue, change } => {
                let changed = hub.linear.update(hub.store(), &workspace, &issue, &change).await;
                changed.map(|issue| Message::LinearIssue { issue })
            }
            Request::LinearComment { workspace, issue, body } => {
                let read = hub.linear.comment(hub.store(), &workspace, &issue, &body).await;
                read.map(|detail| Message::LinearIssueDetail { detail: Box::new(detail) })
            }
            Request::LinearCreate { workspace, issue } => {
                let filed = hub.linear.create(hub.store(), &workspace, &issue).await;
                filed.map(|issue| Message::LinearIssue { issue })
            }
            Request::RicracStatus => Ok(Message::Ricrac { connections: hub.ricrac.connections(hub.store()) }),
            Request::RicracConnect => hub.ricrac.connect().map(|url| Message::RicracAuthorize { url }),
            Request::RicracFinish { code, state } => {
                let connected = hub.ricrac.finish(hub.store(), &code, &state).await;
                connected.map(|connections| Message::Ricrac { connections })
            }
            Request::RicracDisconnect { workspace } => {
                let left = hub.ricrac.disconnect(hub.store(), &workspace).await;
                left.map(|connections| Message::Ricrac { connections })
            }
            Request::RicracTeams { workspace } => {
                let found = hub.ricrac.teams(hub.store(), &workspace).await;
                found.map(|(teams, users)| Message::RicracTeams { teams, users })
            }
            Request::RicracIssues { workspace, team, mine, closed, states, search } => {
                let wanted = ricrac::Wanted { team, mine, closed, states, search };
                let found = hub.ricrac.issues(hub.store(), &workspace, &wanted).await;
                found.map(|issues| Message::RicracIssues { issues })
            }
            Request::RicracIssue { workspace, issue } => {
                let read = hub.ricrac.issue(hub.store(), &workspace, &issue).await;
                read.map(|detail| Message::RicracIssueDetail { detail: Box::new(detail) })
            }
            Request::RicracUpdate { workspace, issue, change } => {
                let changed = hub.ricrac.update(hub.store(), &workspace, &issue, &change).await;
                changed.map(|issue| Message::RicracIssue { issue })
            }
            Request::RicracComment { workspace, issue, body } => {
                let read = hub.ricrac.comment(hub.store(), &workspace, &issue, &body).await;
                read.map(|detail| Message::RicracIssueDetail { detail: Box::new(detail) })
            }
            Request::RicracCreate { workspace, issue } => {
                let filed = hub.ricrac.create(hub.store(), &workspace, &issue).await;
                filed.map(|issue| Message::RicracIssue { issue })
            }
            Request::ListDir { path, icons, hidden } => {
                files::list_dir(path.as_deref(), &hub.server_info().home, icons, hidden)
            }
            Request::Upload { name, size, poster_of } => {
                let saved =
                    files::receive_upload(&mut recv, &self.attachments, &name, size, poster_of.as_deref()).await;
                saved.map(|path| Message::Uploaded { path })
            }
        };
        if reply.is_ok() && !uses.is_empty() {
            kept::keep_uses(hub, &caller.sender(), uses, None).await;
        }
        let reply = reply.unwrap_or_else(|error| Message::Error { message: error_text(&error) });
        if asked.elapsed() > SLOW_REQUEST {
            tracing::warn!(kind, took_ms = asked.elapsed().as_millis() as u64, "answered a request slowly");
        }
        write_frame_packed(&mut send, &reply, caller.packed).await?;
        send.finish()?;
        Ok(())
    }
}

/// Answers one request of another server of the account.
async fn answer_link(hub: Arc<Hub>, server: &str, mut send: SendStream, mut recv: RecvStream) -> anyhow::Result<()> {
    let request: LinkRequest = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
    let media = match &request {
        LinkRequest::Media { id, urgent } => Some((id.clone(), *urgent)),
        _ => None,
    };
    let reply: LinkReply = hub.answer_link(server, request, &mut recv).await;
    write_frame(&mut send, &reply).await?;
    if let (Some((id, urgent)), LinkReply::Media { .. }) = (media, reply) {
        return hub.give_media(server, &id, urgent, send, recv).await;
    }
    send.finish()?;
    Ok(())
}

/// The name a request goes by on the wire, for the log.
fn kind_of(request: &Request) -> String {
    let value = serde_json::to_value(request).unwrap_or_default();
    value.get("type").and_then(|kind| kind.as_str()).unwrap_or_default().to_string()
}

/// The update in place, which the server restarts into once its agents have finished.
static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

#[derive(Clone)]
struct Installed {
    /// Where the program is: asked of the system once it is replaced, the answer is the old file.
    program: PathBuf,
    /// None for the latest release, whose version isn't known.
    version: Option<String>,
}

fn installed() -> Option<Installed> {
    INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// Whether `version` is to be installed over the server at `current`, with what is installed
/// already: only a newer one, and never over the latest of an update asked for by hand.
fn installs(current: &str, installed: Option<Option<&str>>, version: &str) -> bool {
    match installed {
        None => update::is_older(current, version),
        Some(None) => false,
        Some(Some(installed)) => update::is_older(installed, version),
    }
}
/// The installed update is to restart the server at once.
static RESTART_NOW: Notify = Notify::const_new();
/// Becomes true just before the server restarts.
static RESTARTING: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));

/// Installs the latest release while telling the client how far the download is, then starts the
/// new program in this one's place: once the agents have finished, or at once when the client says
/// so. Without `when`, as older clients ask, it refuses while agents work.
async fn update_server(mut send: SendStream, hub: Arc<Hub>, when: Option<RestartWhen>) -> anyhow::Result<()> {
    if installed().is_none() {
        let refusal = if !update::restarts_by_itself() {
            Some("This server runs in a terminal. Update it by running the install command on its machine again.")
        } else if when.is_none() && hub.any_running().await {
            Some("Agents are still working. Update your server when they have finished.")
        } else if hub.updating.swap(true, Ordering::SeqCst) {
            Some("This server is already updating.")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            write_frame(&mut send, &Message::Error { message: refusal.to_string() }).await?;
            send.finish()?;
            return Ok(());
        }
        hub.set_update(Some(ServerUpdate::Installing { percent: None }));
        // Its agents come up to date with it, and it restarts once they have.
        hub.update_agents_behind();
        let installed = match std::env::current_exe() {
            Ok(program) => install(Some(&mut send), &hub, None, program).await,
            Err(error) => Err(error.into()),
        };
        hub.updating.store(false, Ordering::SeqCst);
        let program = match installed {
            Ok(program) => program,
            Err(error) => {
                hub.set_update(None);
                write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
                send.finish()?;
                return Ok(());
            }
        };
        *INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some(Installed { program: program.clone(), version: None });
        tokio::spawn(restart_when_idle(hub.clone(), program));
    }
    if when == Some(RestartWhen::Now) {
        RESTART_NOW.notify_one();
    }
    let mut restarting = RESTARTING.subscribe();
    if when.is_some() && !*restarting.borrow() && hub.any_running().await {
        let _ = write_frame(&mut send, &Message::UpdateWaiting).await;
    }
    let _ = restarting.wait_for(|restarting| *restarting).await;
    let _ = write_frame(&mut send, &Message::Ok).await;
    let _ = send.finish();
    let _ = tokio::time::timeout(RESTART_AFTER, send.stopped()).await;
    drop(restarting);
    Ok(())
}

/// Updates the server to `version`, as it does by itself or as a client asked while it was off, and
/// restarts it once no agent works. A newer release than one installed and waiting takes its place,
/// so the server restarts once, into the newest. Nothing to do when it is there already or an update
/// is under way.
pub(crate) async fn update_to(hub: Arc<Hub>, version: &str) -> anyhow::Result<()> {
    let waiting = installed();
    let waiting_version = waiting.as_ref().map(|installed| installed.version.as_deref());
    if !update::restarts_by_itself() || !installs(env!("CARGO_PKG_VERSION"), waiting_version, version) {
        return Ok(());
    }
    if hub.updating.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    tracing::info!(version, "installing an update");
    hub.set_update(Some(ServerUpdate::Installing { percent: None }));
    hub.update_agents_behind();
    let program = match &waiting {
        Some(waiting) => Ok(waiting.program.clone()),
        None => std::env::current_exe().map_err(anyhow::Error::from),
    };
    let installed = match program {
        Ok(program) => install(None, &hub, Some(version), program).await,
        Err(error) => Err(error),
    };
    hub.updating.store(false, Ordering::SeqCst);
    let still_waiting = || if waiting.is_some() { Some(ServerUpdate::Waiting) } else { None };
    let program = installed.inspect_err(|_| hub.set_update(still_waiting()))?;
    *INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
        Some(Installed { program: program.clone(), version: Some(version.to_string()) });
    match waiting {
        Some(_) => hub.set_update(Some(ServerUpdate::Waiting)),
        None => {
            tokio::spawn(restart_when_idle(hub, program));
        }
    }
    Ok(())
}

/// Puts the release of `version`, or the latest, in place of the program, telling the client that
/// asked how far the download is, and every client each percent. Answers with where the program is.
async fn install(
    mut send: Option<&mut SendStream>,
    hub: &Hub,
    version: Option<&str>,
    program: PathBuf,
) -> anyhow::Result<PathBuf> {
    let download_url = update::download_url(version);
    let (reports, mut progress) = tokio::sync::mpsc::unbounded_channel();
    let installing = tokio::spawn({
        let program = program.clone();
        async move {
            let report = |received, total| {
                let _ = reports.send((received, total));
            };
            update::install_latest(&download_url, &program, report).await
        }
    });
    let mut shown = None;
    while let Some((received, total)) = progress.recv().await {
        let percent = total.filter(|total| *total > 0).map(|total| (received * 100 / total).min(100) as u8);
        if percent != shown {
            shown = percent;
            hub.set_update(Some(ServerUpdate::Installing { percent }));
        }
        // The client may have gone; the update goes on without it.
        if let Some(send) = send.as_deref_mut() {
            let _ = write_frame(send, &Message::Updating { received, total }).await;
        }
    }
    installing.await??;
    Ok(program)
}

/// Starts the installed program once no agent works, or at once when asked: the agents are then
/// stopped, and their threads continue after the restart. A newer release that is being put in
/// place meanwhile is waited for.
async fn restart_when_idle(hub: Arc<Hub>, program: PathBuf) {
    let mut now = false;
    if hub.any_running().await {
        hub.set_update(Some(ServerUpdate::Waiting));
    }
    while !now && hub.any_running().await {
        tokio::select! {
            _ = tokio::time::sleep(IDLE_CHECK) => {}
            _ = RESTART_NOW.notified() => now = true,
        }
    }
    // An agent's update stopped halfway could leave its CLI broken.
    while hub.updating.load(Ordering::SeqCst) || hub.agents_updating() {
        tokio::time::sleep(IDLE_CHECK).await;
    }
    hub.set_update(Some(ServerUpdate::Restarting));
    hub.close(now).await;
    RESTARTING.send_replace(true);
    tracing::info!("updated; starting the new server");
    let _ = tokio::time::timeout(RESTART_AFTER, RESTARTING.closed()).await;
    update::request_restart(program);
}

/// Commits, pushes and the like, telling the client each stage as it starts. The run goes on when
/// the client has gone.
async fn git_run(mut send: SendStream, hub: Arc<Hub>, project_id: String, run: GitRun) -> anyhow::Result<()> {
    let (stages, mut started) = tokio::sync::mpsc::unbounded_channel();
    let running = tokio::spawn(async move {
        let report = |stage| {
            let _ = stages.send(stage);
        };
        hub.git_run(&project_id, run, report).await
    });
    while let Some(stage) = started.recv().await {
        let _ = write_frame(&mut send, &Message::GitProgress { stage }).await;
    }
    let reply = running.await?.unwrap_or_else(|error| Message::Error { message: error_text(&error) });
    write_frame(&mut send, &reply).await?;
    send.finish()?;
    Ok(())
}

/// Sends the file, one of a moved thread as it comes from the server the thread was on.
async fn send_media(mut send: SendStream, hub: &Arc<Hub>, backup: &Backup, id: &str) -> anyhow::Result<()> {
    if !hub.media.has(id) {
        if let Some(arriving) = hub.media_arriving(id).await {
            write_frame(&mut send, &Message::Media { size: arriving.size }).await?;
            arriving.pass_on(&mut send).await?;
            send.finish()?;
            return Ok(());
        }
        if !hub.media.has(id)
            && let Err(error) = backup.fetch_media(id).await
        {
            tracing::warn!(id, "couldn't fetch a file from the bucket: {error:#}");
        }
    }
    let (file, size) = match hub.media.open(id).await {
        Ok(opened) => opened,
        Err(error) => {
            let message = hub.why_media_waits(id).await.unwrap_or_else(|| error_text(&error));
            write_frame(&mut send, &Message::Error { message }).await?;
            send.finish()?;
            return Ok(());
        }
    };
    write_frame(&mut send, &Message::Media { size }).await?;
    tokio::io::copy(&mut file.take(size), &mut send).await?;
    send.finish()?;
    Ok(())
}

async fn send_file(
    mut send: SendStream,
    hub: &Hub,
    project_id: &str,
    thread_id: Option<&str>,
    path: &str,
    blob: Option<&str>,
) -> anyhow::Result<()> {
    let (file, kind, size, sent) = match hub.open_file(project_id, thread_id, path, blob).await {
        Ok(opened) => opened,
        Err(error) => {
            write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
            send.finish()?;
            return Ok(());
        }
    };
    write_frame(&mut send, &Message::File { kind, size, sent }).await?;
    tokio::io::copy(&mut file.take(sent), &mut send).await?;
    send.finish()?;
    Ok(())
}

/// Sends the transcript of a removed server's thread from the copy, in pieces, and ends.
async fn open_copy(
    mut send: SendStream,
    hub: Arc<Hub>,
    origin: String,
    thread_id: String,
    packed: bool,
) -> anyhow::Result<()> {
    let pieces = tokio::task::spawn_blocking(move || hub.store().copied_transcript(&origin, &thread_id)).await?;
    match pieces {
        Ok(pieces) => {
            for items in pieces {
                write_frame_packed(&mut send, &Message::Items { items }, packed).await?;
            }
        }
        Err(error) => write_frame(&mut send, &Message::Error { message: error.to_string() }).await?,
    }
    send.finish()?;
    Ok(())
}

async fn follow_list(mut send: SendStream, hub: &Arc<Hub>, cursor: Option<&str>, packed: bool) -> anyhow::Result<()> {
    hub.refresh_models_soon();
    let asked = Instant::now();
    let subscription = hub.subscribe(cursor).await;
    tracing::info!(took_ms = asked.elapsed().as_millis() as u64, "sending the thread list");
    write_frame_packed(&mut send, &subscription.first, packed).await?;
    follow_with(send, subscription.updates, packed, |message| message).await
}

async fn follow_thread(mut send: SendStream, subscription: ThreadSubscription, packed: bool) -> anyhow::Result<()> {
    let opened =
        Message::Opened { reset: subscription.reset, activity: subscription.activity, start: subscription.start };
    write_frame(&mut send, &opened).await?;
    for items in subscription.items.chunks(ITEMS_PER_MESSAGE) {
        write_frame_packed(&mut send, &Message::Items { items: items.to_vec() }, packed).await?;
    }
    write_frame(&mut send, &Message::Synced { rev: subscription.rev }).await?;
    follow_with(send, subscription.updates, packed, move |message| match std::sync::Arc::unwrap_or_clone(message) {
        Message::Items { items } => Message::Items { items: items.into_iter().map(history::for_client).collect() },
        // A client from before `TextDone` is sent the whole item, as it was before.
        Message::TextDone { whole: Some(item), .. } if !packed => Message::Items { items: vec![*item] },
        other => other,
    })
    .await
}

/// Sends the tool call, then what it prints, until it ends or the client stops listening.
async fn follow_tool(mut send: SendStream, hub: &Arc<Hub>, thread_id: &str, item_id: &str) -> anyhow::Result<()> {
    let mut changes = match hub.watch_printed(thread_id).await {
        Ok(changes) => changes,
        Err(error) => {
            write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
            return Ok(send.finish()?);
        }
    };
    loop {
        let (item, mut known) = match hub.printing(thread_id, item_id).await {
            Ok(printing) => printing,
            Err(error) => {
                write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
                break;
            }
        };
        let runs = matches!(&item.kind, ItemKind::Tool { call } if call.status == ToolStatus::Running);
        write_frame(&mut send, &Message::Item { item }).await?;
        if !runs {
            break;
        }
        loop {
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return Ok(send.finish()?) },
                _ = send.stopped() => return Ok(()),
            }
            tokio::time::sleep(pacing::PRINT_EVERY).await;
            let Some((text, printed)) = hub.printed_after(thread_id, item_id, known).await else { break };
            known = printed;
            if !text.is_empty() {
                write_frame(&mut send, &Message::ToolOutput { id: item_id.to_string(), text }).await?;
            }
        }
    }
    send.finish()?;
    Ok(())
}

/// Sends the samples kept, then each new one alone, until the client stops listening.
async fn follow_stats(mut send: SendStream) -> anyhow::Result<()> {
    let mut stats = stats::watch();
    let first = stats.borrow_and_update().clone();
    write_frame(&mut send, &Message::Stats { stats: first }).await?;
    loop {
        tokio::select! {
            changed = stats.changed() => {
                if changed.is_err() {
                    break;
                }
                let mut latest = stats.borrow_and_update().clone();
                latest.samples = latest.samples.split_off(latest.samples.len().saturating_sub(1));
                write_frame(&mut send, &Message::Stats { stats: latest }).await?;
            }
            _ = send.stopped() => break,
        }
    }
    send.finish()?;
    Ok(())
}

/// Sends each alert as it happens, until the client stops listening.
async fn follow_alerts(
    mut send: SendStream,
    mut alerts: tokio::sync::broadcast::Receiver<motile_protocol::alerts::Alert>,
) -> anyhow::Result<()> {
    loop {
        tokio::select! {
            alert = alerts.recv() => match alert {
                Ok(alert) => write_frame(&mut send, &Message::Alert { alert }).await?,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            _ = send.stopped() => break,
        }
    }
    send.finish()?;
    Ok(())
}

/// Sends each project's skills as they change, until the client stops listening.
async fn follow_skills(
    mut send: SendStream,
    mut skills: tokio::sync::broadcast::Receiver<Message>,
) -> anyhow::Result<()> {
    loop {
        tokio::select! {
            changed = skills.recv() => match changed {
                Ok(message) => write_frame(&mut send, &message).await?,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            _ = send.stopped() => break,
        }
    }
    send.finish()?;
    Ok(())
}

/// Sends every update as `prepare` makes it, until the client stops listening.
async fn follow_with<T: Clone>(
    mut send: SendStream,
    mut updates: tokio::sync::broadcast::Receiver<T>,
    packed: bool,
    prepare: impl Fn(T) -> Message,
) -> anyhow::Result<()> {
    loop {
        tokio::select! {
            update = updates.recv() => match update {
                Ok(message) => write_frame_packed(&mut send, &prepare(message), packed).await?,
                // A client that fell behind opens the stream again and catches up from its revision.
                Err(RecvError::Lagged(_)) | Err(RecvError::Closed) => break,
            },
            _ = send.stopped() => break,
        }
    }
    send.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use motile_protocol::identity::DeviceKey;

    use super::{BindOptions, bind, installs, is_own_address};

    #[test]
    fn only_this_machines_addresses_are_its_own() {
        for own in ["127.0.0.1", "::ffff:127.0.0.1"] {
            assert!(is_own_address(own.parse().unwrap()), "{own}");
        }
        for other in ["192.0.2.1", "2001:db8::1"] {
            assert!(!is_own_address(other.parse().unwrap()), "{other}");
        }
    }

    #[test]
    fn a_newer_release_takes_the_place_of_one_that_waits_and_nothing_older_does() {
        assert!(installs("0.1.10", None, "0.1.12"), "nothing waits");
        assert!(!installs("0.1.12", None, "0.1.12"), "the server is on it");
        assert!(installs("0.1.10", Some(Some("0.1.11")), "0.1.12"), "a newer one replaces the one that waits");
        assert!(!installs("0.1.10", Some(Some("0.1.12")), "0.1.12"));
        assert!(!installs("0.1.10", Some(Some("0.1.12")), "0.1.11"));
        assert!(!installs("0.1.10", Some(None), "0.1.12"), "the latest asked for by hand waits");
    }

    /// A free port below those the systems hand out, so no other test is given it meanwhile.
    fn free_port() -> u16 {
        let first = 20_000 + (std::process::id() % 10_000) as u16;
        (first..32_000).find(|port| std::net::UdpSocket::bind(("0.0.0.0", *port)).is_ok()).unwrap()
    }

    #[tokio::test]
    async fn bind_takes_the_preferred_port_and_falls_back_when_taken() {
        let options = BindOptions { local_only: true, preferred_port: Some(free_port()), ..BindOptions::default() };
        let port_of = |endpoint: &iroh::Endpoint| {
            endpoint.bound_sockets().iter().find(|addr| addr.is_ipv4()).map(|addr| addr.port())
        };
        let first = bind(&DeviceKey::generate(), &options).await.unwrap();
        assert_eq!(port_of(&first), options.preferred_port);
        let second = bind(&DeviceKey::generate(), &options).await.unwrap();
        assert_ne!(port_of(&second), options.preferred_port);
        first.close().await;
        second.close().await;
    }
}
