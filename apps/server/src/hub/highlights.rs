//! A thread's highlights: the user's, and those the agents make with `highlight_for_user`, which names
//! a passage by its first and last words.

use std::cmp::Ordering;
use std::fmt::Write;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::highlights::{self, Place, Said};
use motile_protocol::wire::{Actor, HIGHLIGHT_TOOL, Highlight, HighlightAt, Item, ItemKind, Message, ToolStatus};
use serde_json::{Value, json};

use super::{Caller, Highlighted, Hub, Live, new_id, now};
use crate::mcp::{HighlightForUser, Where};
use crate::store::Store;

/// How long the call that highlights is waited for: what the agent said before it is in the thread by then.
const CALL_WITHIN: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(25);
/// How many places an agent is told of when what it quotes is in several.
const MOST_TOLD: usize = 8;
const GONE: &str = "That thread is no longer on your server.";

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

    /// Highlights a passage for the agent of the thread `caller`: of a message that is there, or of
    /// one it goes on to write in its turn.
    pub async fn highlight_for_user(&self, caller: &str, request: HighlightForUser) -> anyhow::Result<Value> {
        let HighlightForUser { start, end, within, thread_id, item_id, nth } = request;
        let end = end.filter(|end| !end.trim().is_empty());
        if start.trim().is_empty() {
            bail!("Give the passage's first words in `start`.");
        }
        let thread_id = thread_id.filter(|id| !id.trim().is_empty());
        let target = thread_id.map(|id| self.readable_thread(&Caller::local(caller), &id)).transpose()?;
        let target = target.unwrap_or_else(|| caller.to_string());
        let passage = Passage { start, end, nth };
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
        let mut live = self.live_or(&target, GONE).await?;
        live.flush(&self.store)?;
        let writing = live.writing.clone();
        drop(live);
        let _turn = self.thread_reads.acquire().await?;
        let (store, thread) = (self.store.clone(), target.clone());
        let found = tokio::task::spawn_blocking(move || find(&store, &thread, item_id, writing, &passage)).await??;
        let (item, highlight) = found.highlight(by);
        let words = self.live_or(&target, GONE).await?.highlight_words(&self.store, &item, highlight)?;
        Ok(json!({ "status": "highlighted", "item_id": item.id, "passage": words }))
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
