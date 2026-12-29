//! The threads' highlights: the user's, and those the agents make with `highlight_for_user`, which names
//! a passage by its first and last words. The agents find them all with `list_highlights`.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt::Write;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::highlights::{self, Place, Said};
use motile_protocol::quotes::{self, Kind};
use motile_protocol::search::Matcher;
use motile_protocol::wire::{
    Actor, HIGHLIGHT_TOOL, Highlight, HighlightAt, Item, ItemKind, Message, Thread, ToolStatus,
};
use serde_json::{Value, json};

use super::threads::{LISTED, MOST_LISTED, time_text};
use super::{Caller, Highlighted, Hub, Live, new_id, now};
use crate::mcp::{HighlightForUser, Highlighter, ListHighlights, PAGE_BYTES, Where, cut, json_bytes};
use crate::store::Store;

/// How long the call that highlights is waited for: what the agent said before it is in the thread by then.
const CALL_WITHIN: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(25);
/// How many places an agent is told of when what it quotes is in several.
const MOST_TOLD: usize = 8;
const GONE: &str = "That thread is no longer on its server.";
const PASSAGE_CHARS: usize = 2000;
/// How much of a passage its link quotes: enough to find it by.
const LINK_CHARS: usize = 200;

/// A passage as an agent names it.
#[derive(Clone)]
struct Passage {
    start: String,
    end: Option<String>,
    /// Which of the places of one message that read so, from 1.
    nth: Option<usize>,
}

impl Passage {
    fn places(&self, said: &Said) -> Vec<Place> {
        said.places(&self.start, self.end.as_deref())
    }
}

/// A passage of a message the agent hasn't written yet.
pub(super) struct Upcoming {
    passage: Passage,
    by: Actor,
    /// The first position a message of it can have.
    from: u64,
}

/// A place in a message that reads as the passage does.
struct Found {
    item: Item,
    nth: usize,
    place: Place,
    /// The words around it.
    around: String,
}

impl Hub {
    /// The thread's latest `count` highlights, or those before `before`.
    pub async fn thread_highlights(
        &self,
        thread_id: &str,
        before: Option<HighlightAt>,
        count: u32,
    ) -> anyhow::Result<Message> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let (store, id) = (self.store.clone(), thread_id.to_string());
        tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            let mut all: Vec<(String, Highlight)> = store.highlights(&id)?;
            all.sort_by(|(_, a), (_, b)| latest(a, b));
            let total = all.len() as u32;
            let first = before.map_or(0, |before| {
                let last = all.iter().position(|(_, highlight)| highlight.id == before.id);
                last.map_or_else(|| all.partition_point(|(_, highlight)| highlight.at >= before.at), |last| last + 1)
            });
            let through = (first + count as usize).min(all.len());
            let page = &all[first..through];
            let end = page.last().filter(|_| through < all.len());
            let end = end.map(|(_, highlight)| HighlightAt { id: highlight.id.clone(), at: highlight.at });
            let mut ids: Vec<&String> = page.iter().map(|(item, _)| item).collect();
            ids.sort_unstable();
            ids.dedup();
            let items = ids.into_iter().filter_map(|item| store.item(&id, item).transpose());
            let items = items.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Message::ThreadHighlights { items, total, end, rev: live.stored.thread.rev })
        })
        .await?
    }

    /// Highlights a stretch of an item's message, in the place of those of its highlights it grew
    /// out of. Doing it again does nothing.
    pub async fn add_highlight(
        &self,
        thread_id: &str,
        item_id: &str,
        highlight: Highlight,
        replaces: &[String],
    ) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread isn't one of your server's own.").await?;
        live.add_highlight(&self.store, item_id, highlight, replaces)
    }

    pub async fn remove_highlight(&self, thread_id: &str, item_id: &str, id: &str) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread isn't one of your server's own.").await?;
        live.remove_highlight(&self.store, item_id, id)
    }

    /// Highlights a passage for the caller: of a message that is there, or of one it goes on to
    /// write in its turn. An agent of another server names a thread of this one.
    pub async fn highlight_for_user(&self, caller: &Caller, request: HighlightForUser) -> anyhow::Result<Value> {
        let HighlightForUser { start, end, within, thread_id, item_id, nth, .. } = request;
        let end = end.filter(|end| !end.trim().is_empty());
        if start.trim().is_empty() {
            bail!("Give the passage's first words in `start`.");
        }
        let thread_id = thread_id.filter(|id| !id.trim().is_empty());
        let passage = Passage { start, end, nth };
        if caller.remote.is_some() {
            if within == Some(Where::Upcoming) {
                bail!("What you write next is in your own thread. Leave out `server` to highlight it.");
            }
            let thread_id = thread_id.context("Name the thread on that server in `thread_id`.")?;
            let target = self.readable_thread(caller, &thread_id)?;
            return self.highlight_sent(&target, item_id, passage, self.asker_actor(caller).await).await;
        }
        let target = thread_id.map(|id| self.readable_thread(caller, &id)).transpose()?;
        let caller = caller.thread_id.as_str();
        let target = target.unwrap_or_else(|| caller.to_string());
        self.wait_for_highlight_call(caller, &passage.start).await?;
        let mut live = self.live_or(caller, GONE).await?;
        let by = live.highlighter(&self.store)?;
        if within == Some(Where::Upcoming) {
            if target != caller || item_id.is_some() {
                bail!(
                    "Only a message of your own that you haven't written yet is upcoming: leave out thread_id and item_id."
                );
            }
            let from = live.stored.next_seq;
            live.upcoming.push(Upcoming { passage, by, from });
            return Ok(json!({
                "status": "pending",
                "note": "It is highlighted once you write it, word for word, before your turn ends."
            }));
        }
        drop(live);
        self.highlight_sent(&target, item_id, passage, by).await
    }

    /// Highlights a passage of a message that is in the thread.
    async fn highlight_sent(
        &self,
        thread_id: &str,
        item_id: Option<String>,
        passage: Passage,
        by: Actor,
    ) -> anyhow::Result<Value> {
        let mut live = self.live_or(thread_id, GONE).await?;
        live.flush(&self.store)?;
        let writing = live.writing.clone();
        drop(live);
        let _turn = self.thread_reads.acquire().await?;
        let (store, thread) = (self.store.clone(), thread_id.to_string());
        let found = tokio::task::spawn_blocking(move || find(&store, &thread, item_id, writing, &passage)).await??;
        let (item, highlight) = found.highlight(by);
        let words = self.live_or(thread_id, GONE).await?.highlight_words(&self.store, &item, highlight)?;
        Ok(json!({ "status": "highlighted", "item_id": item.id, "passage": words }))
    }

    /// The highlights of the threads the caller may read, or of those `list` picks, the latest first.
    pub async fn list_highlights(&self, caller: &Caller, list: ListHighlights) -> anyhow::Result<Value> {
        let given = list.thread_id.as_deref().map(str::trim).filter(|id| !id.is_empty());
        let thread_id = given.map(|given| self.readable_thread(caller, given)).transpose()?;
        let project_id = match list.project.as_deref().filter(|named| !named.trim().is_empty()) {
            Some(named) => Some(self.project_named(named).await?.id),
            None => None,
        };
        let mut threads: Vec<Thread> = self
            .lock_threads()
            .iter()
            .filter(|(id, slot)| match &thread_id {
                Some(thread_id) => *id == thread_id,
                // What read_thread doesn't read of another group chat isn't listed either.
                None => slot.group.is_none() || (caller.remote.is_none() && **id == caller.thread_id),
            })
            .map(|(_, slot)| slot.announced().clone())
            .collect();
        threads.retain(|thread| project_id.as_ref().is_none_or(|id| *id == thread.project_id));
        // What a fork shares with the thread it is from is listed once, as the older one's.
        threads.sort_by(|a, b| a.created_at.total_cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));

        let _turn = self.thread_reads.acquire().await?;
        let (store, server) = (self.store.clone(), self.links().map(|links| links.me().to_string()));
        let (page, threads) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            let items = store.highlighted_items(&threads)?;
            Ok((page_of(items, &list, server.as_deref()), threads))
        })
        .await??;
        let projects = self.project_names().await;
        let shown: HashSet<&str> = page.listed.iter().filter_map(|listed| listed["thread_id"].as_str()).collect();
        let threads: Vec<Value> = threads
            .iter()
            .filter(|thread| shown.contains(thread.id.as_str()))
            .map(|thread| {
                json!({
                    "id": thread.id,
                    "title": thread.title,
                    "link": self.thread_link(&thread.id, &thread.title),
                    "project": projects.get(&thread.project_id),
                    "archived": thread.archived_at.is_some(),
                })
            })
            .collect();
        Ok(json!({"highlights": page.listed, "threads": threads, "total": page.total, "next_offset": page.next}))
    }

    /// Waits until the agent's own call is in its transcript, with what it said before it.
    async fn wait_for_highlight_call(&self, caller: &str, start: &str) -> anyhow::Result<()> {
        let since = Instant::now();
        while since.elapsed() < CALL_WITHIN {
            if self.live_or(caller, GONE).await?.highlights_with(start) {
                break;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        Ok(())
    }
}

/// A page of the highlights an agent lists, and how many there are.
struct Page {
    listed: Vec<Value>,
    total: usize,
    next: Option<usize>,
}

/// The highlights in `items` that `list` picks, each once, the latest first, with links to them on
/// `server`, this one.
fn page_of(items: Vec<(String, Item)>, list: &ListHighlights, server: Option<&str>) -> Page {
    let matcher = list.query.as_deref().filter(|query| !query.trim().is_empty()).map(Matcher::new);
    let mut seen: HashSet<String> = HashSet::new();
    let mut found: Vec<(&str, &Item, &Highlight, String)> = Vec::new();
    for (thread_id, item) in &items {
        for (highlight, passage) in highlights::passages(item) {
            let picked = list.by.is_none_or(|by| by == Highlighter::of(&highlight.by))
                && matcher.as_ref().is_none_or(|matcher| matcher.grade(&passage).is_some());
            if picked && seen.insert(highlight.id.clone()) {
                found.push((thread_id, item, highlight, passage));
            }
        }
    }
    found.sort_by(|a, b| latest(a.2, b.2));
    let offset = list.offset.unwrap_or(0);
    let limit = list.limit.unwrap_or(LISTED).clamp(1, MOST_LISTED);
    let mut listed: Vec<Value> = Vec::new();
    let mut bytes = 0;
    for (thread_id, item, highlight, passage) in found.iter().skip(offset).take(limit) {
        let quoted = cut(passage, LINK_CHARS);
        let mut entry = json!({
            "passage": cut(passage, PASSAGE_CHARS),
            "by": Highlighter::of(&highlight.by),
            "at": time_text(highlight.at),
            "said_by": if matches!(item.kind, ItemKind::User { .. }) { "user" } else { "agent" },
            "thread_id": thread_id,
            "item_id": item.id,
            "position": item.seq,
        });
        if let Some(link) = server.and_then(|server| quotes::link(Kind::Quote, server, thread_id, &item.id, &quoted)) {
            entry["link"] = json!(link);
        }
        bytes += json_bytes(&entry);
        if bytes > PAGE_BYTES && !listed.is_empty() {
            break;
        }
        listed.push(entry);
    }
    let reached = offset + listed.len();
    Page { next: (reached < found.len()).then_some(reached), total: found.len(), listed }
}

/// The latest first.
fn latest(a: &Highlight, b: &Highlight) -> Ordering {
    b.at.total_cmp(&a.at).then_with(|| b.id.cmp(&a.id))
}

/// The one place in the thread's messages, or in one of them, that reads as the passage does. The
/// message the agent is still `writing` is left out.
fn find(
    store: &Store,
    thread_id: &str,
    item_id: Option<String>,
    writing: Option<String>,
    passage: &Passage,
) -> anyhow::Result<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut more = false;
    let mut look = |item: Item| {
        if item.parent.is_some() || writing.as_ref() == Some(&item.id) {
            return true;
        }
        let Some(said) = Said::of(&item) else { return true };
        for (index, place) in passage.places(&said).into_iter().enumerate() {
            if found.len() == MOST_TOLD && passage.nth.is_none() {
                more = true;
                return false;
            }
            let around = said.around(&place);
            found.push(Found { item: item.clone(), nth: index + 1, place, around });
        }
        true
    };
    match &item_id {
        Some(id) => {
            let item = store.item(thread_id, id)?.context("There is no message with that item_id in the thread.")?;
            look(item);
        }
        None => store.walk_messages(thread_id, &mut look)?,
    }
    let in_one = found.iter().all(|place| place.item.id == found[0].item.id);
    match (found.len(), passage.nth) {
        (0, _) => bail!(
            "No message reads like that, so nothing was highlighted. Quote it exactly, or with `where` \"upcoming\" \
             when you haven't written it yet."
        ),
        (1, None | Some(1)) => Ok(found.remove(0)),
        (_, Some(nth)) if in_one => {
            let at = found.iter().position(|place| place.nth == nth);
            Ok(found.swap_remove(at.with_context(|| format!("`match` goes from 1 to {} there.", found.len()))?))
        }
        _ => bail!(told(&found, more)),
    }
}

/// What an agent is told of the places that read alike.
fn told(found: &[Found], more: bool) -> String {
    let mut told = "Several places read like that, so nothing was highlighted. Call again with more of the \
                    passage's words, or with the item_id and match of the one you mean:"
        .to_string();
    for Found { item, nth, around, .. } in found.iter().take(MOST_TOLD) {
        let who = match (&item.kind, &item.actor) {
            (ItemKind::User { .. }, _) => "the user",
            (_, Actor::Bot { name, .. }) => name,
            _ => "the agent",
        };
        let at = chrono::DateTime::from_timestamp(item.created_at as i64, 0).unwrap_or_default().to_rfc3339();
        let _ = write!(told, "\n- item_id {}, match {nth}, by {who} at {at}: {around}", item.id);
    }
    if more || found.len() > MOST_TOLD {
        told.push_str("\n- and more");
    }
    told
}

impl Found {
    fn highlight(self, by: Actor) -> (Item, Highlight) {
        (self.item, highlight(self.place, by))
    }
}

fn highlight(place: Place, by: Actor) -> Highlight {
    Highlight { id: new_id(), start: place.start, end: place.end, by, at: now() }
}

impl Live {
    /// Whether the agent's call that highlights what starts so is running.
    fn highlights_with(&self, start: &str) -> bool {
        self.open.values().any(|item| match &item.kind {
            ItemKind::Tool { call } if call.name == HIGHLIGHT_TOOL && call.status == ToolStatus::Running => {
                let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
                input["start"].as_str() == Some(start)
            }
            _ => false,
        })
    }

    /// Who the agent that highlights is: the bot, or the agent as the thread runs it now.
    fn highlighter(&self, store: &Store) -> anyhow::Result<Actor> {
        let thread = &self.stored.thread;
        if let Some(id) = self.stored.bot_id.as_deref().or(self.speaking())
            && let Some(bot) = store.load_bots()?.into_iter().find(|bot| bot.id == id)
        {
            return Ok(Actor::Bot { bot_id: bot.id, name: bot.name, face: Some(bot.face) });
        }
        Ok(Actor::Agent {
            thread_id: thread.id.clone(),
            agent: thread.agent,
            account: thread.agent_account.clone(),
            model: thread.model.clone().unwrap_or_default(),
            effort: Some(thread.effort.clone().unwrap_or_default()),
            server: None,
        })
    }

    /// Highlights the passages the agent named before it wrote the message `id`, which it has now.
    pub(super) fn highlight_upcoming(&mut self, store: &Store, id: &str) -> anyhow::Result<()> {
        if self.upcoming.is_empty() {
            return Ok(());
        }
        let Some(item) = self.open.get(id).filter(|item| item.parent.is_none()).cloned() else { return Ok(()) };
        if matches!(item.kind, ItemKind::User { .. }) {
            return Ok(());
        }
        let Some(said) = Said::of(&item) else { return Ok(()) };
        for upcoming in std::mem::take(&mut self.upcoming) {
            let places = if item.seq >= upcoming.from { upcoming.passage.places(&said) } else { Vec::new() };
            let place = match (&places[..], upcoming.passage.nth) {
                ([], _) => {
                    self.upcoming.push(upcoming);
                    continue;
                }
                ([only], None) => Some(only),
                (places, nth) => nth.and_then(|nth| places.get(nth.checked_sub(1)?)),
            };
            // Said twice in one message, it isn't told which was meant.
            let Some(place) = place.cloned() else { continue };
            self.highlight_words(store, &item, highlight(place, upcoming.by))?;
        }
        Ok(())
    }

    /// Highlights what the agent named before it wrote the messages of the turn that ends well.
    pub(super) fn highlight_rest(&mut self, store: &Store) -> anyhow::Result<()> {
        if self.upcoming.is_empty() {
            return Ok(());
        }
        let mut items: Vec<(u64, String)> = self.open.values().map(|item| (item.seq, item.id.clone())).collect();
        items.sort_unstable();
        items.into_iter().try_for_each(|(_, id)| self.highlight_upcoming(store, &id))
    }

    /// Highlights what an agent asked to in the item, as it read then, and alerts the user. Gives the
    /// words. What is highlighted already stays as it is.
    fn highlight_words(&mut self, store: &Store, read: &Item, highlight: Highlight) -> anyhow::Result<String> {
        let item = self.item(store, &read.id)?.filter(|item| item.message() == read.message());
        let item = item.context("That message changed just now. Try again.")?;
        let words = Said::of(&item).map(|said| said.read(&(highlight.start..highlight.end))).unwrap_or_default();
        if item.highlights.iter().any(|held| held.start <= highlight.start && highlight.end <= held.end) {
            return Ok(words);
        }
        self.add_highlight(store, &item.id, highlight, &[])?;
        let _ = self.highlighted.send(Highlighted { thread_id: self.stored.thread.id.clone(), words: words.clone() });
        Ok(words)
    }

    fn add_highlight(
        &mut self,
        store: &Store,
        item_id: &str,
        highlight: Highlight,
        replaces: &[String],
    ) -> anyhow::Result<()> {
        let mut item = self.item(store, item_id)?.context("That message is no longer in the thread.")?;
        let place = highlight.start..highlight.end;
        if item.message().is_none_or(|message| highlights::written(&message, &place).is_none()) {
            bail!("There is nothing to highlight.");
        }
        if item.highlights.iter().any(|held| held.id == highlight.id) {
            return Ok(());
        }
        item.highlights.retain(|held| !replaces.contains(&held.id));
        item.highlights.push(highlight);
        self.replace(store, item)
    }

    fn remove_highlight(&mut self, store: &Store, item_id: &str, id: &str) -> anyhow::Result<()> {
        let Some(mut item) = self.item(store, item_id)? else { return Ok(()) };
        let held = item.highlights.len();
        item.highlights.retain(|highlight| highlight.id != id);
        if item.highlights.len() == held {
            return Ok(());
        }
        self.replace(store, item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(thread_id: &str, id: &str, text: &str, highlights: Value) -> (String, Item) {
        let item = json!({"id": id, "seq": 1, "rev": 1, "created_at": 0.0, "type": "assistant", "text": text,
                          "highlights": highlights});
        (thread_id.to_string(), serde_json::from_value(item).unwrap())
    }

    fn passages(page: &Page) -> Vec<&str> {
        page.listed.iter().map(|listed| listed["passage"].as_str().unwrap()).collect()
    }

    #[test]
    fn highlights_are_listed_once_the_latest_first_a_page_at_a_time() {
        let user = json!({"type": "user", "client": {"type": "device", "key": "phone"}});
        let agent = json!({"type": "agent", "thread_id": "t1", "agent": "claude", "account": "claude"});
        let shared = json!([{"id": "a", "start": 0, "end": 12, "by": user, "at": 10.0}]);
        let items = || {
            vec![
                message("t1", "m1", "Back up the **database** first", shared.clone()),
                message("fork", "m1", "Back up the **database** first", shared.clone()),
                message(
                    "t2",
                    "m2",
                    "Rotate the `database` password",
                    json!([
                        {"id": "b", "start": 0, "end": 30, "by": agent, "at": 20.0},
                        {"id": "c", "start": 22, "end": 30, "by": user, "at": 30.0},
                    ]),
                ),
            ]
        };
        let all = page_of(items(), &ListHighlights::default(), Some("s1"));
        assert_eq!(passages(&all), ["password", "Rotate the database password", "Back up the"]);
        assert_eq!((all.total, all.next, &all.listed[2]["thread_id"]), (3, None, &json!("t1")));
        assert_eq!(all.listed[1]["link"], "[Rotate the database password](motile://quote/s1/t2/m2)");

        let picked = |list: ListHighlights| page_of(items(), &list, None);
        let query = |query: &str| ListHighlights { query: Some(query.into()), ..Default::default() };
        assert_eq!(passages(&picked(query("PASSWORD database"))), ["Rotate the database password"]);
        assert!(picked(query("first")).listed.is_empty(), "in the message, not in the passage");
        let by_agents = ListHighlights { by: Some(Highlighter::Agent), ..Default::default() };
        assert_eq!(passages(&picked(by_agents)), ["Rotate the database password"]);
        let page = |offset| ListHighlights { limit: Some(2), offset: Some(offset), ..Default::default() };
        assert_eq!((picked(page(0)).next, passages(&picked(page(2)))), (Some(2), vec!["Back up the"]));
        assert_eq!((picked(page(9)).listed.len(), picked(page(9)).next), (0, None));
    }

    #[test]
    fn a_page_of_long_highlights_stays_small_and_the_next_ones_hold_the_rest() {
        let long = "word ".repeat(1000);
        let highlight = |at: usize| json!({"id": at.to_string(), "start": 0, "end": 4999, "at": at});
        let items: Vec<_> = (0..40).map(|at| message("t", &at.to_string(), &long, json!([highlight(at)]))).collect();
        let (mut offset, mut seen) = (0, 0);
        loop {
            let list = ListHighlights { limit: Some(100), offset: Some(offset), ..Default::default() };
            let page = page_of(items.clone(), &list, Some("s1"));
            assert!(page.listed.iter().map(json_bytes).sum::<usize>() <= PAGE_BYTES);
            seen += page.listed.len();
            let Some(next) = page.next else { break };
            offset = next;
        }
        assert_eq!(seen, 40);
    }
}
