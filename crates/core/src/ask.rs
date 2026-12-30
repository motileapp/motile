//! "Ask AI" in the command panel, as it shows: what a question goes to the servers with, and
//! what they found as rows of the panel.

use std::collections::{HashMap, HashSet};

use chrono::{Days, Local, NaiveDate, TimeZone};
use motile_protocol::ask::{AskRow, LookIn, Lookup, MAX_ROWS, Plan, Sighting};
use motile_protocol::quotes;
use motile_protocol::search::ranges_of;
use serde::Serialize;

use crate::palette::{Chat, Item, ItemKind, Row, RowKind, Section};
use crate::search::{MatchView, Part, Passage};

/// How many rows of a kind show.
pub const SHOWN: usize = 8;
/// How many each server answers with, as some may be of threads this device doesn't know.
pub const LIMIT: u32 = 20;

/// How far the answer to a question is.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The model reads the question.
    Reading,
    /// The servers look for what it made of it.
    Searching,
    Done,
    Failed,
}

/// The answer to a question, as far as it has come.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Answer {
    pub question: String,
    pub phase: Phase,
    /// What is being done, while something is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    pub sections: Vec<Section>,
    /// The first row does something at once, as stopping the agent, so Return must not run it unchosen.
    pub first_acts: bool,
    /// What wasn't searched, or why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The rows of the panel as the writer reads them.
pub fn offered(items: &[Item]) -> Vec<AskRow> {
    let row = |item: &Item| {
        let about = [item.section.as_str(), item.detail.as_str(), &item.keywords.join(" ")];
        let about: Vec<&str> = about.into_iter().filter(|text| !text.is_empty()).collect();
        AskRow { id: item.id.clone(), title: item.title.clone(), detail: about.join(" · ") }
    };
    // The commands and the settings first, as there can be any number of projects.
    let (projects, others): (Vec<&Item>, Vec<&Item>) = items.iter().partition(|item| item.kind == ItemKind::Project);
    others.into_iter().chain(projects).take(MAX_ROWS).map(row).collect()
}

/// What the servers look for. `projects` are the ids of each named one, on every server.
pub fn lookup(plan: &Plan, projects: &HashMap<String, Vec<String>>, open: Option<&str>) -> Lookup {
    Lookup {
        look_in: plan.look_in,
        ideas: plan.ideas.clone(),
        said_by: plan.said_by,
        highlighted_by: plan.highlighted_by,
        from: plan.from_day.as_deref().and_then(|day| midnight(day, 0)),
        until: plan.to_day.as_deref().and_then(|day| midnight(day, 1)),
        projects: plan.projects.iter().filter_map(|name| projects.get(name)).flatten().cloned().collect(),
        thread_id: open.filter(|_| plan.this_thread).map(String::from),
        order: plan.order,
    }
}

/// When the day `after` days after `day` starts here, in seconds since 1970.
fn midnight(day: &str, after: u64) -> Option<f64> {
    let day: NaiveDate = day.parse().ok()?;
    let start = day.checked_add_days(Days::new(after))?.and_hms_opt(0, 0, 0)?;
    Some(Local.from_local_datetime(&start).earliest()?.timestamp() as f64)
}

/// What was found by a server, or in its copies of another.
#[derive(Clone, Debug)]
pub struct Found {
    pub server_id: String,
    pub sighting: Sighting,
}

/// The sections: the panel's own rows and what was found, whichever the question is about first.
pub fn sections(plan: &Plan, items: &[Item], found: &[Found], chats: &[Chat]) -> Vec<Section> {
    let own: Vec<&Item> = plan.rows.iter().filter_map(|id| items.iter().find(|item| item.id == *id)).collect();
    let is_setting = |item: &Item| item.kind == ItemKind::Setting;
    let settings_first = own.first().is_some_and(|item| is_setting(item));
    let own = |title: &str, settings: bool| Section {
        title: title.into(),
        rows: own.iter().filter(|item| is_setting(item) == settings).map(|item| item_row(item)).collect(),
    };
    let mut own = vec![own("Settings", true), own("In the App", false)];
    if !settings_first {
        own.reverse();
    }
    let servers: HashMap<(&str, &str), &str> =
        found.iter().map(|found| (key(&found.sighting), found.server_id.as_str())).collect();
    let known: HashMap<(&str, &str), &Chat> =
        chats.iter().map(|chat| ((chat.server_id.as_str(), chat.thread_id.as_str()), chat)).collect();
    let chat = |sighting: &Sighting| known.get(&(*servers.get(&key(sighting))?, sighting.thread_id.as_str())).copied();
    // Only those this device can open.
    let openable = found.iter().map(|found| found.sighting.clone()).filter(|sighting| chat(sighting).is_some());
    let best = motile_protocol::ask::best(openable.collect(), plan.order, SHOWN);
    let searches: Vec<String> = plan.ideas.iter().flatten().cloned().collect();
    let rows: Vec<Row> = best
        .iter()
        .filter_map(|sighting| Some(found_row(chat(sighting)?, sighting, plan.look_in, &searches)))
        .collect();
    let title = match plan.look_in {
        LookIn::App | LookIn::Threads => "Chats and Threads",
        LookIn::Messages => "Messages",
        LookIn::Quotes => "Quotes",
        LookIn::Highlights => "Highlights",
    };
    let place = if plan.look_in == LookIn::App { own.len() } else { 0 };
    own.insert(place, Section { title: title.into(), rows });
    own.into_iter().filter(|section| !section.rows.is_empty()).collect()
}

/// The panel's rows that change something as they are run, without asking first.
pub fn first_acts(sections: &[Section]) -> bool {
    const ACTS: [&str; 10] = [
        "stop",
        "done",
        "sleep",
        "mute",
        "continue",
        "fork",
        "merge-back",
        "turn-into-project",
        "no-project",
        "side-chat",
    ];
    let first = sections.first().and_then(|section| section.rows.first());
    first.is_some_and(|row| {
        row.kind == RowKind::Item
            && (ACTS.contains(&row.id.as_str()) || row.id.starts_with("update-") || row.id.starts_with("move-project-"))
    })
}

fn key(sighting: &Sighting) -> (&str, &str) {
    (sighting.thread_id.as_str(), sighting.item_id.as_str())
}

/// A row of the panel's own, with all it says of itself, which wraps as what was found does.
fn item_row(item: &Item) -> Row {
    let about = (!item.detail.is_empty()).then(|| Part { text: item.detail.clone(), matched: false });
    Row {
        kind: RowKind::Item,
        id: item.id.clone(),
        server_id: String::new(),
        title: vec![Part { text: item.title.clone(), matched: false }],
        detail: about.into_iter().collect(),
        hint: None,
        message: None,
    }
}

fn found_row(chat: &Chat, sighting: &Sighting, look_in: LookIn, searches: &[String]) -> Row {
    let (server, thread, item) = (&chat.server_id, &sighting.thread_id, &sighting.item_id);
    let passage = match look_in {
        LookIn::App | LookIn::Threads => None,
        LookIn::Quotes if !sighting.words.is_empty() => Some(Passage::Quote),
        LookIn::Messages | LookIn::Quotes => Some(Passage::Message),
        LookIn::Highlights => Some(Passage::Highlight),
    };
    let quote = match sighting.words.is_empty() || passage == Some(Passage::Message) {
        true => quotes::link(quotes::Kind::Reply, server, thread, item, &sighting.excerpt),
        false => quotes::link(quotes::Kind::Quote, server, thread, item, &sighting.words),
    };
    // A highlight's words are what was found.
    let parts = |text: &str| parts(text, if passage == Some(Passage::Highlight) { &[] } else { searches });
    let message = MatchView {
        server_id: server.clone(),
        thread_id: thread.clone(),
        speaker: sighting.speaker,
        parts: parts(if passage == Some(Passage::Quote) { &sighting.words } else { &sighting.excerpt }),
        item_id: item.clone(),
        bot_id: None,
        group_id: None,
        quote,
        passage,
        at: Some(sighting.at),
    };
    Row {
        kind: chat.kind.unwrap_or(RowKind::Thread),
        id: chat.id.clone(),
        server_id: server.clone(),
        title: parts(&chat.title),
        detail: match item.is_empty() && !sighting.excerpt.is_empty() {
            true => vec![Part { text: format!("You: {}", sighting.excerpt), matched: false }],
            false => Vec::new(),
        },
        hint: None,
        message: (!item.is_empty()).then_some(message),
    }
}

fn parts(text: &str, searches: &[String]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut at = 0;
    for range in ranges_of(text, searches) {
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

/// The servers whose threads can't be searched at all, and those that still read their earlier messages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Missed {
    pub away: Vec<String>,
    pub outdated: Vec<String>,
    pub reading: Vec<String>,
}

impl Missed {
    pub fn note(&self) -> Option<String> {
        let mut said = Vec::new();
        if !self.away.is_empty() {
            said.push(format!("Couldn't search {}.", listed(&self.away)));
        }
        if !self.outdated.is_empty() {
            said.push(format!("Update {} to search it too.", listed(&self.outdated)));
        }
        if !self.reading.is_empty() {
            let reads = if self.reading.len() == 1 { "is" } else { "are" };
            said.push(format!(
                "{} {reads} still reading earlier messages after an update, so some may be missing.",
                listed(&self.reading)
            ));
        }
        (!said.is_empty()).then(|| said.join(" "))
    }
}

fn listed(names: &[String]) -> String {
    let mut seen = HashSet::new();
    let names: Vec<&str> = names.iter().map(String::as_str).filter(|name| seen.insert(*name)).collect();
    match names.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Speaker;

    use super::*;

    fn plan(look_in: LookIn, ideas: &[&[&str]]) -> Plan {
        let ideas = ideas.iter().map(|idea| idea.iter().map(|search| search.to_string()).collect()).collect();
        Plan { look_in, ideas, ..Plan::default() }
    }

    fn found(server: &str, thread: &str, item: &str, score: f64) -> Found {
        let sighting = Sighting {
            thread_id: thread.into(),
            origin: None,
            title: String::new(),
            item_id: item.into(),
            speaker: Speaker::User,
            excerpt: "Create a 3D scene of the routers".into(),
            words: "Create a 3D scene".into(),
            highlighted_by: None,
            at: 1.0,
            ideas: 2,
            score,
        };
        Found { server_id: server.into(), sighting }
    }

    fn chat(server: &str, id: &str, title: &str) -> Chat {
        Chat {
            kind: Some(RowKind::Thread),
            id: id.into(),
            thread_id: id.into(),
            server_id: server.into(),
            title: title.into(),
            ..Chat::default()
        }
    }

    #[test]
    fn a_day_is_looked_through_to_its_end() {
        let asked = Plan { from_day: Some("2026-12-29".into()), to_day: Some("2026-12-29".into()), ..Plan::default() };
        let lookup = lookup(&asked, &HashMap::new(), Some("open"));
        assert_eq!(lookup.until.unwrap() - lookup.from.unwrap(), 86_400.0);
        assert_eq!(lookup.thread_id, None, "only when the question means it");
    }

    #[test]
    fn what_servers_found_is_one_list_of_what_can_be_opened_lit_where_it_was_found() {
        let asked = plan(LookIn::Threads, &[&["router"], &["3d"]]);
        let chats = [chat("a", "one", "Router setup"), chat("b", "two", "Scene")];
        let found = [found("a", "one", "i1", 1.0), found("b", "two", "i2", 2.0), found("b", "unknown", "i3", 9.0)];

        let sections = sections(&asked, &[], &found, &chats);

        let ids: Vec<&str> = sections[0].rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!((sections.len(), ids), (1, vec!["two", "one"]));
        let message = sections[0].rows[1].message.as_ref().unwrap();
        let lit: Vec<&str> = message.parts.iter().filter(|part| part.matched).map(|part| part.text.as_str()).collect();
        assert_eq!(lit, ["3D", "router"]);
        assert_eq!(message.quote.as_deref(), Some("[Create a 3D scene](motile://quote/a/one/i1)"));
        assert!(sections[0].rows[1].title[0].matched);
    }

    #[test]
    fn a_message_opens_as_a_whole_and_a_quote_at_its_words() {
        let shown = |look_in| {
            let (found, chats) = ([found("a", "one", "i1", 1.0)], [chat("a", "one", "Router setup")]);
            let message = sections(&plan(look_in, &[&["3d"]]), &[], &found, &chats).remove(0).rows.remove(0).message;
            let message = message.unwrap();
            let said: String = message.parts.iter().map(|part| part.text.as_str()).collect();
            (message.passage.unwrap(), said, message.quote.unwrap())
        };
        let whole = "Create a 3D scene of the routers".to_string();
        let link = format!("[{whole}](motile://reply/a/one/i1)");
        assert_eq!(shown(LookIn::Messages), (Passage::Message, whole, link));
        let link = "[Create a 3D scene](motile://quote/a/one/i1)".to_string();
        assert_eq!(shown(LookIn::Quotes), (Passage::Quote, "Create a 3D scene".to_string(), link));
    }

    #[test]
    fn a_thread_found_by_its_title_says_what_it_was_asked_first() {
        let asked = plan(LookIn::Threads, &[&["router"]]);
        let sections = sections(&asked, &[], &[found("a", "one", "", 1.0)], &[chat("a", "one", "Router setup")]);
        let row = &sections[0].rows[0];
        assert_eq!(
            (row.detail[0].text.as_str(), row.message.is_none()),
            ("You: Create a 3D scene of the routers", true)
        );
    }

    #[test]
    fn a_question_about_the_app_shows_its_rows_first() {
        let item = |id: &str, kind: ItemKind| Item {
            id: id.into(),
            kind,
            section: String::new(),
            title: id.into(),
            keywords: Vec::new(),
            detail: "What it does".into(),
        };
        let items = [item("settings", ItemKind::Command), item("setting-relay", ItemKind::Setting)];
        let mut asked = plan(LookIn::App, &[]);
        asked.rows = vec!["setting-relay".into(), "settings".into(), "gone".into()];
        let sections = sections(&asked, &items, &[], &[]);
        let shown: Vec<_> = sections.iter().map(|section| (section.title.as_str(), section.rows.len())).collect();
        assert_eq!(shown, [("Settings", 1), ("In the App", 1)]);
        assert_eq!(sections[0].rows[0].detail[0].text, "What it does");
        assert!(!first_acts(&sections));
    }

    #[test]
    fn what_was_not_searched_is_said() {
        let missed = Missed { away: vec!["rig".into(), "nas".into()], ..Missed::default() };
        assert_eq!(missed.note().unwrap(), "Couldn't search rig and nas.");
        assert_eq!(Missed::default().note(), None);
    }
}
