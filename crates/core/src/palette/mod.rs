//! The command panel's results: what the client offers there, its commands and its pages'
//! choices, ranked with the threads, the bots and the group chats by how well they fit what is
//! typed and how lately they were used, and the threads whose messages have it.

pub mod names;

use std::cmp::Ordering;
use std::collections::HashSet;

use motile_protocol::search::{Matcher, fold};
use motile_protocol::wire::Speaker;
use serde::{Deserialize, Serialize};

use crate::search::{self, Found, MatchView, Part};
use names::{Field, Fit, Query};

/// How many chats an empty search shows as recent.
const RECENT: usize = 12;
const CHATS_FOUND: usize = 20;
/// A section's rows past this are left out while chats are found too.
const SECONDARY: usize = 3;
const MESSAGES: usize = 10;
/// A chat's last use lifts it less by half every two weeks.
const HALF_LIFE: f64 = 14.0 * 24.0 * 3600.0;
const MAX_USE: f64 = 2.5;
/// What a chat an agent started and the user never wrote in is used, fixed.
const AUTOMATED_USE: f64 = 0.65;
const SETTLED: f64 = 0.15;
/// What the user wrote counts for more than what the agent did.
const USER_MESSAGE: f64 = 1.35;
/// A message that has the words together as typed.
const PHRASE: f64 = 1.25;
/// A pick is remembered this long, this many for each row, by this much of what was typed.
pub const PICK_DAYS: f64 = 21.0;
pub const PICKS_PER_ROW: usize = 3;
pub const PICK_QUERY: usize = 32;
/// A search this long finds a thread by its id.
const ID_MIN: usize = 8;

/// Something the client offers in the panel.
#[derive(Deserialize, Clone, Debug)]
pub struct Item {
    pub id: String,
    pub kind: ItemKind,
    /// The section it is listed in.
    pub section: String,
    pub title: String,
    /// Words it is found by that it doesn't show.
    #[serde(default)]
    pub keywords: Vec<String>,
    /// What it shows under its title, found by too, less.
    #[serde(default)]
    pub detail: String,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// What `>` narrows to.
    Command,
    /// A choice on one of the panel's pages, offered only to a search.
    Suggestion,
    Project,
    /// A row of the settings, offered only to a search.
    Setting,
}

/// Which chats the panel lists: none, the recent ones before anything is typed, or all of them.
#[derive(Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Chats {
    #[default]
    None,
    Recent,
    All,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    /// The item's, the thread's, the bot's or the group chat's id.
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_id: String,
    /// The title, with what fits the search set off.
    pub title: Vec<Part>,
    /// The detail, when the search found something in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detail: Vec<Part>,
    /// What else of a chat the search found, when not its title: "Branch", "fix-login".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<Hint>,
    /// The message a chat was found by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<MatchView>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum RowKind {
    Item,
    Thread,
    Bot,
    Group,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hint {
    pub label: String,
    pub parts: Vec<Part>,
}

/// A thread, a bot or a group chat, as the panel searches it.
#[derive(Clone, Debug, Default)]
pub struct Chat {
    pub kind: Option<RowKind>,
    pub id: String,
    /// The thread it is: a bot's or a group chat's is its chat.
    pub thread_id: String,
    pub server_id: String,
    pub title: String,
    pub pull_request: Option<(u64, String, String)>,
    pub branch: Option<String>,
    pub project: Option<String>,
    /// Its server's name, when there are several.
    pub server: Option<String>,
    /// When it was last active or looked at.
    pub used_at: f64,
    /// Archived, snoozed or resting.
    pub settled: bool,
    /// An agent started it and the user never wrote in it.
    pub automated: bool,
}

/// The user picked a row after typing `query`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pick {
    pub query: String,
    pub id: String,
    pub at: f64,
}

/// Remembers that `id` was picked for `query`, forgetting the old picks.
pub fn remember(picks: &mut Vec<Pick>, query: &str, id: &str, now: f64) {
    let query: String = fold(query.trim()).into_iter().take(PICK_QUERY).collect();
    if query.is_empty() {
        return;
    }
    picks.retain(|pick| now - pick.at < PICK_DAYS * 86_400.0 && !(pick.id == id && pick.query == query));
    picks.push(Pick { query, id: id.to_string(), at: now });
    let mine: Vec<usize> = picks.iter().enumerate().filter(|(_, pick)| pick.id == id).map(|(at, _)| at).collect();
    if mine.len() > PICKS_PER_ROW {
        let oldest = mine[0];
        picks.remove(oldest);
    }
}

/// What the panel ranks.
pub struct Ranking<'a> {
    pub query: &'a str,
    pub items: &'a [Item],
    pub shown: Chats,
    pub chats: &'a [Chat],
    /// The chat shown now, which Recent leaves out.
    pub current: Option<&'a str>,
    pub messages: &'a [Found],
    pub picks: &'a [Pick],
    pub now: f64,
}

/// A row with what ranks it.
struct Ranked {
    row: Row,
    class: u8,
    score: f64,
    /// The thread's pull request is what was searched for.
    linked: bool,
    /// When it was last picked for what is typed, and at all.
    picked_for: f64,
    picked: f64,
    settled: bool,
}

impl Ranked {
    fn order(&self, other: &Ranked) -> Ordering {
        other
            .linked
            .cmp(&self.linked)
            .then(other.class.min(2).cmp(&self.class.min(2)))
            .then(other.picked_for.total_cmp(&self.picked_for))
            .then(other.class.cmp(&self.class))
            .then(other.picked.total_cmp(&self.picked))
            .then(other.score.total_cmp(&self.score))
            .then(self.settled.cmp(&other.settled))
    }
}

pub fn rank(ranking: &Ranking) -> Vec<Section> {
    let query = ranking.query.trim();
    if let Some(commands) = query.strip_prefix('>') {
        return commands_only(ranking, commands.trim());
    }
    match Query::new(query) {
        Some(parsed) => searched(ranking, &parsed),
        None => unsearched(ranking),
    }
}

/// Before anything is typed: what the client offers, but its suggestions and settings, and the
/// recent chats after the commands.
fn unsearched(ranking: &Ranking) -> Vec<Section> {
    let shown = |item: &&Item| !matches!(item.kind, ItemKind::Suggestion | ItemKind::Setting);
    let mut sections =
        sections(grouped(ranking.items.iter().filter(shown).map(|item| (item.kind, &item.section, plain_item(item)))));
    let (title, limit) = match ranking.shown {
        Chats::None => return sections,
        Chats::Recent => ("Recent", RECENT),
        Chats::All => ("Chats and Threads", usize::MAX),
    };
    let mut chats: Vec<&Chat> = ranking.chats.iter().filter(|chat| Some(chat.id.as_str()) != ranking.current).collect();
    chats.sort_by(|a, b| b.used_at.total_cmp(&a.used_at));
    let rows: Vec<Row> = chats.into_iter().take(limit).map(plain_chat).collect();
    if !rows.is_empty() {
        let commands = ranking
            .items
            .iter()
            .filter(|item| item.kind == ItemKind::Command)
            .map(|item| &item.section)
            .collect::<HashSet<_>>();
        let at = sections.iter().position(|section| !commands.contains(&section.title)).unwrap_or(sections.len());
        sections.insert(at, Section { title: title.into(), rows });
    }
    sections
}

fn sections(groups: Vec<(ItemKind, String, Vec<Row>)>) -> Vec<Section> {
    groups.into_iter().map(|(_, title, rows)| Section { title, rows }).collect()
}

/// `>` and what follows: only the commands, all that fit.
fn commands_only(ranking: &Ranking, query: &str) -> Vec<Section> {
    let commands = ranking.items.iter().filter(|item| item.kind == ItemKind::Command);
    let Some(parsed) = Query::new(query) else {
        return sections(grouped(commands.map(|item| (item.kind, &item.section, plain_item(item)))));
    };
    let found = fit_items(&commands.collect::<Vec<_>>(), &parsed, ranking);
    found
        .into_iter()
        .map(|(_, title, rows)| Section { title, rows: rows.into_iter().map(|ranked| ranked.row).collect() })
        .collect()
}

fn searched(ranking: &Ranking, query: &Query) -> Vec<Section> {
    let items: Vec<&Item> = ranking.items.iter().collect();
    let mut groups: Vec<(ItemKind, String, Vec<Ranked>)> = fit_items(&items, query, ranking);
    let chats = if ranking.shown == Chats::None { Vec::new() } else { fit_chats(ranking, query) };
    let found_chats = !chats.is_empty();
    for (kind, _, rows) in &mut groups {
        let limit = match kind {
            ItemKind::Suggestion => SECONDARY,
            _ if found_chats => SECONDARY,
            _ => usize::MAX,
        };
        rows.truncate(limit);
    }
    let titled: HashSet<String> =
        chats.iter().filter(|chat| chat.row.hint.is_none()).map(|chat| chat.row.id.clone()).collect();
    let whole_names: HashSet<String> =
        chats.iter().filter(|chat| chat.class == 3).map(|chat| chat.row.id.clone()).collect();
    if found_chats {
        let at = groups
            .iter()
            .position(|(kind, _, _)| !matches!(kind, ItemKind::Command | ItemKind::Suggestion))
            .unwrap_or(groups.len());
        let mut chats = chats;
        chats.truncate(CHATS_FOUND);
        groups.insert(at, (ItemKind::Project, "Chats and Threads".into(), chats));
    }
    let messages = if ranking.shown == Chats::None { Vec::new() } else { messages(ranking, &titled, &whole_names) };
    let phrase = messages.first().is_some_and(|message| message.class == 2);
    let mut sections: Vec<(u8, Section)> = groups
        .into_iter()
        .map(|(kind, title, rows)| {
            let class = rows.iter().map(|ranked| ranked.class).max().unwrap_or(0);
            let offered = matches!(kind, ItemKind::Command | ItemKind::Suggestion) && class == 2;
            (
                class.min(2) * 2 + u8::from(class == 3) * 4 + u8::from(offered) * 2,
                Section { title, rows: rows.into_iter().map(|ranked| ranked.row).collect() },
            )
        })
        .collect();
    if !messages.is_empty() {
        let rows = messages.into_iter().take(MESSAGES).map(|message| message.row).collect();
        sections.push((if phrase { 5 } else { 0 }, Section { title: "In Messages".into(), rows }));
    }
    sections.sort_by_key(|section| std::cmp::Reverse(section.0));
    sections.into_iter().map(|(_, section)| section).filter(|section| !section.rows.is_empty()).collect()
}

/// The items that fit, by section in the order the client gave them, each section best first.
fn fit_items(items: &[&Item], query: &Query, ranking: &Ranking) -> Vec<(ItemKind, String, Vec<Ranked>)> {
    let fit_all = |typos: bool| {
        items
            .iter()
            .filter_map(|item| {
                let keywords = item.keywords.join(" ");
                let fields = [Field::title(&item.title), Field::other(&item.detail, 0.25), Field::keyword(&keywords)];
                let fit = names::fit(query, &fields, typos)?;
                Some((*item, fit))
            })
            .collect::<Vec<_>>()
    };
    let mut fits = fit_all(false);
    if fits.iter().all(|(_, fit)| fit.class() < 2) {
        let typed = fit_all(true);
        if typed.len() > fits.len() {
            fits = typed;
        }
    }
    let ranked = fits.into_iter().map(|(item, fit)| {
        let (picked_for, picked) = picked(ranking, &item.id);
        let row = Row {
            kind: RowKind::Item,
            id: item.id.clone(),
            server_id: String::new(),
            title: parts(&item.title, &fit.ranges[0]),
            detail: if fit.ranges[1].is_empty() { Vec::new() } else { parts(&item.detail, &fit.ranges[1]) },
            hint: None,
            message: None,
        };
        let ranked =
            Ranked { row, class: fit.class(), score: fit.quality, linked: false, picked_for, picked, settled: false };
        (item.kind, &item.section, ranked)
    });
    let mut groups = grouped(ranked);
    for (_, _, rows) in &mut groups {
        rows.sort_by(Ranked::order);
    }
    groups
}

/// Rows by section, the sections in the order their first rows come.
fn grouped<'a, T>(rows: impl Iterator<Item = (ItemKind, &'a String, T)>) -> Vec<(ItemKind, String, Vec<T>)> {
    let mut groups: Vec<(ItemKind, String, Vec<T>)> = Vec::new();
    for (kind, section, row) in rows {
        match groups.iter_mut().find(|(_, title, _)| title == section) {
            Some((_, _, rows)) => rows.push(row),
            None => groups.push((kind, section.clone(), vec![row])),
        }
    }
    let rank = |kind: &ItemKind| match kind {
        ItemKind::Command => 0,
        ItemKind::Suggestion => 1,
        ItemKind::Project => 2,
        ItemKind::Setting => 3,
    };
    groups.sort_by_key(|(kind, _, _)| rank(kind));
    groups
}

fn plain_item(item: &Item) -> Row {
    Row {
        kind: RowKind::Item,
        id: item.id.clone(),
        server_id: String::new(),
        title: vec![Part { text: item.title.clone(), matched: false }],
        detail: Vec::new(),
        hint: None,
        message: None,
    }
}

fn plain_chat(chat: &Chat) -> Row {
    Row {
        kind: chat.kind.unwrap_or(RowKind::Thread),
        id: chat.id.clone(),
        server_id: chat.server_id.clone(),
        title: vec![Part { text: chat.title.clone(), matched: false }],
        detail: Vec::new(),
        hint: None,
        message: None,
    }
}

/// How much a chat's use lifts it: by how lately it was used, less for what is settled.
fn use_of(chat: &Chat, now: f64) -> f64 {
    if chat.automated {
        return AUTOMATED_USE;
    }
    let age = (now - chat.used_at).max(0.0);
    let recency = 0.5_f64.powf(age / HALF_LIFE);
    let settled = if chat.settled { SETTLED } else { 0.0 };
    (1.0 + recency - settled).min(MAX_USE)
}

fn picked(ranking: &Ranking, id: &str) -> (f64, f64) {
    let typed: String = fold(ranking.query.trim()).into_iter().take(PICK_QUERY).collect();
    let fresh = |pick: &&Pick| pick.id == id && ranking.now - pick.at < PICK_DAYS * 86_400.0;
    let mine: Vec<&Pick> = ranking.picks.iter().filter(fresh).collect();
    let for_this = mine
        .iter()
        .filter(|pick| !typed.is_empty() && pick.query.starts_with(&typed))
        .map(|pick| pick.at)
        .fold(0.0, f64::max);
    let any = mine.iter().map(|pick| pick.at).fold(0.0, f64::max);
    (for_this, any)
}

/// The pull request a search names: `#12`, `pr 12`, or its link.
fn pull_request_named(query: &str) -> Option<u64> {
    let query = query.trim().to_lowercase();
    if let Some(number) =
        query.strip_prefix('#').or_else(|| query.strip_prefix("pr ")).or_else(|| query.strip_prefix("pr#"))
    {
        return number.trim().parse().ok();
    }
    let (_, number) = query.rsplit_once("/pull/")?;
    number.trim_end_matches('/').split(['/', '#', '?']).next()?.parse().ok()
}

/// The chats whose names fit `query`, best first, as the sidebar's search lists them.
pub fn rank_chats(query: &str, chats: &[Chat], picks: &[Pick], now: f64) -> Vec<Row> {
    let Some(parsed) = Query::new(query) else { return Vec::new() };
    let ranking = Ranking { query, items: &[], shown: Chats::All, chats, current: None, messages: &[], picks, now };
    fit_chats(&ranking, &parsed).into_iter().map(|ranked| ranked.row).collect()
}

fn fit_chats(ranking: &Ranking, query: &Query) -> Vec<Ranked> {
    let named = pull_request_named(ranking.query);
    let typed = ranking.query.trim().to_lowercase();
    let fit_all = |typos: bool| -> Vec<Ranked> {
        ranking.chats.iter().filter_map(|chat| fit_chat(chat, query, typos, named, &typed, ranking)).collect()
    };
    let mut found = fit_all(false);
    if found.iter().all(|chat| chat.class < 2) {
        let typed = fit_all(true);
        if typed.len() > found.len() {
            found = typed;
        }
    }
    found.sort_by(Ranked::order);
    found
}

fn fit_chat(
    chat: &Chat,
    query: &Query,
    typos: bool,
    named: Option<u64>,
    typed: &str,
    ranking: &Ranking,
) -> Option<Ranked> {
    let number = chat.pull_request.as_ref().map(|(number, _, _)| format!("#{number}")).unwrap_or_default();
    let (pull_title, url) =
        chat.pull_request.as_ref().map(|(_, title, url)| (title.as_str(), url.as_str())).unwrap_or_default();
    let branch = chat.branch.as_deref().map(shown_branch).unwrap_or_default();
    let project = chat.project.as_deref().unwrap_or_default();
    let server = chat.server.as_deref().unwrap_or_default();
    let fields = [
        Field::title(&chat.title),
        Field::other(&number, 1.0),
        Field::other(pull_title, 0.5),
        Field::other(branch, 0.6),
        Field::other(project, 0.25),
        Field::other(server, 0.25),
    ];
    let labels = ["", "Pull request", "Pull request", "Branch", "Project", "Server"];
    let linked = named.is_some()
        && chat.pull_request.as_ref().map(|(number, _, _)| *number) == named
        && (!typed.contains("/pull/") || url.to_lowercase().trim_end_matches('/') == typed.trim_end_matches('/'));
    let by_id = typed.len() >= ID_MIN && chat.thread_id.to_lowercase().starts_with(typed);
    let fit = match names::fit(query, &fields, typos) {
        Some(fit) => fit,
        None if linked || by_id => Fit { quality: 1.0, whole_name: false, ranges: vec![Vec::new(); fields.len()] },
        None => return None,
    };
    let quality = if linked { fit.quality.max(1.5) } else { fit.quality };
    let hint = if fit.ranges[0].is_empty() {
        let found = (1..fields.len()).find(|&index| !fit.ranges[index].is_empty());
        match found {
            Some(index) => {
                Some(Hint { label: labels[index].into(), parts: parts(fields[index].text, &fit.ranges[index]) })
            }
            None if by_id => Some(Hint {
                label: "Id".into(),
                parts: parts(&chat.thread_id, std::slice::from_ref(&(0..typed.len().min(chat.thread_id.len())))),
            }),
            None => None,
        }
    } else {
        None
    };
    let (picked_for, picked) = picked(ranking, &chat.id);
    let row = Row {
        kind: chat.kind.unwrap_or(RowKind::Thread),
        id: chat.id.clone(),
        server_id: chat.server_id.clone(),
        title: parts(&chat.title, &fit.ranges[0]),
        detail: Vec::new(),
        hint,
        message: None,
    };
    let class = if linked { 3 } else { fit.class() };
    let score = quality * use_of(chat, ranking.now);
    Some(Ranked { row, class, score, linked, picked_for, picked, settled: chat.settled })
}

/// A branch without the prefix Motile gives its worktrees' branches.
fn shown_branch(branch: &str) -> &str {
    branch.strip_prefix("motile/").unwrap_or(branch)
}

/// The threads whose messages have what was typed, best first: those with its words together,
/// then where they start words, then by how well they fit and how lately the thread was used. A
/// chat whose title has it already is left out, unless only its message has the words together.
fn messages(ranking: &Ranking, titled: &HashSet<String>, whole_names: &HashSet<String>) -> Vec<Ranked> {
    let matcher = Matcher::new(ranking.query);
    let together = ranking.query.split_whitespace().count() > 1;
    let mut found: Vec<Ranked> = ranking
        .messages
        .iter()
        .filter_map(|found| {
            let chat = ranking
                .chats
                .iter()
                .find(|chat| chat.thread_id == found.thread.thread_id && chat.server_id == found.server_id);
            let graded = matcher.grade(&found.thread.excerpt)?;
            let phrase = together && graded.quality >= PHRASE;
            let id = chat.map_or(found.thread.thread_id.as_str(), |chat| chat.id.as_str());
            if titled.contains(id) && (!phrase || whole_names.contains(id)) {
                return None;
            }
            let tier = if phrase {
                2
            } else if graded.quality >= motile_protocol::search::PREFIX {
                1
            } else {
                0
            };
            let user = if found.thread.speaker == Speaker::User { USER_MESSAGE } else { 1.0 };
            let used = chat.map_or(1.0, |chat| use_of(chat, ranking.now));
            let (picked_for, picked) = picked(ranking, id);
            let row = Row {
                kind: chat.and_then(|chat| chat.kind).unwrap_or(RowKind::Thread),
                id: id.to_string(),
                server_id: found.server_id.clone(),
                title: vec![Part { text: chat.map(|chat| chat.title.clone()).unwrap_or_default(), matched: false }],
                detail: Vec::new(),
                hint: None,
                message: Some(search::view(found, ranking.query)),
            };
            Some(Ranked {
                row,
                class: tier,
                score: graded.quality * used * user,
                linked: false,
                picked_for,
                picked,
                settled: chat.is_some_and(|chat| chat.settled),
            })
        })
        .collect();
    found.sort_by(|a, b| {
        b.class.cmp(&a.class).then(b.picked_for.total_cmp(&a.picked_for)).then(b.score.total_cmp(&a.score))
    });
    found
}

/// `text` cut where `ranges` are, each of those set off.
fn parts(text: &str, ranges: &[std::ops::Range<usize>]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut at = 0;
    for range in ranges {
        if range.start < at || range.end > text.len() {
            continue;
        }
        if range.start > at {
            parts.push(Part { text: text[at..range.start].to_string(), matched: false });
        }
        parts.push(Part { text: text[range.clone()].to_string(), matched: true });
        at = range.end;
    }
    if at < text.len() || parts.is_empty() {
        parts.push(Part { text: text[at..].to_string(), matched: false });
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::ThreadMatch;

    const NOW: f64 = 1_000_000_000.0;
    const DAY: f64 = 86_400.0;

    fn item(id: &str, kind: ItemKind, section: &str, title: &str) -> Item {
        Item {
            id: id.into(),
            kind,
            section: section.into(),
            title: title.into(),
            keywords: Vec::new(),
            detail: String::new(),
        }
    }

    fn chat(id: &str, title: &str, days_ago: f64) -> Chat {
        Chat {
            kind: Some(RowKind::Thread),
            id: id.into(),
            thread_id: id.into(),
            server_id: "s".into(),
            title: title.into(),
            used_at: NOW - days_ago * DAY,
            ..Chat::default()
        }
    }

    fn ranked(
        query: &str,
        items: &[Item],
        chats: &[Chat],
        messages: &[Found],
        picks: &[Pick],
    ) -> Vec<(String, Vec<String>)> {
        let ranking =
            Ranking { query, items, shown: Chats::Recent, chats, current: Some("current"), messages, picks, now: NOW };
        rank(&ranking)
            .into_iter()
            .map(|section| (section.title, section.rows.into_iter().map(|row| row.id).collect()))
            .collect()
    }

    fn items() -> Vec<Item> {
        vec![
            item("archive", ItemKind::Command, "This Thread", "Archive"),
            item("settings", ItemKind::Command, "Commands", "Settings"),
            item("dark", ItemKind::Suggestion, "Suggestions", "Appearance: Dark"),
            item("project-web", ItemKind::Project, "Start a Thread In", "web"),
            item("setting-sounds", ItemKind::Setting, "Settings", "Play sounds"),
        ]
    }

    #[test]
    fn before_anything_is_typed_the_commands_come_then_the_recent_chats_then_the_projects() {
        let chats = [chat("old", "Old", 9.0), chat("current", "Open now", 0.0), chat("new", "New", 1.0)];
        assert_eq!(
            ranked("", &items(), &chats, &[], &[]),
            [
                ("This Thread".to_string(), vec!["archive".to_string()]),
                ("Commands".into(), vec!["settings".into()]),
                ("Recent".into(), vec!["new".into(), "old".into()]),
                ("Start a Thread In".into(), vec!["project-web".into()]),
            ]
        );
    }

    #[test]
    fn a_search_ranks_by_fit_then_by_use_and_puts_the_whole_name_first() {
        let chats = [chat("a", "Fix the dark mode", 30.0), chat("b", "Dark mode toggle", 1.0), chat("c", "Dark", 60.0)];
        assert_eq!(
            ranked("dark", &items(), &chats, &[], &[]),
            [
                ("Chats and Threads".to_string(), vec!["c".to_string(), "b".into(), "a".into()]),
                ("Suggestions".into(), vec!["dark".into()]),
            ]
        );
    }

    #[test]
    fn settings_and_suggestions_only_show_to_a_search_and_a_greater_than_sign_keeps_the_commands() {
        let found = ranked("sound", &items(), &[], &[], &[]);
        assert_eq!(found, [("Settings".to_string(), vec!["setting-sounds".to_string()])]);
        let commands = ranked(">set", &items(), &[chat("t", "Settings page", 0.0)], &[], &[]);
        assert_eq!(commands, [("Commands".to_string(), vec!["settings".to_string()])]);
        assert_eq!(ranked(">", &items(), &[], &[], &[]).len(), 2);
    }

    #[test]
    fn a_pull_request_or_a_branch_finds_its_thread_and_says_how() {
        let mut linked = chat("pr", "Login page", 3.0);
        linked.pull_request = Some((12, "Fix login".into(), "https://github.com/a/b/pull/12".into()));
        let mut branched = chat("branch", "Something", 3.0);
        branched.branch = Some("motile/login-flow".into());
        let chats = [chat("x", "Issue 12 notes", 0.0), linked, branched];
        let ranking = |query| Ranking {
            query,
            items: &[],
            shown: Chats::Recent,
            chats: &chats,
            current: None,
            messages: &[],
            picks: &[],
            now: NOW,
        };
        let found = rank(&ranking("#12"));
        assert_eq!(found[0].rows[0].id, "pr");
        assert_eq!(found[0].rows[0].hint.as_ref().unwrap().label, "Pull request");
        assert_eq!(rank(&ranking("https://github.com/a/b/pull/12"))[0].rows[0].id, "pr");
        let by_branch = rank(&ranking("flow"));
        let row = &by_branch[0].rows[0];
        assert_eq!((row.id.as_str(), row.hint.as_ref().unwrap().label.as_str()), ("branch", "Branch"));
        assert_eq!(row.hint.as_ref().unwrap().parts[1], Part { text: "flow".into(), matched: true });
    }

    #[test]
    fn a_title_that_fits_is_set_off() {
        let chats = [chat("a", "Fix the deploy", 0.0)];
        let ranking = Ranking {
            query: "depl",
            items: &[],
            shown: Chats::Recent,
            chats: &chats,
            current: None,
            messages: &[],
            picks: &[],
            now: NOW,
        };
        let title = &rank(&ranking)[0].rows[0].title;
        assert_eq!(
            title,
            &[
                Part { text: "Fix the ".into(), matched: false },
                Part { text: "depl".into(), matched: true },
                Part { text: "oy".into(), matched: false }
            ]
        );
    }

    fn message(thread_id: &str, excerpt: &str) -> Found {
        let thread = ThreadMatch {
            thread_id: thread_id.into(),
            speaker: Speaker::Agent,
            excerpt: excerpt.into(),
            item_id: "item".into(),
            origin: None,
            bot_id: None,
            group_id: None,
        };
        Found { server_id: "s".into(), asked: "s".into(), thread }
    }

    #[test]
    fn messages_come_after_unless_they_have_the_words_together_and_skip_what_the_titles_found() {
        let chats = [chat("a", "Deploy notes", 0.0), chat("b", "Other", 0.0), chat("c", "More", 0.0)];
        let messages = [
            message("a", "the deploy failed"),
            message("b", "deploy it, then it failed"),
            message("c", "the deploy failed again"),
        ];
        let found = ranked("deploy failed", &[], &chats, &messages, &[]);
        assert_eq!(found[0], ("In Messages".to_string(), vec!["a".to_string(), "c".into(), "b".into()]));
        let loose = ranked("failed deploy", &[], &chats, &messages[1..2], &[]);
        assert_eq!(loose, [("In Messages".to_string(), vec!["b".to_string()])]);
        let one_word = ranked("deploy", &[], &chats, &messages, &[]);
        assert_eq!(one_word[0].1, ["a"]);
        assert_eq!(one_word[1], ("In Messages".to_string(), vec!["b".to_string(), "c".into()]));
    }

    #[test]
    fn a_command_that_fits_every_word_comes_before_messages_that_have_them_together() {
        let items = [item("add-project", ItemKind::Command, "Commands", "Add a Project")];
        let chats = [chat("a", "Move buttons", 0.0)];
        let messages = [message("a", "the add project thing should be at the top")];
        let found = ranked("add project", &items, &chats, &messages, &[]);
        assert_eq!(found[0], ("Commands".to_string(), vec!["add-project".to_string()]));
        assert_eq!(found[1].0, "In Messages");
    }

    #[test]
    fn what_was_picked_for_a_search_comes_first_for_it_and_old_picks_are_forgotten() {
        let chats = [chat("a", "Deploy web", 0.0), chat("b", "Deploy api", 5.0)];
        let mut picks = Vec::new();
        remember(&mut picks, "Deploy api", "b", NOW - DAY);
        assert_eq!(ranked("dep", &[], &chats, &[], &picks)[0].1, ["b", "a"]);
        assert_eq!(ranked("web", &[], &chats, &[], &picks)[0].1, ["a"]);
        remember(&mut picks, "x", "b", NOW + PICK_DAYS * DAY);
        assert_eq!(picks.len(), 1);
        for query in ["one", "two", "three", "four"] {
            remember(&mut picks, query, "b", NOW + PICK_DAYS * DAY);
        }
        assert_eq!(picks.iter().map(|pick| pick.query.as_str()).collect::<Vec<_>>(), ["two", "three", "four"]);
    }
}
