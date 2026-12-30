//! Looks for what a question is about among the threads: their messages, their titles and their highlights.
//! A thread counts for the ideas it has anywhere in it, in whichever words, so that one found by a word in
//! one message and by another in the next comes first. Only the best few are read.

use std::collections::{BTreeMap, HashMap, HashSet};

use motile_protocol::ask::{LookIn, Lookup, MAX_IDEAS, MAX_SEARCH, MAX_SEARCHES, Order, Sighting, best, short_words};
use motile_protocol::highlights;
use motile_protocol::search::{self, Graded, Matcher};
use motile_protocol::wire::{Actor, Item, Speaker};
use rusqlite::{Connection, OptionalExtension, params};

use super::index::Source;
use crate::store::Store;

/// How many of the best are read, to check that what was looked for is words of theirs.
const READ: usize = 60;
/// How many of a thread's messages are read for each idea, at most.
const READ_EACH: usize = 6;
/// Messages this close are about the same thing.
const NEAR: i64 = 4;
const NEAR_LIFT: f64 = 1.4;
/// A long thread says something of everything: past this many items it counts for less.
const LONG_THREAD: f64 = 400.0;
const TITLE_LIFT: f64 = 1.5;
/// How much more a message counts of who was asked for, and of the user when no one was.
const ASKED_LIFT: f64 = 3.0;
const USER_LIFT: f64 = 1.5;
/// How many messages of one thread are answered with.
const PER_THREAD: usize = 3;
/// A thread's last change lifts it less by half every two weeks.
const HALF_LIFE: f64 = 14.0 * 24.0 * 3600.0;
/// How much of the line a message is opened at is lit, in characters.
const LIT: usize = 160;

struct Known {
    origin: String,
    id: String,
    title: String,
    updated_at: f64,
}

/// One of the ways an idea is searched for.
struct Way {
    /// What `item_search` and `item_words` match, unless the search has no such words.
    letters: Option<String>,
    words: Option<String>,
    matcher: Matcher,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Spot {
    source: Source,
    message: i64,
    seq: i64,
    user: bool,
    at: i64,
}

/// A thread with where each idea is in it.
struct Candidate {
    thread: usize,
    spots: Vec<Vec<Spot>>,
    titled: Vec<bool>,
}

impl Candidate {
    fn has(&self, idea: usize) -> bool {
        self.titled[idea] || !self.spots[idea].is_empty()
    }

    fn ideas(&self) -> usize {
        (0..self.spots.len()).filter(|idea| self.has(*idea)).count()
    }
}

/// What a message says, as far as it is of the user's or of the agent's.
struct Read {
    item: Item,
    text: String,
}

impl Store {
    /// What `lookup` describes in the server's threads and in its copies of `origins`', best first.
    pub fn look_up(&self, lookup: &Lookup, limit: u32, origins: &[String]) -> rusqlite::Result<Vec<Sighting>> {
        let connection = self.reader();
        let threads = threads(&connection, lookup, origins)?;
        let ideas: Vec<Vec<Way>> = lookup.ideas.iter().take(MAX_IDEAS).map(|idea| ways(idea)).collect();
        let ideas: Vec<Vec<Way>> = ideas.into_iter().filter(|idea| !idea.is_empty()).collect();
        let search = Search { connection: &connection, lookup, threads, ideas, now: motile_protocol::now() };
        let found = match lookup.look_in {
            LookIn::App => Vec::new(),
            LookIn::Highlights => search.highlights()?,
            _ if search.ideas.is_empty() => search.of_the_time(limit as usize)?,
            LookIn::Threads => search.threads()?,
            LookIn::Messages | LookIn::Quotes => search.messages()?,
        };
        Ok(best(found, lookup.order, limit as usize))
    }
}

fn ways(idea: &[String]) -> Vec<Way> {
    let quoted = |word: &String| format!("\"{}\"", word.replace('"', "\"\""));
    let way = |query: &String| {
        let query: String = query.chars().take(MAX_SEARCH).collect();
        let tokens = search::tokens(&query);
        let letters: Vec<String> = tokens.long.iter().map(quoted).collect();
        let words: Vec<String> =
            tokens.short.iter().flat_map(|word| short_words(word)).map(|word| quoted(&word)).collect();
        let joined = |words: Vec<String>| (!words.is_empty()).then(|| words.join(" "));
        let way = Way { letters: joined(letters), words: joined(words), matcher: Matcher::new(&query) };
        (way.letters.is_some() || way.words.is_some()).then_some(way)
    };
    idea.iter().take(MAX_SEARCHES).filter_map(way).collect()
}

/// The best place of an idea in `text`, when it is there as words.
fn graded(idea: &[Way], text: &str) -> Option<Graded> {
    let grades = idea.iter().filter_map(|way| way.matcher.grade(text));
    grades.filter(|graded| graded.quality >= search::PREFIX).max_by(|a, b| a.quality.total_cmp(&b.quality))
}

/// The threads to look in: not those an agent started, whose work shows in the one that did.
fn threads(connection: &Connection, lookup: &Lookup, origins: &[String]) -> rusqlite::Result<Vec<Known>> {
    let mut statement = connection.prepare_cached(
        "SELECT '', id, title, project_id, updated_at FROM threads WHERE parent_thread IS NULL
         UNION ALL
         SELECT origin, id, json_extract(payload, '$.title'), json_extract(payload, '$.project_id'),
                json_extract(payload, '$.updated_at')
         FROM copied_threads
         WHERE origin IN (SELECT value FROM json_each(?1)) AND json_extract(payload, '$.parent') IS NULL
         UNION ALL
         SELECT origin, id, json_extract(payload, '$.thread.title'), json_extract(payload, '$.thread.project_id'),
                json_extract(payload, '$.thread.updated_at')
         FROM copied_chats WHERE origin IN (SELECT value FROM json_each(?1))",
    )?;
    let origins = serde_json::to_string(origins).unwrap_or_default();
    let rows = statement.query_map([origins], |row| {
        let project: Option<String> = row.get(3)?;
        let known = Known {
            origin: row.get(0)?,
            id: row.get(1)?,
            title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            updated_at: row.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
        };
        Ok((known, project.unwrap_or_default()))
    })?;
    let wanted = |(known, project): &(Known, String)| {
        lookup.thread_id.as_ref().is_none_or(|id| *id == known.id)
            && (lookup.projects.is_empty() || lookup.projects.contains(project))
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(wanted).map(|(known, _)| known).collect())
}

struct Search<'a> {
    connection: &'a Connection,
    lookup: &'a Lookup,
    threads: Vec<Known>,
    ideas: Vec<Vec<Way>>,
    now: f64,
}

impl Search<'_> {
    fn in_time(&self, at: f64) -> bool {
        self.lookup.from.is_none_or(|from| at >= from) && self.lookup.until.is_none_or(|until| at < until)
    }

    fn sources(&self) -> impl Iterator<Item = Source> {
        let copied = self.threads.iter().any(|thread| !thread.origin.is_empty());
        Source::ALL.into_iter().filter(move |source| copied || *source == Source::Own)
    }

    /// The threads, by the numbers the messages' places name them by.
    fn numbers(&self) -> rusqlite::Result<HashMap<i64, usize>> {
        let by_id: HashMap<(&str, &str), usize> = self
            .threads
            .iter()
            .enumerate()
            .map(|(at, thread)| ((thread.origin.as_str(), thread.id.as_str()), at))
            .collect();
        let mut statement = self.connection.prepare_cached("SELECT number, origin, thread_id FROM message_threads")?;
        let mut rows = statement.query([])?;
        let mut numbers = HashMap::new();
        while let Some(row) = rows.next()? {
            if let Some(at) = by_id.get(&(row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?)) {
                numbers.insert(row.get(0)?, *at);
            }
        }
        Ok(numbers)
    }

    /// Where the search is in the messages, by the index alone.
    fn spots(&self, source: Source, way: &Way) -> rusqlite::Result<Vec<(i64, Spot)>> {
        let (letters, words, places) = (source.letters(), source.words(), source.places());
        let has_letters = format!("SELECT rowid FROM {letters} WHERE {letters} MATCH ?1");
        let has_words = format!("SELECT rowid FROM {words} WHERE {words} MATCH ?2");
        let found = match (&way.letters, &way.words) {
            (Some(_), Some(_)) => format!("{has_letters} INTERSECT {has_words}"),
            (Some(_), None) => format!("{has_letters} AND ?2 IS NULL"),
            _ => format!("{has_words} AND ?1 IS NULL"),
        };
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT thread, message, seq, user, at FROM ({found}) AS found JOIN {places} ON message = found.rowid"
        ))?;
        let rows = statement.query_map(params![way.letters, way.words], |row| {
            let spot = Spot { source, message: row.get(1)?, seq: row.get(2)?, user: row.get(3)?, at: row.get(4)? };
            Ok((row.get(0)?, spot))
        })?;
        rows.collect()
    }

    /// Every thread with any of the ideas, best first, by the index and the titles alone.
    fn candidates(&self, strictly: bool) -> rusqlite::Result<Vec<Candidate>> {
        let numbers = self.numbers()?;
        let mut found: BTreeMap<usize, Candidate> = BTreeMap::new();
        let empty = |thread: usize| Candidate {
            thread,
            spots: vec![Vec::new(); self.ideas.len()],
            titled: vec![false; self.ideas.len()],
        };
        for (idea, ways) in self.ideas.iter().enumerate() {
            let mut seen: HashSet<Spot> = HashSet::new();
            for source in self.sources() {
                for way in ways {
                    for (number, spot) in self.spots(source, way)? {
                        let Some(thread) = numbers.get(&number) else { continue };
                        if !self.in_time(spot.at as f64) || strictly && !self.said_by_asked(spot) || !seen.insert(spot)
                        {
                            continue;
                        }
                        found.entry(*thread).or_insert_with(|| empty(*thread)).spots[idea].push(spot);
                    }
                }
            }
            for (thread, known) in self.threads.iter().enumerate() {
                if self.in_time(known.updated_at) && graded(ways, &known.title).is_some() {
                    found.entry(thread).or_insert_with(|| empty(thread)).titled[idea] = true;
                }
            }
        }
        let mut found: Vec<Candidate> = found.into_values().collect();
        for candidate in &mut found {
            candidate.spots.iter_mut().for_each(|spots| spots.sort_unstable_by_key(|spot| spot.seq));
        }
        self.sort_candidates(&mut found);
        Ok(found)
    }

    fn sort_candidates(&self, candidates: &mut Vec<Candidate>) {
        let rarity = self.rarity(candidates);
        let mut scored: Vec<(usize, f64, Candidate)> = std::mem::take(candidates)
            .into_iter()
            .map(|candidate| (candidate.ideas(), self.score(&candidate, &rarity), candidate))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        candidates.extend(scored.into_iter().map(|(_, _, candidate)| candidate));
    }

    fn said_by_asked(&self, spot: Spot) -> bool {
        self.lookup.said_by.is_none_or(|speaker| (speaker == Speaker::User) == spot.user)
    }

    /// How much finding each idea says: more the fewer threads have it.
    fn rarity(&self, candidates: &[Candidate]) -> Vec<f64> {
        let threads = self.threads.len() as f64;
        let having = |idea: usize| candidates.iter().filter(|candidate| candidate.has(idea)).count().max(1) as f64;
        (0..self.ideas.len()).map(|idea| (1.0 + threads / having(idea)).ln()).collect()
    }

    fn score(&self, candidate: &Candidate, rarity: &[f64]) -> f64 {
        let weight = |spot: &Spot| match self.lookup.said_by {
            Some(_) if self.said_by_asked(*spot) => ASKED_LIFT,
            Some(_) => 0.5,
            None if spot.user => USER_LIFT,
            _ => 1.0,
        };
        let words: f64 = (0..self.ideas.len())
            .map(|idea| {
                let said: f64 = candidate.spots[idea].iter().map(weight).sum();
                let titled = if candidate.titled[idea] { TITLE_LIFT } else { 0.0 };
                rarity[idea] * ((1.0 + said).ln() + titled)
            })
            .sum();
        let near = if self.together(candidate) { NEAR_LIFT } else { 1.0 };
        let last = candidate.spots.iter().flatten().map(|spot| spot.seq).max().unwrap_or(0) as f64;
        let length = 1.0 + (1.0 + last / LONG_THREAD).ln();
        let ideas = candidate.ideas().max(1) as f64;
        let asked = (0..self.ideas.len()).filter(|idea| {
            candidate.titled[*idea] || candidate.spots[*idea].iter().any(|spot| self.said_by_asked(*spot))
        });
        let asked = 0.4 + 0.6 * asked.count() as f64 / ideas;
        words * near * asked / length * (1.0 + 0.5 * self.recency(self.threads[candidate.thread].updated_at))
    }

    fn recency(&self, at: f64) -> f64 {
        0.5_f64.powf((self.now - at).max(0.0) / HALF_LIFE)
    }

    /// Whether every idea it has is in messages near one another.
    fn together(&self, candidate: &Candidate) -> bool {
        let said: Vec<&Vec<Spot>> = candidate.spots.iter().filter(|spots| !spots.is_empty()).collect();
        let Some(rarest) = said.iter().min_by_key(|spots| spots.len()).filter(|_| said.len() > 1) else { return false };
        rarest.iter().any(|spot| {
            said.iter().all(|spots| {
                let at = spots.partition_point(|other| other.seq < spot.seq - NEAR);
                spots.get(at).is_some_and(|other| other.seq <= spot.seq + NEAR)
            })
        })
    }

    fn read(&self, spot: Spot) -> rusqlite::Result<Option<Read>> {
        let mut statement =
            self.connection.prepare_cached(&format!("SELECT payload FROM {} WHERE rowid = ?1", spot.source.items()))?;
        let item = statement
            .query_row([spot.message], |row| Ok(serde_json::from_str::<Item>(row.get_ref(0)?.as_str()?).ok()))
            .optional()?
            .flatten();
        let text = item.as_ref().and_then(|item| item.message().map(|text| search::link_text(&text)));
        Ok(item.zip(text).map(|(item, text)| Read { item, text }))
    }

    /// The first message with the idea as words, of who was asked for or else of the user when there is one.
    fn opening(&self, idea: usize, spots: &[Spot]) -> rusqlite::Result<Option<(Spot, Read, Graded)>> {
        let asked = self.lookup.said_by.unwrap_or(Speaker::User) == Speaker::User;
        let (first, others): (Vec<&Spot>, Vec<&Spot>) = spots.iter().partition(|spot| spot.user == asked);
        let spots = first.into_iter().take(READ_EACH).chain(others.into_iter().take(READ_EACH));
        for spot in spots {
            let Some(read) = self.read(*spot)? else { continue };
            if let Some(graded) = graded(&self.ideas[idea], &read.text) {
                return Ok(Some((*spot, read, graded)));
            }
        }
        Ok(None)
    }

    /// The threads, each opening at the message that has what the thread says least of.
    fn threads(&self) -> rusqlite::Result<Vec<Sighting>> {
        let mut candidates = self.candidates(false)?;
        candidates.truncate(READ);
        let mut openings = HashMap::new();
        for candidate in &mut candidates {
            for idea in 0..self.ideas.len() {
                match self.opening(idea, &candidate.spots[idea])? {
                    Some(opening) => drop(openings.insert((candidate.thread, idea), opening)),
                    None => candidate.spots[idea].clear(),
                }
            }
        }
        candidates.retain(|candidate| candidate.ideas() > 0);
        let rarity = self.rarity(&candidates);
        let most = candidates.iter().map(Candidate::ideas).max().unwrap_or(0);
        candidates.retain(|candidate| candidate.ideas() + 1 >= most);
        let sighting = |candidate: &Candidate| {
            let said = (0..self.ideas.len()).filter(|idea| !candidate.spots[*idea].is_empty());
            let rarest = said.min_by(|a, b| {
                let messages = |idea: usize| candidate.spots[idea].len();
                messages(*a).cmp(&messages(*b)).then(rarity[*b].total_cmp(&rarity[*a]))
            });
            let opening = rarest.and_then(|idea| openings.remove(&(candidate.thread, idea)));
            let mut sighting = match opening {
                Some((spot, read, graded)) => self.message(candidate.thread, spot, &read, graded),
                None => self.titled(candidate.thread),
            };
            if sighting.item_id.is_empty() {
                sighting.excerpt = self.first_asked(candidate.thread)?;
            }
            sighting.at = self.threads[candidate.thread].updated_at;
            Ok(Sighting { ideas: candidate.ideas() as u32, score: self.score(candidate, &rarity), ..sighting })
        };
        candidates.iter().map(sighting).collect()
    }

    /// What the user asked first in a thread, which says what it is about when only its title was found.
    fn first_asked(&self, thread: usize) -> rusqlite::Result<String> {
        let known = &self.threads[thread];
        let from = if known.origin.is_empty() { "items WHERE ?1 = ''" } else { "copied_items WHERE origin = ?1" };
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT payload FROM {from} AND thread_id = ?2 AND json_extract(payload, '$.type') = 'user'
             AND json_extract(payload, '$.parent') IS NULL ORDER BY seq LIMIT 1"
        ))?;
        let payload: Option<String> = statement.query_row([&known.origin, &known.id], |row| row.get(0)).optional()?;
        let said = payload.and_then(|payload| serde_json::from_str::<Item>(&payload).ok());
        let said = said.as_ref().and_then(Item::message);
        Ok(said.map(|said| search::passage(&search::link_text(&said), 0)).unwrap_or_default())
    }

    /// The messages: those with the most ideas themselves, then in the threads with the most.
    fn messages(&self) -> rusqlite::Result<Vec<Sighting>> {
        let mut candidates = self.candidates(true)?;
        candidates.truncate(READ);
        let rarity = self.rarity(&candidates);
        let mut found = Vec::new();
        for candidate in &candidates {
            let mut spots: HashMap<Spot, usize> = HashMap::new();
            for spot in candidate.spots.iter().flatten() {
                *spots.entry(*spot).or_default() += 1;
            }
            let mut spots: Vec<(Spot, usize)> = spots.into_iter().collect();
            spots.sort_by_key(|(spot, ideas)| {
                let by_time = if self.lookup.order == Order::Oldest { spot.seq } else { -spot.seq };
                match self.lookup.order {
                    Order::Best => (std::cmp::Reverse(*ideas), !spot.user, by_time),
                    _ => (std::cmp::Reverse(0), false, by_time),
                }
            });
            let mut kept = 0;
            for (spot, _) in spots.into_iter().take(READ_EACH * 2) {
                let Some(read) = self.read(spot)? else { continue };
                let grades: Vec<Option<Graded>> = self.ideas.iter().map(|idea| graded(idea, &read.text)).collect();
                let has = grades.iter().flatten().count();
                let rarest = (0..grades.len()).filter(|idea| grades[*idea].is_some());
                let rarest = rarest.max_by(|a, b| rarity[*a].total_cmp(&rarity[*b]));
                let Some(best) = rarest.and_then(|idea| grades[idea]) else { continue };
                let said: f64 = (0..grades.len()).filter(|idea| grades[*idea].is_some()).map(|idea| rarity[idea]).sum();
                let around = candidate.ideas() as f64 / self.ideas.len() as f64;
                let user = if spot.user { USER_LIFT } else { 1.0 };
                let score = said * user * (1.0 + around) * (1.0 + 0.5 * self.recency(spot.at as f64));
                let message = self.message(candidate.thread, spot, &read, best);
                found.push(Sighting { ideas: has as u32, score, ..message });
                kept += 1;
                if kept == PER_THREAD {
                    break;
                }
            }
        }
        Ok(found)
    }

    /// What was said, or which threads went on, in the time asked for, when that is all that was.
    fn of_the_time(&self, limit: usize) -> rusqlite::Result<Vec<Sighting>> {
        let threads = self.lookup.look_in == LookIn::Threads;
        let numbers = self.numbers()?;
        let mut spots: Vec<(usize, Spot)> = Vec::new();
        for source in self.sources() {
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT thread, message, seq, user, at FROM {} WHERE at >= ?1 AND at < ?2",
                source.places()
            ))?;
            let bound = |time: Option<f64>, open: i64| time.map_or(open, |time| time as i64);
            let time = [bound(self.lookup.from, i64::MIN), bound(self.lookup.until, i64::MAX)];
            let mut rows = statement.query(time)?;
            while let Some(row) = rows.next()? {
                let Some(thread) = numbers.get(&row.get(0)?) else { continue };
                let spot = Spot { source, message: row.get(1)?, seq: row.get(2)?, user: row.get(3)?, at: row.get(4)? };
                if self.said_by_asked(spot) {
                    spots.push((*thread, spot));
                }
            }
        }
        spots.sort_by_key(|(_, spot)| if self.lookup.order == Order::Oldest { spot.at } else { -spot.at });
        let mut seen = HashSet::new();
        spots.retain(|(thread, _)| !threads || seen.insert(*thread));
        let start = Graded { quality: 0.0, offset: 0 };
        let mut found = Vec::new();
        for (thread, spot) in spots.into_iter().take(limit) {
            let Some(read) = self.read(spot)? else { continue };
            let sighting = self.message(thread, spot, &read, start);
            found.push(Sighting { score: spot.at as f64, ..sighting });
        }
        Ok(found)
    }

    fn highlights(&self) -> rusqlite::Result<Vec<Sighting>> {
        let mut found = Vec::new();
        for (thread, item) in self.highlighted()? {
            let known = &self.threads[thread];
            let message = item.message().unwrap_or_default();
            for (highlight, passage) in highlights::passages(&item) {
                let by = match highlight.by {
                    Actor::Agent { .. } | Actor::Bot { .. } | Actor::Server { .. } => Speaker::Agent,
                    Actor::User { .. } | Actor::Unknown => Speaker::User,
                };
                if !self.in_time(highlight.at) || self.lookup.highlighted_by.is_some_and(|wanted| wanted != by) {
                    continue;
                }
                let speaker = speaker(&item);
                if self.lookup.said_by.is_some_and(|wanted| wanted != speaker) {
                    continue;
                }
                let places = [(3.0, passage.as_str()), (2.0, known.title.as_str()), (1.0, &message)];
                let lift = |idea: &Vec<Way>| {
                    let place = places.iter().find(|(_, text)| graded(idea, text).is_some());
                    place.map(|(lift, _)| *lift)
                };
                let lifts: Vec<f64> = self.ideas.iter().filter_map(lift).collect();
                if !self.ideas.is_empty() && lifts.is_empty() {
                    continue;
                }
                found.push(Sighting {
                    thread_id: known.id.clone(),
                    origin: Some(known.origin.clone()).filter(|origin| !origin.is_empty()),
                    title: known.title.clone(),
                    item_id: item.id.clone(),
                    speaker,
                    excerpt: search::passage(&passage, 0),
                    words: passage,
                    highlighted_by: Some(by),
                    at: highlight.at,
                    ideas: lifts.len() as u32,
                    score: lifts.iter().sum::<f64>() + self.recency(highlight.at),
                });
            }
        }
        Ok(found)
    }

    /// The items with highlights, each with its thread.
    fn highlighted(&self) -> rusqlite::Result<Vec<(usize, Item)>> {
        let by_id: HashMap<(&str, &str), usize> = self
            .threads
            .iter()
            .enumerate()
            .map(|(at, thread)| ((thread.origin.as_str(), thread.id.as_str()), at))
            .collect();
        let queries = [
            (Source::Own, "SELECT '', thread_id, payload FROM items WHERE highlighted"),
            (
                Source::Copied,
                "SELECT items.origin, items.thread_id, items.payload FROM copied_highlights AS noted
                 CROSS JOIN copied_items AS items
                     ON items.origin = noted.origin AND items.thread_id = noted.thread_id AND items.id = noted.id",
            ),
        ];
        let mut found = Vec::new();
        for (_, query) in queries.iter().filter(|(source, _)| self.sources().any(|searched| searched == *source)) {
            let mut statement = self.connection.prepare_cached(query)?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let thread = by_id.get(&(row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?));
                let Some(thread) = thread else { continue };
                if let Ok(item) = serde_json::from_str(row.get_ref(2)?.as_str()?) {
                    found.push((*thread, item));
                }
            }
        }
        Ok(found)
    }

    fn message(&self, thread: usize, spot: Spot, read: &Read, graded: Graded) -> Sighting {
        Sighting {
            item_id: read.item.id.clone(),
            speaker: if spot.user { Speaker::User } else { Speaker::Agent },
            excerpt: search::passage(&read.text, graded.offset),
            words: if graded.quality > 0.0 { lit(&read.text, graded.offset) } else { String::new() },
            at: spot.at as f64,
            ..self.titled(thread)
        }
    }

    fn titled(&self, thread: usize) -> Sighting {
        let known = &self.threads[thread];
        Sighting {
            thread_id: known.id.clone(),
            origin: Some(known.origin.clone()).filter(|origin| !origin.is_empty()),
            title: known.title.clone(),
            item_id: String::new(),
            speaker: Speaker::User,
            excerpt: String::new(),
            words: String::new(),
            highlighted_by: None,
            at: known.updated_at,
            ideas: 0,
            score: 0.0,
        }
    }
}

fn speaker(item: &Item) -> Speaker {
    match item.kind {
        motile_protocol::wire::ItemKind::User { .. } => Speaker::User,
        _ => Speaker::Agent,
    }
}

/// The sentence at `offset`, without the marks its Markdown starts with, as the row shows it.
fn lit(text: &str, offset: usize) -> String {
    let ends = |before: &str| before.rfind(['\n', '|']).map_or(0, |at| at + 1).max(sentence_end(before));
    let start = text.get(..offset).map_or(0, ends);
    let line = text[start..].lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let line = line.split('|').next().unwrap_or_default();
    let line = line.trim_start_matches(|letter: char| letter.is_whitespace() || "#>*-+".contains(letter));
    let plain = line.replace("**", "").replace('`', "");
    let mut cut: String = plain.chars().take(LIT).collect();
    if cut.len() < plain.len()
        && let Some(space) = cut.rfind(' ')
    {
        cut.truncate(space);
    }
    cut.trim_end().to_string()
}

fn sentence_end(before: &str) -> usize {
    [". ", "? ", "! "].iter().filter_map(|end| before.rfind(end)).max().map_or(0, |at| at + 2)
}
