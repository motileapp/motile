//! The iroh endpoint clients connect to. A connection is accepted only from a device linked to the
//! server's account; every stream on it carries one request. The account's other servers connect on
//! `LINK_ALPN`, for what their agents do here and this server's agents do there.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, SecretKey};
use motile_protocol::activity;
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::identity::DeviceKey;
use motile_protocol::link::{LINK_ALPN, LinkReply, LinkRequest};
use motile_protocol::voice::ModelAction;
use motile_protocol::wire::{
    Actor, ClientRecord, ConnectionPath, Message, Request, RestartWhen, ServerUpdate, WriterPurpose,
};
use motile_protocol::{ALPN, error_text, now};
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};

use crate::access::Access;
use crate::activity::{self as kept, Sender};
use crate::alerts::Alerts;
use crate::backup::Backup;
use crate::hub::{GitRun, Hub, ListSubscription, NewMessage, ThreadSubscription};
use crate::media::MediaStore;
use crate::store::Reserved;
use crate::terminal::View as TerminalView;
use crate::{cutover, files, history, linear, ricrac, stats, ui_tools, update};

const NOT_LINKED: u32 = 403;
const RECHECK_ACCESS_EVERY: Duration = Duration::from_secs(30);
/// Long enough for the client to hear that the update is installed.
const RESTART_AFTER: Duration = Duration::from_millis(500);
/// How often an installed update looks whether the agents have finished.
const IDLE_CHECK: Duration = Duration::from_secs(2);
const HANDS_OVER_AFTER: Duration = Duration::from_millis(100);
/// How long an update that can't hand the server over yet waits before each next try. What stops
/// a try is mostly a moment's work, as an alert on its way.
const HANDS_OVER_AGAIN_AFTER: [Duration; 6] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
];
/// A long transcript is sent in pieces so the client can show the first ones while the rest travel.
const ITEMS_PER_MESSAGE: usize = 200;
/// What a request sent again is answered with when its reply isn't known: it is no longer kept, or
/// the server stopped while it ran.
const EXPIRED: &str = "How this ended isn't known: it was sent long ago, or your server stopped while doing it. Check the thread to see whether it was done.";
/// How long a request sent again waits for the one that runs with its id.
const ONCE_WAITS: Duration = Duration::from_secs(120);
const ONCE_POLL: Duration = Duration::from_millis(100);
/// How long an update waits for a reply it holds up to reach the other side.
const REPLY_ARRIVES_WITHIN: Duration = Duration::from_secs(1);
/// A request that takes longer than this to answer is logged.
const SLOW_REQUEST: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct BindOptions {
    /// No relays and no address lookup: reachable only at the addresses it is bound to.
    pub local_only: bool,
    pub port: Option<u16>,
}

pub async fn bind(key: &DeviceKey, options: &BindOptions) -> anyhow::Result<Endpoint> {
    let builder = match options.local_only {
        true => Endpoint::builder(presets::Minimal),
        false => Endpoint::builder(presets::N0),
    };
    let mut builder =
        builder.secret_key(SecretKey::from_bytes(&key.to_bytes())).alpns(vec![ALPN.to_vec(), LINK_ALPN.to_vec()]);
    if let Some(port) = options.port {
        builder = builder.bind_addr(format!("0.0.0.0:{port}"))?;
    }
    builder.bind().await.context("The network endpoint couldn't be opened.")
}

/// The client a stream came from: its device, and the connection, which says how it is reached.
struct Caller {
    device: String,
    connection: Connection,
}

impl Caller {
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

#[derive(Clone)]
pub struct Server {
    pub hub: Arc<Hub>,
    pub access: Arc<Access>,
    pub alerts: Arc<Alerts>,
    pub attachments: PathBuf,
    pub backup: Arc<Backup>,
    pub voice: Arc<crate::voice::Voice>,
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
        self.hub.client_connected(&device);
        let caller = Arc::new(Caller { device: device.clone(), connection: connection.clone() });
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
        self.hub.client_disconnected(&device);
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

    async fn handle_stream(self, caller: &Caller, mut send: SendStream, mut recv: RecvStream) -> anyhow::Result<()> {
        let request: Request = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
        let changes = match &request {
            Request::Once { request, .. } => answers_once(request),
            request => answers_once(request),
        };
        // While the server is frozen for an update, what changes something waits for the new program.
        let _admitted = match changes {
            true => Some(cutover::admit().await),
            false => None,
        };
        let (request, once) = match request {
            Request::Once { id, acked, request } => match self.reserve(caller, &id, acked, &request).await {
                Ok(()) => (*request, Some(id)),
                Err(reply) => {
                    write_frame(&mut send, &*reply).await?;
                    send.finish()?;
                    return Ok(());
                }
            },
            request => (request, None),
        };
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
            Request::Once { .. } => Err(anyhow::anyhow!("A request can't be sent once inside another.")),
            Request::Ping => Ok(Message::Pong),
            Request::WatchStats => return follow_stats(send).await,
            Request::WatchAlerts { after } => return follow_alerts(send, self.alerts.watch(after)).await,
            Request::WatchVoice => return self.voice.follow(send).await,
            Request::Voice { engine, language, translate, prompt } => {
                let _dictating = cutover::work_unless_frozen("a dictation").await;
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
            Request::WatchScreen { width, height } => return hub.screen().serve(width, height, send, recv).await,
            Request::OpenTerminal { thread_id, terminal_id, cols, rows, create, project_id, stream } => {
                let (start, view) = (create.then_some(project_id), TerminalView { cols, rows, stream });
                return hub.open_terminal(&thread_id, &terminal_id, view, start, send, recv).await;
            }
            Request::CloseTerminal { thread_id, terminal_id, force } => {
                Ok(hub.close_terminal(&thread_id, &terminal_id, force).await)
            }
            Request::Subscribe => {
                hub.refresh_models_soon();
                let asked = Instant::now();
                let subscription = hub.subscribe().await;
                tracing::info!(took_ms = asked.elapsed().as_millis() as u64, "sending the thread list");
                return follow_list(send, subscription).await;
            }
            Request::UpdateServer { when } => return update_server(send, hub.clone(), when).await,
            Request::GitRun { project_id, action, thread_id, message, paths, new_branch } => {
                let run = GitRun { action, thread_id, message, paths, new_branch };
                return git_run(send, hub.clone(), project_id, run).await;
            }
            Request::Media { id } => {
                if !hub.media.has(&id)
                    && let Err(error) = self.backup.fetch_media(&id).await
                {
                    tracing::warn!(id, "couldn't fetch a file from the bucket: {error:#}");
                }
                return send_media(send, &hub.media, &id).await;
            }
            Request::SetBackup { bucket } => self.backup.set(bucket).await.map(|_| Message::Ok),
            Request::ReadFile { project_id, thread_id, path, blob } => {
                return send_file(send, hub, &project_id, thread_id.as_deref(), &path, blob.as_deref()).await;
            }
            Request::Open { thread_id, since } => match hub.open(&thread_id, since).await {
                Ok(subscription) => return follow_thread(send, subscription).await,
                Err(error) => Err(error),
            },
            Request::History { thread_id, page } => hub.history(&thread_id, &page).await,
            Request::ToolCall { thread_id, item_id } => hub.tool_call(&thread_id, &item_id).await,
            Request::Send { thread_id, new_thread, text, attachments, now, context, message_id, side_chats } => {
                let message = NewMessage {
                    attachments,
                    now,
                    context,
                    message_id,
                    side_chats,
                    ..NewMessage::from_client(text, caller.sender())
                };
                if let Some(thread_id) = &thread_id {
                    hub.wake(thread_id).await;
                }
                hub.send(thread_id, new_thread, message).await.map(|thread_id| Message::Sent { thread_id })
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
            Request::Continue { thread_id } => {
                hub.continue_thread(&thread_id, Ok(caller.sender())).await.map(|_| Message::Ok)
            }
            Request::Stop { thread_id } => {
                hub.stop(&thread_id, Actor::device(&caller.device)).await;
                Ok(Message::Ok)
            }
            Request::Update { thread_id, change } => {
                hub.update(&thread_id, change, Actor::device(&caller.device)).await.map(|_| Message::Ok)
            }
            Request::Delete { thread_id } => hub.delete(&thread_id).await.map(|_| Message::Ok),
            Request::AddProject { path } => {
                let _adding = cutover::work_now("adding a project");
                hub.add_project(&path).await.map(|_| Message::Ok)
            }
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
            Request::Skills { project_id } => hub.skills(&project_id).await,
            Request::GitStatus { project_id, thread_id, fetch } => {
                hub.refresh_icon_soon(&project_id);
                hub.git_status(&project_id, thread_id.as_deref(), fetch).await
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
                hub.usage(since, until, bucket_secs, utc_offset_secs, &removed)
            }
            Request::ActivityReport { since, until, bucket_secs, utc_offset_secs, removed } => {
                hub.activity(since, until, bucket_secs, utc_offset_secs, &removed)
            }
            Request::Hello { client } => {
                let record = ClientRecord { device: caller.device.clone(), client, seen_at: now(), connected: false };
                hub.store().save_client(&record).map(|_| Message::Ok).map_err(Into::into)
            }
            Request::Engaged { stretches } => {
                hub.store().save_engaged(&caller.device, &stretches).map(|_| Message::Ok).map_err(Into::into)
            }
            Request::Limits => Ok(hub.limits().await),
            Request::UseLimitReset { account_id, reset } => {
                hub.use_limit_reset(&account_id, &reset).await.map(|agents| Message::Limits { agents })
            }
            Request::GatewayLimitReset { agent, account } => {
                Ok(Message::Limits { agents: hub.gateway_limit_reset(agent, account.as_deref()).await })
            }
            Request::RefreshModels => {
                hub.refresh_models_soon();
                Ok(Message::Ok)
            }
            Request::SaveAgentAccount { account } => hub.save_agent_account(account).await.map(|_| Message::Ok),
            Request::RemoveAgentAccount { id } => hub.remove_agent_account(&id).await.map(|_| Message::Ok),
            Request::MakeAgentAccountDefault { id } => hub.make_agent_account_default(&id).map(|_| Message::Ok),
            Request::StartSignIn { account } => hub.start_sign_in(account).await,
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
            Request::Watermarks => {
                let (hub, deleted, bucket) = (hub.clone(), self.access.deleted().await, self.backup.origins());
                tokio::task::spawn_blocking(move || {
                    hub.store().drop_origins(&deleted)?;
                    hub.watermarks(bucket)
                })
                .await?
            }
            Request::Changes { origin, after } => {
                let hub = hub.clone();
                tokio::task::spawn_blocking(move || hub.changes(origin.as_deref(), after)).await?
            }
            Request::Apply { origin, name, platform, batch, reset } => {
                if self.access.is_deleted(&origin).await {
                    Err(anyhow::anyhow!("That server was deleted completely."))
                } else {
                    let (hub, bucket) = (hub.clone(), self.backup.origins());
                    tokio::task::spawn_blocking(move || {
                        hub.store().apply(&origin, &name, &platform, &batch, reset)?;
                        hub.watermarks(bucket)
                    })
                    .await?
                }
            }
            Request::Copies { origin } => {
                let hub = hub.clone();
                let copies = tokio::task::spawn_blocking(move || hub.store().copies(&origin)).await?;
                copies.map(|(projects, threads)| Message::Copies { projects, threads }).map_err(Into::into)
            }
            Request::OpenCopy { origin, thread_id } => return open_copy(send, hub.clone(), origin, thread_id).await,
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
                let _acting = cutover::work_now("a pull request action");
                hub.pull_request_action(&project_id, thread_id.as_deref(), number, action, method, text.as_deref())
                    .await
            }
            Request::ListFiles { project_id, thread_id, path } => {
                hub.list_files(&project_id, thread_id.as_deref(), &path).await
            }
            Request::SetTextModel { model } => hub.set_writer(WriterPurpose::Text, model, None).map(|_| Message::Ok),
            Request::SetWriter { purpose, model, effort } => {
                hub.set_writer(purpose, model, effort).map(|_| Message::Ok)
            }
            Request::SetContinueSettings { after_limits, after_restarts } => {
                hub.set_continue_settings(after_limits, after_restarts).map(|_| Message::Ok)
            }
            Request::SetComputerUse { enabled } => hub.set_computer_use(enabled).map(|_| Message::Ok),
            Request::SetAutoUpdate { enabled } => hub.set_auto_update(enabled).map(|_| Message::Ok),
            Request::ReleaseFound => {
                hub.release_found();
                Ok(Message::Ok)
            }
            Request::SetAllServers { settings } => hub.set_all_servers(settings).map(|_| Message::Ok),
            Request::SetServerMap { map } => hub.set_server_map(map).map(|_| Message::Ok),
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
            Request::SetBranchInstructions { instructions } => {
                hub.set_branch_instructions(instructions).map(|_| Message::Ok)
            }
            Request::SetProjectSetup { project_id, script } => {
                hub.set_project_setup(&project_id, script).await.map(|_| Message::Ok)
            }
            Request::NewProject { name } => {
                hub.new_project(&name).await.map(|project_id| Message::ProjectAdded { project_id })
            }
            Request::GithubStatus => Ok(Message::Github { state: hub.github().await }),
            Request::GithubRepos => hub.github_repos().await,
            Request::CloneRepo { repo } => {
                let _cloning = cutover::work_now("cloning a repository");
                hub.clone_repo(&repo).await.map(|project_id| Message::ProjectAdded { project_id })
            }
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
                let _uploading = cutover::work_unless_frozen("an upload").await;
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
        if let Some(id) = once {
            let (store, device, kept) = (hub.store_arc(), caller.device.clone(), serde_json::to_string(&reply)?);
            let finished = tokio::task::spawn_blocking(move || store.finish_request(&device, &id, &kept)).await?;
            if let Err(error) = finished {
                tracing::error!("couldn't keep a request's reply: {error:#}");
            }
        }
        write_frame(&mut send, &reply).await?;
        send.finish()?;
        Ok(())
    }
}

impl Server {
    /// Takes the id of a request sent once, or answers with what became of it.
    async fn reserve(
        &self,
        caller: &Caller,
        id: &str,
        mut acked: Vec<String>,
        request: &Request,
    ) -> Result<(), Box<Message>> {
        let refusal = |message: String| Box::new(Message::Error { message });
        if !answers_once(request) {
            return Err(refusal("This request can't be sent once.".to_string()));
        }
        let (store, device) = (self.hub.store_arc(), caller.device.clone());
        let id = id.to_string();
        let mut waited = Duration::ZERO;
        loop {
            let (store, device, id, acked) = (store.clone(), device.clone(), id.clone(), std::mem::take(&mut acked));
            let reserved = tokio::task::spawn_blocking(move || {
                if !acked.is_empty() {
                    store.acknowledge_requests(&device, &acked)?;
                }
                store.reserve_request(&device, &id, now())
            })
            .await;
            let reserved = match reserved {
                Ok(Ok(reserved)) => reserved,
                Ok(Err(error)) => return Err(refusal(format!("The request couldn't be kept: {error}"))),
                Err(error) => return Err(refusal(error.to_string())),
            };
            match reserved {
                Reserved::New => return Ok(()),
                Reserved::Done(Some(reply)) => {
                    return Err(Box::new(serde_json::from_str(&reply).unwrap_or(Message::Ok)));
                }
                Reserved::Done(None) => return Err(refusal(EXPIRED.to_string())),
                Reserved::Running if waited >= ONCE_WAITS => return Err(refusal(EXPIRED.to_string())),
                Reserved::Running => {
                    tokio::time::sleep(ONCE_POLL).await;
                    waited += ONCE_POLL;
                }
            }
        }
    }
}

/// A request sent once must have one reply, which the server keeps.
fn answers_once(request: &Request) -> bool {
    !matches!(
        request,
        Request::Once { .. }
            | Request::Subscribe
            | Request::Open { .. }
            | Request::WatchStats
            | Request::WatchAlerts { .. }
            | Request::WatchVoice
            | Request::Voice { .. }
            | Request::WatchScreen { .. }
            | Request::OpenTerminal { .. }
            | Request::UpdateServer { .. }
            | Request::GitRun { .. }
            | Request::Media { .. }
            | Request::ReadFile { .. }
            | Request::OpenCopy { .. }
            | Request::Upload { .. }
    )
}

/// Answers one request of another server of the account.
async fn answer_link(hub: Arc<Hub>, server: &str, mut send: SendStream, mut recv: RecvStream) -> anyhow::Result<()> {
    let request: LinkRequest = read_frame(&mut recv).await?.context("The stream ended before a request.")?;
    let _admitted = cutover::admit().await;
    let reply: LinkReply = hub.answer_link(server, request, &mut recv).await;
    write_frame(&mut send, &reply).await?;
    send.finish()?;
    // An update waits until the reply arrived, so that what it answers isn't sent again.
    let _ = tokio::time::timeout(REPLY_ARRIVES_WITHIN, send.stopped()).await;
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
    /// The new program takes over in place, with everything that runs: nothing waits for the agents.
    takes_over: bool,
}

fn installed() -> Option<Installed> {
    INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// Whether the update that is installed takes over in place; None while none is.
pub(crate) fn installed_takes_over() -> Option<bool> {
    installed().map(|installed| installed.takes_over)
}

/// What the clients are told of an installed update while it isn't starting: one that takes over
/// in place is still updating, one that restarts waits for the agents.
fn set_installed_takes_over(takes_over: bool) {
    if let Some(installed) = INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
        installed.takes_over = takes_over;
    }
}

fn resting(takes_over: bool) -> ServerUpdate {
    if takes_over { ServerUpdate::Installing { percent: None } } else { ServerUpdate::Waiting }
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
/// A newer release took the installed one's place, which the update looks at again.
static REPLACED: Notify = Notify::const_new();
/// Becomes true just before the server restarts.
static RESTARTING: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));

/// Installs the latest release while telling the client how far the download is, then starts the
/// new program in this one's place: once the agents have finished, or at once when the client says
/// so. Without `when`, as older clients ask, it refuses while agents work.
async fn update_server(mut send: SendStream, hub: Arc<Hub>, when: Option<RestartWhen>) -> anyhow::Result<()> {
    if installed().is_none() {
        let refusal = if when.is_none() && hub.any_running().await {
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
        // An update by itself may have installed one meanwhile, which this request then follows.
        if installed().is_some() {
            hub.updating.store(false, Ordering::SeqCst);
        } else {
            hub.set_update(Some(ServerUpdate::Installing { percent: None }));
            let installed = match cutover::program() {
                Ok(program) => install(Some(&mut send), &hub, None, program).await,
                Err(error) => Err(error.into()),
            };
            let program = match installed {
                Ok(program) => program,
                Err(error) => {
                    hub.set_update(None);
                    hub.updating.store(false, Ordering::SeqCst);
                    write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
                    send.finish()?;
                    return Ok(());
                }
            };
            // Held until it is known whether the program takes over, which the update then follows.
            let takes_over = takes_over(&hub, &program).await;
            *INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                Some(Installed { program: program.clone(), version: None, takes_over });
            hub.updating.store(false, Ordering::SeqCst);
            tokio::spawn(restart_when_idle(hub.clone(), program));
        }
    }
    if when == Some(RestartWhen::Now) {
        RESTART_NOW.notify_one();
    }
    let mut restarting = RESTARTING.subscribe();
    let takes_over = installed().is_some_and(|installed| installed.takes_over);
    if when.is_some() && !takes_over && !*restarting.borrow() && hub.any_running().await {
        let _ = write_frame(&mut send, &Message::UpdateWaiting).await;
    }
    let _ = restarting.wait_for(|restarting| *restarting).await;
    let _ = write_frame(&mut send, &Message::Ok).await;
    let _ = send.finish();
    Ok(())
}

/// Updates the server to `version`, as it does by itself or as a client asked while it was off: in
/// place at once, or else once no agent works. A newer release than one installed and waiting takes
/// its place, so the server starts once, into the newest. An update under way is waited for when
/// the server updates `by_itself`, or else refused, as a server's request would hold up a handover.
/// Nothing is done when it is there already, or auto-update was turned off meanwhile.
pub(crate) async fn update_to(hub: Arc<Hub>, version: &str, by_itself: bool) -> anyhow::Result<()> {
    if by_itself {
        hold_update(&hub).await;
    } else if hub.updating.swap(true, Ordering::SeqCst) {
        anyhow::bail!("This server is busy updating. The update is tried again.");
    }
    // Read while the update is held, so that no other request installs one meanwhile.
    let waiting = installed();
    let waiting_version = waiting.as_ref().map(|installed| installed.version.as_deref());
    if by_itself && !hub.auto_updates() || !installs(env!("CARGO_PKG_VERSION"), waiting_version, version) {
        hub.updating.store(false, Ordering::SeqCst);
        return Ok(());
    }
    tracing::info!(version, "installing an update");
    hub.set_update(Some(ServerUpdate::Installing { percent: None }));
    let program = match &waiting {
        Some(waiting) => Ok(waiting.program.clone()),
        None => cutover::program().map_err(anyhow::Error::from),
    };
    let installed = match program {
        Ok(program) => install(None, &hub, Some(version), program).await,
        Err(error) => Err(error),
    };
    // An update already installed goes on as it was, in place or once the agents finish.
    let still = waiting.as_ref().map(|waiting| resting(waiting.takes_over));
    let program = installed.inspect_err(|_| {
        hub.set_update(still);
        hub.updating.store(false, Ordering::SeqCst);
    })?;
    // Held until it is known whether the program takes over, which the update under way follows.
    let takes_over = takes_over(&hub, &program).await;
    *INSTALLED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
        Some(Installed { program: program.clone(), version: Some(version.to_string()), takes_over });
    // The update under way goes on with this release, in place or not as it can.
    if waiting.is_some() {
        hub.set_update(Some(resting(takes_over)));
    }
    hub.updating.store(false, Ordering::SeqCst);
    match waiting {
        Some(_) => REPLACED.notify_one(),
        None => drop(tokio::spawn(restart_when_idle(hub, program))),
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
    if installed().is_none() {
        cutover::keep_previous_program();
    }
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

/// Whether the installed program can take over in place: it reads this program's handoff, needs no
/// migration that has to run offline, and didn't fail to take over before. The server's own screen
/// can't be carried, and runs for as long as computer use is on.
async fn takes_over(hub: &Hub, program: &Path) -> bool {
    let Some(data) = cutover::data() else { return false };
    if !hub.updates_in_place() {
        tracing::info!("the server's own screen or port can't be carried, so the update waits for the agents");
        return false;
    }
    let version = match cutover::freeze::takes_over(program, data).await {
        Ok(version) => version,
        Err(error) => {
            tracing::info!("the update can't take over in place, so it waits for the agents: {error:#}");
            return false;
        }
    };
    if hub.store().setting(cutover::FAILED_TO_TAKE_OVER).as_deref() == Some(version.as_str()) {
        tracing::info!(version, "the update failed to take over in place before, so it waits for the agents");
        return false;
    }
    true
}

/// Hands the server over to the installed program, with everything that runs, trying again a few
/// times while it is busy with what can't be carried. `false` when it couldn't, with the update
/// held; `now` once the client asked to restart at once meanwhile.
async fn hand_over(hub: &Arc<Hub>, program: &Path, now: &mut bool) -> bool {
    let waits = HANDS_OVER_AGAIN_AFTER.iter().copied().map(Some).chain([None]);
    for wait in waits {
        // Held until the handover, so that no other release replaces the program it checked.
        hold_update(hub).await;
        // A newer release that took its place may not take over.
        let Some(data) = cutover::data().filter(|_| installed_takes_over() == Some(true)) else { return false };
        match cutover::freeze::prepare(hub, program, data, &RESTART_NOW).await {
            Ok(prepared) => {
                RESTARTING.send_replace(true);
                tracing::info!(version = prepared.version, "updated; handing the server over to the new program");
                hub.screen().end_sessions(HANDS_OVER_AFTER * 5).await;
                // The client that asked hears that the update is done before the server hangs up.
                tokio::time::sleep(HANDS_OVER_AFTER).await;
                update::request_handoff(prepared);
                return true;
            }
            Err(error) if error.is::<cutover::freeze::RestartNow>() => {
                *now = true;
                return false;
            }
            // Back from the freeze, the clients use the server again and see it as still updating:
            // nothing is to be stopped while it tries again.
            Err(error) => {
                tracing::warn!("couldn't hand the server over to the update yet: {error:#}");
                hub.set_update(Some(resting(true)));
            }
        }
        let Some(wait) = wait else { return false };
        hub.updating.store(false, Ordering::SeqCst);
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = REPLACED.notified() => {}
            _ = RESTART_NOW.notified() => *now = true,
        }
        if *now {
            hold_update(hub).await;
            return false;
        }
    }
    false
}

async fn hold_update(hub: &Hub) {
    while hub.updating.swap(true, Ordering::SeqCst) {
        tokio::time::sleep(IDLE_CHECK).await;
    }
}

/// Starts the installed program in this one's place: with everything that runs when it can take
/// over, or else once no agent works, or at once when asked: the agents are then stopped, and
/// their threads continue after the restart. A newer release that is being put in place meanwhile
/// is waited for.
async fn restart_when_idle(hub: Arc<Hub>, program: PathBuf) {
    let mut now = false;
    'installed: loop {
        if installed_takes_over() == Some(true) {
            if hand_over(&hub, &program, &mut now).await {
                return;
            }
            // From here the release whose handover failed restarts the server, as the clients are to show.
            set_installed_takes_over(false);
        } else {
            hold_update(&hub).await;
            if installed_takes_over() == Some(true) {
                hub.updating.store(false, Ordering::SeqCst);
                continue;
            }
        }
        // Shown while the update is held, so that it never hides a newer release that takes over in place.
        if hub.any_running().await {
            hub.set_update(Some(ServerUpdate::Waiting));
        }
        hub.updating.store(false, Ordering::SeqCst);
        while !now && hub.any_running().await {
            tokio::select! {
                _ = tokio::time::sleep(IDLE_CHECK) => {}
                _ = RESTART_NOW.notified() => now = true,
                // A newer release that takes over in place needn't wait for the agents.
                _ = REPLACED.notified() => if installed_takes_over() == Some(true) { continue 'installed },
            }
        }
        hold_update(&hub).await;
        // A newer release that takes over in place may have come meanwhile, or agents started again.
        if installed_takes_over() == Some(true) || !now && hub.any_running().await {
            hub.updating.store(false, Ordering::SeqCst);
            continue;
        }
        break;
    }
    hub.set_update(Some(ServerUpdate::Restarting));
    hub.close(now).await;
    RESTARTING.send_replace(true);
    tracing::info!("updated; starting the new server");
    tokio::time::sleep(RESTART_AFTER).await;
    update::request_restart(program);
}

/// Commits, pushes and the like, telling the client each stage as it starts. The run goes on when
/// the client has gone.
async fn git_run(mut send: SendStream, hub: Arc<Hub>, project_id: String, run: GitRun) -> anyhow::Result<()> {
    let (stages, mut started) = tokio::sync::mpsc::unbounded_channel();
    // Until the client has its answer, so that an update doesn't cut it off from what was done.
    let work = cutover::work("a git run").await;
    let running = tokio::spawn(async move {
        let report = |stage| {
            let _ = stages.send(stage);
        };
        (hub.git_run(&project_id, run, report).await, work)
    });
    while let Some(stage) = started.recv().await {
        let _ = write_frame(&mut send, &Message::GitProgress { stage }).await;
    }
    let (done, _work) = running.await?;
    let reply = done.unwrap_or_else(|error| Message::Error { message: error_text(&error) });
    write_frame(&mut send, &reply).await?;
    send.finish()?;
    let _ = tokio::time::timeout(REPLY_ARRIVES_WITHIN, send.stopped()).await;
    Ok(())
}

async fn send_media(mut send: SendStream, media: &MediaStore, id: &str) -> anyhow::Result<()> {
    let (file, size) = match media.open(id).await {
        Ok(opened) => opened,
        Err(error) => {
            write_frame(&mut send, &Message::Error { message: error_text(&error) }).await?;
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
async fn open_copy(mut send: SendStream, hub: Arc<Hub>, origin: String, thread_id: String) -> anyhow::Result<()> {
    let pieces = tokio::task::spawn_blocking(move || hub.store().copied_transcript(&origin, &thread_id)).await?;
    match pieces {
        Ok(pieces) => {
            for items in pieces {
                write_frame(&mut send, &Message::Items { items }).await?;
            }
        }
        Err(error) => write_frame(&mut send, &Message::Error { message: error.to_string() }).await?,
    }
    send.finish()?;
    Ok(())
}

async fn follow_list(mut send: SendStream, subscription: ListSubscription) -> anyhow::Result<()> {
    write_frame(&mut send, &subscription.first).await?;
    follow(send, subscription.updates).await
}

async fn follow_thread(mut send: SendStream, subscription: ThreadSubscription) -> anyhow::Result<()> {
    let opened =
        Message::Opened { reset: subscription.reset, activity: subscription.activity, start: subscription.start };
    write_frame(&mut send, &opened).await?;
    for items in subscription.items.chunks(ITEMS_PER_MESSAGE) {
        write_frame(&mut send, &Message::Items { items: items.to_vec() }).await?;
    }
    write_frame(&mut send, &Message::Synced { rev: subscription.rev }).await?;
    follow_with(send, subscription.updates, |message| match std::sync::Arc::unwrap_or_clone(message) {
        Message::Items { items } => Message::Items { items: items.into_iter().map(history::for_client).collect() },
        other => other,
    })
    .await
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
async fn follow_alerts(mut send: SendStream, watching: crate::alerts::Watching) -> anyhow::Result<()> {
    let crate::alerts::Watching { missed, coming: mut alerts } = watching;
    for (id, alert) in missed {
        write_frame(&mut send, &Message::Alert { alert, id: Some(id) }).await?;
    }
    loop {
        tokio::select! {
            alert = alerts.recv() => match alert {
                Ok((id, alert)) => write_frame(&mut send, &Message::Alert { alert, id: Some(id) }).await?,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            _ = send.stopped() => break,
        }
    }
    send.finish()?;
    Ok(())
}

/// Sends every update until the client stops listening.
async fn follow(send: SendStream, updates: tokio::sync::broadcast::Receiver<Message>) -> anyhow::Result<()> {
    follow_with(send, updates, |message| message).await
}

/// Sends every update as `prepare` makes it, until the client stops listening.
async fn follow_with<T: Clone>(
    mut send: SendStream,
    mut updates: tokio::sync::broadcast::Receiver<T>,
    prepare: impl Fn(T) -> Message,
) -> anyhow::Result<()> {
    loop {
        tokio::select! {
            update = updates.recv() => match update {
                Ok(message) => write_frame(&mut send, &prepare(message)).await?,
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
    use super::installs;

    #[test]
    fn a_newer_release_takes_the_place_of_one_that_waits_and_nothing_older_does() {
        assert!(installs("0.1.10", None, "0.1.12"), "nothing waits");
        assert!(!installs("0.1.12", None, "0.1.12"), "the server is on it");
        assert!(installs("0.1.10", Some(Some("0.1.11")), "0.1.12"), "a newer one replaces the one that waits");
        assert!(!installs("0.1.10", Some(Some("0.1.12")), "0.1.12"));
        assert!(!installs("0.1.10", Some(Some("0.1.12")), "0.1.11"));
        assert!(!installs("0.1.10", Some(None), "0.1.12"), "the latest asked for by hand waits");
    }
}
