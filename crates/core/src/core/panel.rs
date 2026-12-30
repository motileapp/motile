//! The command panel's ranking, and its pages that search a thread's files.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use motile_protocol::wire::{ContentOptions, Message, Request};

use super::{Core, SEARCH_DELAY, Search, error_text, is_chat, reply, unexpected};
use crate::api::Event;
use crate::palette::{self, Chat, Chats, Item, Pick, RowKind};
use crate::project_search;

const PICKS: &str = "panel_picks";

/// What the open panel ranks, and what holds still while it is open.
#[derive(Default)]
pub(super) struct Panel {
    session: u64,
    query: String,
    items: Vec<Item>,
    shown: Chats,
    current: Option<String>,
    pub(super) search: Search,
    picks: Option<Vec<Pick>>,
    known: Known,
}

/// What the chats are searched by besides themselves.
#[derive(Default)]
pub(super) struct Known {
    /// When each thread was last looked at on this device.
    seen: HashMap<String, f64>,
    /// The projects' names and the branches of their folders, by server.
    projects: HashMap<(String, String), String>,
    branches: HashMap<(String, String), String>,
    now: f64,
}

/// Which file search was asked for last, so that the ones before it stop waiting.
#[derive(Default, Clone)]
pub(super) struct FileSearches(Arc<AtomicU64>);

impl Core {
    pub(super) fn rank_panel(
        &mut self,
        session: u64,
        query: String,
        items: Vec<Item>,
        shown: Chats,
        current: Option<String>,
    ) {
        if session != self.panel.session {
            self.open_panel(session);
        }
        let panel = &mut self.panel;
        (panel.items, panel.shown, panel.current) = (items, shown, current);
        let changed = panel.query != query;
        panel.query = query.clone();
        if changed {
            let messages = shown != Chats::None && !query.trim_start().starts_with('>');
            self.search_threads_in(true, if messages { &query } else { "" });
        }
        self.emit_panel();
    }

    fn open_panel(&mut self, session: u64) {
        let search = std::mem::take(&mut self.panel.search);
        if let Some(asking) = search.asking {
            asking.abort();
        }
        let picks = self.panel.picks.take().or_else(|| self.cache.kept(PICKS));
        self.panel = Panel { session, known: self.known(), picks, ..Panel::default() };
    }

    pub(super) fn known(&self) -> Known {
        let mut projects = HashMap::new();
        let mut branches = HashMap::new();
        for server in &self.servers {
            let server_id = server.device.public_key.clone();
            for project in self.cache.projects(&server_id) {
                projects.insert((server_id.clone(), project.id.clone()), project.name.clone());
                if let Some(branch) = project.branch {
                    branches.insert((server_id.clone(), project.path.clone()), branch);
                }
                for worktree in project.worktrees {
                    if let Some(branch) = worktree.branch {
                        branches.insert((server_id.clone(), worktree.path), branch);
                    }
                }
            }
        }
        Known { seen: self.cache.seen_all(), projects, branches, now: motile_protocol::now() }
    }

    pub(super) fn panel_picked(&mut self, query: &str, id: &str) {
        let picks = self.panel.picks.get_or_insert_with(|| self.cache.kept(PICKS).unwrap_or_default());
        palette::remember(picks, query, id, motile_protocol::now());
        self.cache.keep(PICKS, picks);
    }

    pub(super) fn emit_panel(&self) {
        let panel = &self.panel;
        let chats = if panel.shown == Chats::None { Vec::new() } else { self.chats(&panel.known) };
        let ranking = palette::Ranking {
            query: &panel.query,
            items: &panel.items,
            shown: panel.shown,
            chats: &chats,
            current: panel.current.as_deref(),
            messages: &panel.search.found,
            picks: panel.picks.as_deref().unwrap_or_default(),
            now: panel.known.now,
        };
        let sections = palette::rank(&ranking);
        let searching = panel.search.asking.is_some();
        self.emit(Event::Panel { session: panel.session, query: panel.query.clone(), sections, searching });
    }

    /// The chats the sidebar's search finds by their names, best first.
    pub(super) fn chats_found(&self, query: &str) -> Vec<palette::Row> {
        let known = self.known();
        let picks = self.panel.picks.clone().or_else(|| self.cache.kept(PICKS)).unwrap_or_default();
        palette::rank_chats(query, &self.chats(&known), &picks, known.now)
    }

    /// The threads, bots and group chats, as they are searched.
    pub(super) fn chats(&self, known: &Known) -> Vec<Chat> {
        let several = self.servers.iter().filter(|server| !server.removed).count() > 1;
        let mut chats = Vec::new();
        for server in &self.servers {
            let server_id = &server.device.public_key;
            let server_name = several.then(|| super::short_name(&server.device.name));
            let seen = |thread_id: &str| known.seen.get(thread_id).copied().unwrap_or(0.0);
            for thread in server.threads.values() {
                if is_chat(thread) || thread.side_chat_of().is_some() || self.deleting.contains(&thread.id) {
                    continue;
                }
                let key = (server_id.clone(), thread.project_id.clone());
                chats.push(Chat {
                    kind: Some(RowKind::Thread),
                    id: thread.id.clone(),
                    thread_id: thread.id.clone(),
                    server_id: server_id.clone(),
                    title: thread.title.clone(),
                    pull_request: thread
                        .pull_request
                        .as_ref()
                        .map(|pull| (pull.number, pull.title.clone(), pull.url.clone())),
                    branch: known.branches.get(&(server_id.clone(), thread.cwd.clone())).cloned(),
                    project: known.projects.get(&key).cloned(),
                    server: server_name.clone(),
                    used_at: thread.updated_at.max(seen(&thread.id)),
                    settled: thread.archived_at.is_some()
                        || thread.snoozed_until.is_some_and(|until| until > known.now),
                    automated: thread.parent.is_some() && thread.user_messages == 0,
                });
            }
            for bot in server.bots.values() {
                chats.push(Chat {
                    kind: Some(RowKind::Bot),
                    id: bot.id.clone(),
                    thread_id: bot.chat_id.clone(),
                    server_id: server_id.clone(),
                    title: bot.name.clone(),
                    server: server_name.clone(),
                    used_at: bot.updated_at.max(seen(&bot.chat_id)),
                    settled: bot.asleep_at.is_some(),
                    ..Chat::default()
                });
            }
            for group in server.groups.values() {
                chats.push(Chat {
                    kind: Some(RowKind::Group),
                    id: group.id.clone(),
                    thread_id: group.chat_id.clone(),
                    server_id: server_id.clone(),
                    title: group.title.clone(),
                    server: server_name.clone(),
                    used_at: group.updated_at.max(seen(&group.chat_id)),
                    settled: group.asleep_at.is_some(),
                    ..Chat::default()
                });
            }
        }
        chats
    }

    /// Asks the thread's server for the files whose paths fit, once the query holds still a moment.
    pub(super) fn search_paths(
        &self,
        id: u64,
        server_id: &str,
        project_id: String,
        thread_id: Option<String>,
        query: String,
    ) {
        let request = Request::SearchPaths { project_id, thread_id, query, limit: project_search::PATH_LIMIT };
        self.search_files(id, server_id, request, |answer| match answer {
            Message::PathMatches { paths, truncated } => {
                Ok(serde_json::to_value(project_search::paths(paths, truncated)).unwrap_or_default())
            }
            other => Err(unexpected(&other)),
        });
    }

    pub(super) fn search_contents(
        &self,
        id: u64,
        server_id: &str,
        project_id: String,
        thread_id: Option<String>,
        query: String,
        options: ContentOptions,
    ) {
        let request =
            Request::SearchContents { project_id, thread_id, query, options, limit: project_search::CONTENT_LIMIT };
        self.search_files(id, server_id, request, |answer| match answer {
            Message::ContentMatches { files, truncated, invalid_regex } => {
                Ok(serde_json::to_value(project_search::contents(files, truncated, invalid_regex)).unwrap_or_default())
            }
            other => Err(unexpected(&other)),
        });
    }

    fn search_files(
        &self,
        id: u64,
        server_id: &str,
        request: Request,
        answered: impl FnOnce(Message) -> Result<serde_json::Value, String> + Send + 'static,
    ) {
        let link = match self.link(server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let new_enough = self.servers.iter().any(|server| {
            server.device.public_key == server_id
                && server.info.as_ref().is_some_and(|info| info.protocol >= motile_protocol::PROJECT_SEARCH_PROTOCOL)
        });
        if !new_enough {
            return self.reply(id, Err("Update this server to search its files.".into()));
        }
        let searches = self.file_searches.0.clone();
        let mine = searches.fetch_add(1, Ordering::SeqCst) + 1;
        let sink = self.sink.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SEARCH_DELAY).await;
            if searches.load(Ordering::SeqCst) != mine {
                return reply(&sink, id, Err("A newer search was asked for.".into()));
            }
            let answer = match link.request(&request).await {
                Ok(answer) => answer,
                Err(error) => return reply(&sink, id, Err(error_text(error))),
            };
            let shown = tokio::task::spawn_blocking(move || answered(answer)).await;
            reply(&sink, id, shown.unwrap_or_else(|_| Err("The search failed.".into())));
        });
    }
}
