//! Carries the account's threads between its servers, so that every server keeps a copy of every
//! other server's. A round asks each connected server how far its own log and its copies go, then
//! moves what each one lacks, batch by batch, from the origin itself or, for a removed server, from
//! the server whose copy goes furthest. The servers only keep what they don't have yet, so two
//! clients relaying at once, or a round cut off halfway, leave every copy whole.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::wire::{ChangeBatch, Message, Request, Watermark};

use crate::connection::Connection;
use crate::link::Link;

/// The first protocol whose servers keep copies of each other's threads.
pub const SYNC_PROTOCOL: u32 = 30;
/// How long a server may take to answer one request of a round.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

/// Something that answers requests to a server.
pub trait Ask: Clone + Send + Sync + 'static {
    fn ask(&self, request: Request) -> impl Future<Output = anyhow::Result<Message>> + Send;
}

impl Ask for Arc<Link> {
    async fn ask(&self, request: Request) -> anyhow::Result<Message> {
        self.request(&request).await
    }
}

impl Ask for Connection {
    async fn ask(&self, request: Request) -> anyhow::Result<Message> {
        match self.request(&request).await? {
            Message::Error { message } => Err(anyhow::anyhow!(message)),
            message => Ok(message),
        }
    }
}

/// A server of the account, by its name and platform, as the copies of it are labelled.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub name: String,
    pub platform: String,
}

/// How far a server's own log goes, and its copies of the others'.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub own: Watermark,
    pub copies: HashMap<String, Watermark>,
    /// The servers whose logs it copies from its bucket by itself.
    pub bucket: HashSet<String>,
    /// Whether its logs and copies carry the bots, which an older server's don't.
    pub bots: bool,
    /// The copies it reads again from the start, and how far each went.
    pub rereads: HashMap<String, Watermark>,
}

impl Marks {
    /// Whether its copy of `origin` has all the origin logged.
    pub fn whole(&self, origin: &str) -> bool {
        self.bots && !self.rereads.contains_key(origin)
    }

    /// How far its copy of `origin` on `log_id` has all the origin logged: past it, a copy fed by a
    /// copy that isn't whole may lack the bots, though never the threads.
    pub fn whole_to(&self, origin: &str, log_id: &str) -> u64 {
        let Some(copy) = self.copies.get(origin).filter(|copy| copy.log_id == log_id && self.bots) else { return 0 };
        self.rereads.get(origin).map_or(copy.change, |reread| reread.change.min(copy.change))
    }

    /// Its copy took `transfer` up to `mark`: a whole one read again past where the copy was ends its
    /// re-read, any other leaves where it started to be read again.
    fn carried(&mut self, transfer: &Transfer, mark: Watermark) {
        let had = self.copies.get(&transfer.origin).filter(|copy| copy.log_id == mark.log_id && !transfer.reset);
        let reached = had.map_or(mark.change, |copy| copy.change.max(mark.change));
        let reread = self.rereads.remove(&transfer.origin).filter(|reread| reread.log_id == mark.log_id);
        let reread = match reread {
            _ if !transfer.whole && mark.change > had.map_or(0, |copy| copy.change) => {
                let had = had.map_or(0, |copy| copy.change);
                Some(reread.unwrap_or(Watermark { log_id: mark.log_id.clone(), change: had }))
            }
            reread if !transfer.whole => reread,
            Some(reread) if transfer.after <= reread.change && reread.change.max(mark.change) < reached => {
                Some(Watermark { change: reread.change.max(mark.change), ..reread })
            }
            Some(reread) if transfer.after > reread.change => Some(reread),
            _ => None,
        };
        if let Some(reread) = reread {
            self.rereads.insert(transfer.origin.clone(), reread);
        }
        self.copies.insert(transfer.origin.clone(), Watermark { log_id: mark.log_id, change: reached });
    }

    /// The source of `transfer` handed out its log up to `mark`, which can be further than it
    /// said at the start of the round, while its agents work.
    fn went_to(&mut self, transfer: &Transfer, mark: &Watermark) {
        let log = match transfer.is_from_origin() {
            true => Some(&mut self.own),
            false => self.copies.get_mut(&transfer.origin),
        };
        let Some(log) = log.filter(|log| log.log_id == mark.log_id) else { return };
        log.change = log.change.max(mark.change);
        if !transfer.is_from_origin() && mark.change > transfer.until {
            let vouched = Watermark { log_id: mark.log_id.clone(), change: transfer.until };
            self.rereads.entry(transfer.origin.clone()).or_insert(vouched);
        }
    }
}

/// One server's log carried to another, starting after `after`.
#[derive(Clone, Debug, PartialEq)]
pub struct Transfer {
    pub origin: String,
    /// The server the batches come from: the origin itself, or another that has a copy.
    pub source: String,
    pub target: String,
    pub after: u64,
    /// How far the log went when the round started.
    pub until: u64,
    /// The target's copy is made again: the origin's log went back.
    pub reset: bool,
    /// The source is the origin or has all it logged; a copy fed by another reads it again later.
    pub whole: bool,
}

impl Transfer {
    fn is_from_origin(&self) -> bool {
        self.source == self.origin
    }
}

/// What a round did: how far every server's logs went after it, which origins' copies changed,
/// and why it couldn't copy to a server, by server id.
#[derive(Debug, Default)]
pub struct Round {
    pub marks: HashMap<String, Marks>,
    pub changed: HashSet<String>,
    pub failed: HashMap<String, Failure>,
}

/// Why a round couldn't copy to a server: the origin it was copying, if it got that far.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub origin: Option<String>,
    pub error: String,
}

/// What a round says while it runs.
#[derive(Clone, Debug)]
pub enum Progress {
    /// What each server lacks, once the connected ones have said how far their logs go.
    Planned(Vec<Transfer>),
    /// A batch of `origin`'s log reached `target`.
    Carried { origin: String, target: String, mark: Watermark },
}

/// How far a server's copy of `origin` has all the origin logged, and how far it goes.
fn standing(marks: &Marks, origin: &str) -> Option<(u64, u64)> {
    let copy = marks.copies.get(origin)?;
    Some((marks.whole_to(origin, &copy.log_id), copy.change))
}

/// The server whose copy of `origin` has the most of it whole, among the ones in `marks`, then
/// the one that goes furthest.
pub fn best_holder(marks: &HashMap<String, Marks>, origin: &str) -> Option<String> {
    let copies = marks.iter().filter_map(|(server, marks)| Some((server, standing(marks, origin)?)));
    copies.max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0))).map(|(server, _)| server.clone())
}

/// What each server lacks of the `origins`' logs, and where it comes from. On a `metered` network
/// a copy isn't started from the beginning, which can be large; it waits for another network.
pub fn plan(marks: &HashMap<String, Marks>, origins: &[String], metered: bool) -> Vec<Transfer> {
    let mut targets: Vec<&String> = marks.keys().collect();
    targets.sort();
    let mut transfers = Vec::new();
    for origin in origins {
        let (source, log, until) = match marks.get(origin) {
            Some(own) => (origin.clone(), &own.own, own.own.change),
            None => {
                let Some(holder) = best_holder(marks, origin) else { continue };
                let log = &marks[&holder].copies[origin];
                (holder.clone(), log, marks[&holder].whole_to(origin, &log.log_id))
            }
        };
        let from_origin = &source == origin;
        let past_bucket = |target: &String| {
            let copy = marks[target].copies.get(origin);
            !from_origin && copy.is_some_and(|copy| copy.log_id == log.log_id)
        };
        let carried = |target: &&&String| {
            **target != origin
                && **target != &source
                && (!marks[**target].bucket.contains(origin) || past_bucket(target))
        };
        let first = transfers.len();
        for target in targets.iter().filter(carried) {
            let copy = marks[*target].copies.get(origin);
            let reread = marks[*target].rereads.get(origin).filter(|reread| reread.log_id == log.log_id);
            let (after, reset) = match copy {
                None => (0, false),
                Some(copy) if copy.log_id != log.log_id && from_origin => (0, false),
                Some(copy) if copy.log_id != log.log_id => continue,
                Some(copy) if copy.change > log.change && from_origin => (0, true),
                Some(copy) => (reread.map_or(copy.change, |reread| reread.change.min(copy.change)), false),
            };
            if !reset && after >= until {
                continue;
            }
            if metered && after == 0 {
                continue;
            }
            transfers.push(Transfer {
                origin: origin.clone(),
                source: source.clone(),
                target: (*target).clone(),
                after,
                until,
                reset,
                whole: true,
            });
        }
        if !from_origin {
            let planned: HashSet<String> = transfers[first..].iter().map(|transfer| transfer.target.clone()).collect();
            transfers.extend(beyond(marks, &targets, origin, (&log.log_id, until), &planned, metered));
        }
    }
    transfers
}

/// What the furthest copy of `origin` has past `until`, as far as the round's source has it
/// whole, which every other server that has all before it or is `planned` to takes after it, as a
/// copy that isn't whole, to read again later. Its threads are whole, which a takeover keeps.
fn beyond(
    marks: &HashMap<String, Marks>,
    targets: &[&String],
    origin: &str,
    (log_id, until): (&str, u64),
    planned: &HashSet<String>,
    metered: bool,
) -> Vec<Transfer> {
    let furthest = marks
        .iter()
        .filter_map(|(server, marks)| Some((server, marks.copies.get(origin)?)))
        .filter(|(_, copy)| copy.log_id == log_id && copy.change > until)
        .max_by(|a, b| a.1.change.cmp(&b.1.change).then_with(|| b.0.cmp(a.0)));
    let Some((holder, end)) = furthest else { return Vec::new() };
    let mut transfers = Vec::new();
    for target in targets.iter().filter(|target| **target != holder) {
        let copy = marks[*target].copies.get(origin);
        let unread_bucket = copy.is_none() && marks[*target].bucket.contains(origin);
        if copy.is_some_and(|copy| copy.log_id != log_id) || unread_bucket {
            continue;
        }
        let has = copy.map_or(0, |copy| copy.change);
        if has < until && !planned.contains(*target) {
            continue;
        }
        let after = has.max(until);
        if after >= end.change || (metered && after == 0) {
            continue;
        }
        transfers.push(Transfer {
            origin: origin.to_string(),
            source: holder.clone(),
            target: (*target).clone(),
            after,
            until: end.change,
            reset: false,
            whole: false,
        });
    }
    transfers
}

async fn ask<P: Ask>(peer: &P, request: Request) -> anyhow::Result<Message> {
    tokio::time::timeout(ANSWER_TIMEOUT, peer.ask(request)).await.map_err(|_| anyhow::anyhow!("no answer in time"))?
}

async fn marks_of<P: Ask>(peer: &P) -> anyhow::Result<Marks> {
    let Message::Watermarks { own, copies, bucket, bots, rereads } = ask(peer, Request::Watermarks).await? else {
        anyhow::bail!("the server didn't say how far its logs go");
    };
    let copies = copies.into_iter().map(|copy| (copy.origin, copy.watermark)).collect();
    let rereads = rereads.into_iter().map(|copy| (copy.origin, copy.watermark)).collect();
    Ok(Marks { own, copies, bucket: bucket.into_iter().collect(), bots, rereads })
}

async fn batch<P: Ask>(source: &P, transfer: &Transfer, after: u64) -> anyhow::Result<ChangeBatch> {
    let origin = (!transfer.is_from_origin()).then(|| transfer.origin.clone());
    let until = (origin.is_some() && transfer.whole).then_some(transfer.until);
    let Message::Changes { batch } = ask(source, Request::Changes { origin, after, until }).await? else {
        anyhow::bail!("the server didn't answer with its changes");
    };
    Ok(batch)
}

/// Carries one log to one server, fetching each batch while the one before is kept. Says where
/// the target's copy ended, if it changed, and whether it was all whole: a source whole when the
/// round started vouches only for what it had then.
async fn carry<P: Ask>(
    source: &P,
    target: &P,
    transfer: &Transfer,
    origin: &Origin,
    report: &(dyn Fn(Progress) + Send + Sync),
) -> anyhow::Result<Option<(Watermark, bool)>> {
    let mut next = batch(source, transfer, transfer.after).await?;
    let mut reset = transfer.reset;
    let mut reached = None;
    let mut all_whole = transfer.whole;
    loop {
        let current = next;
        if current.up_to <= current.after && !reset {
            return Ok(reached.map(|mark| (mark, all_whole)));
        }
        let whole = transfer.is_from_origin() || (transfer.whole && current.up_to <= transfer.until);
        all_whole &= whole;
        let mark = Watermark { log_id: current.log_id.clone(), change: current.up_to };
        let apply = Request::Apply {
            origin: transfer.origin.clone(),
            name: origin.name.clone(),
            platform: origin.platform.clone(),
            batch: current.clone(),
            reset,
            whole: Some(whole),
        };
        let more = current.more;
        let fetched = if more {
            let (applied, fetched) = tokio::join!(ask(target, apply), batch(source, transfer, current.up_to));
            applied?;
            Some(fetched)
        } else {
            ask(target, apply).await?;
            None
        };
        report(Progress::Carried {
            origin: transfer.origin.clone(),
            target: transfer.target.clone(),
            mark: mark.clone(),
        });
        reached = Some(mark);
        let Some(fetched) = fetched else { return Ok(reached.map(|mark| (mark, all_whole))) };
        next = fetched?;
        reset = false;
    }
}

/// Runs a round between the connected `peers`, by server id, for the account's `origins`, telling
/// `report` what it plans and each batch it carries.
pub async fn round<P: Ask>(
    peers: HashMap<String, P>,
    origins: HashMap<String, Origin>,
    metered: bool,
    report: impl Fn(Progress) + Send + Sync + 'static,
) -> Round {
    let mut asked = tokio::task::JoinSet::new();
    for (server_id, peer) in &peers {
        let (server_id, peer) = (server_id.clone(), peer.clone());
        asked.spawn(async move { (server_id, marks_of(&peer).await) });
    }
    let mut marks = HashMap::new();
    let mut failed = HashMap::new();
    while let Some(Ok((server_id, answer))) = asked.join_next().await {
        match answer {
            Ok(found) => drop(marks.insert(server_id, found)),
            Err(error) => {
                tracing::debug!(server_id, "couldn't read how far a server's logs go: {error:#}");
                failed.insert(server_id, Failure { origin: None, error: motile_protocol::error_text(&error) });
            }
        }
    }
    let mut names: Vec<String> = origins.keys().cloned().collect();
    names.sort();
    let planned = plan(&marks, &names, metered);
    report(Progress::Planned(planned.clone()));
    let peers = Arc::new(peers);
    let origins = Arc::new(origins);
    let report = Arc::new(report);
    let mut changed = HashSet::new();
    // What is whole goes first, so that a copy isn't handed on with a tail it took meanwhile.
    for whole in [true, false] {
        let mut by_target: HashMap<String, Vec<Transfer>> = HashMap::new();
        for transfer in planned.iter().filter(|transfer| transfer.whole == whole) {
            by_target.entry(transfer.target.clone()).or_default().push(transfer.clone());
        }
        let mut carried = tokio::task::JoinSet::new();
        for (target, transfers) in by_target {
            let (peers, origins, report) = (peers.clone(), origins.clone(), report.clone());
            carried.spawn(async move {
                let mut reached = Vec::new();
                let mut failure = None;
                for transfer in transfers {
                    let (Some(source), Some(target), Some(origin)) =
                        (peers.get(&transfer.source), peers.get(&target), origins.get(&transfer.origin))
                    else {
                        continue;
                    };
                    match carry(source, target, &transfer, origin, report.as_ref()).await {
                        Ok(Some((mark, whole))) => reached.push((Transfer { whole, ..transfer }, mark)),
                        Ok(None) => {}
                        Err(error) => {
                            tracing::warn!(origin = transfer.origin, "couldn't copy a server's threads: {error:#}");
                            let error = motile_protocol::error_text(&error);
                            failure = Some(Failure { origin: Some(transfer.origin.clone()), error });
                        }
                    }
                }
                (target, reached, failure)
            });
        }
        while let Some(Ok((target, reached, failure))) = carried.join_next().await {
            for (transfer, mark) in reached {
                if let Some(source) = marks.get_mut(&transfer.source) {
                    source.went_to(&transfer, &mark);
                }
                if let Some(marks) = marks.get_mut(&target) {
                    marks.carried(&transfer, mark);
                }
                changed.insert(transfer.origin);
            }
            if let Some(failure) = failure {
                failed.insert(target, failure);
            }
        }
    }
    Round { marks, changed, failed }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(log: &str, change: u64) -> Watermark {
        Watermark { log_id: log.to_string(), change }
    }

    fn server(own: Watermark, copies: &[(&str, Watermark)]) -> Marks {
        let copies = copies.iter().map(|(origin, mark)| (origin.to_string(), mark.clone())).collect();
        Marks { own, copies, ..Marks::default() }
    }

    fn transfers(plan: &[Transfer]) -> Vec<(&str, &str, &str, u64, bool)> {
        let mut found: Vec<_> = plan
            .iter()
            .map(|transfer| {
                (
                    transfer.origin.as_str(),
                    transfer.source.as_str(),
                    transfer.target.as_str(),
                    transfer.after,
                    transfer.reset,
                )
            })
            .collect();
        found.sort();
        found
    }

    fn origins(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn each_server_gets_what_it_lacks_of_the_others_from_the_others_themselves() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 10), &[("b", mark("lb", 4))])),
            ("b".to_string(), server(mark("lb", 7), &[("a", mark("la", 10))])),
        ]);

        let plan = plan(&marks, &origins(&["a", "b"]), false);

        assert_eq!(transfers(&plan), vec![("b", "b", "a", 4, false)]);
    }

    #[test]
    fn a_removed_servers_copy_comes_from_the_server_whose_copy_goes_furthest() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 1), &[("gone", mark("lg", 50))])),
            ("b".to_string(), server(mark("lb", 1), &[("a", mark("la", 1)), ("gone", mark("lg", 20))])),
            ("c".to_string(), server(mark("lc", 1), &[("a", mark("la", 1)), ("b", mark("lb", 1))])),
        ]);

        let plan = plan(&marks, &origins(&["a", "b", "c", "gone"]), false);

        assert_eq!(
            transfers(&plan),
            vec![
                ("b", "b", "a", 0, false),
                ("c", "c", "a", 0, false),
                ("c", "c", "b", 0, false),
                ("gone", "a", "b", 20, false),
                ("gone", "a", "c", 0, false),
            ]
        );
    }

    #[test]
    fn a_copy_of_another_log_is_made_again_and_one_ahead_of_its_origin_is_reset() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("new", 5), &[])),
            ("b".to_string(), server(mark("lb", 1), &[("a", mark("old", 9))])),
            ("c".to_string(), server(mark("lc", 1), &[("a", mark("new", 8))])),
        ]);

        let plan = plan(&marks, &origins(&["a"]), false);

        assert_eq!(transfers(&plan), vec![("a", "a", "b", 0, false), ("a", "a", "c", 0, true)]);
    }

    #[test]
    fn a_holder_with_another_log_than_the_best_copy_keeps_its_own() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 1), &[("gone", mark("one", 9))])),
            ("b".to_string(), server(mark("lb", 1), &[("gone", mark("two", 3))])),
        ]);

        let plan = plan(&marks, &origins(&["gone"]), false);

        assert!(plan.is_empty());
    }

    fn new_server(own: Watermark, copies: &[(&str, Watermark)], rereads: &[(&str, Watermark)]) -> Marks {
        let rereads = rereads.iter().map(|(origin, mark)| (origin.to_string(), mark.clone())).collect();
        Marks { bots: true, rereads, ..server(own, copies) }
    }

    #[test]
    fn a_copy_read_again_is_read_from_its_origin_or_a_whole_copy_and_what_passes_it_from_the_furthest() {
        let marks = HashMap::from([
            ("a".to_string(), new_server(mark("la", 1), &[("gone", mark("lg", 50))], &[("gone", mark("lg", 0))])),
            ("b".to_string(), new_server(mark("lb", 1), &[("gone", mark("lg", 50))], &[])),
            ("c".to_string(), server(mark("lc", 1), &[("gone", mark("lg", 60))])),
            ("d".to_string(), new_server(mark("ld", 1), &[("a", mark("la", 1))], &[("a", mark("la", 0))])),
        ]);

        let plan = plan(&marks, &origins(&["a", "gone"]), false);

        assert_eq!(
            transfers(&plan),
            vec![
                ("a", "a", "b", 0, false),
                ("a", "a", "c", 0, false),
                ("a", "a", "d", 0, false),
                ("gone", "b", "a", 0, false),
                ("gone", "b", "d", 0, false),
                ("gone", "c", "a", 50, false),
                ("gone", "c", "b", 50, false),
                ("gone", "c", "d", 50, false),
            ]
        );
        assert_eq!(plan.iter().filter(|transfer| transfer.whole).count(), 5, "what passes the whole copy isn't");
        let mut b = marks["b"].clone();
        b.carried(&plan[6], mark("lg", 60));
        assert_eq!((b.copies["gone"].change, b.rereads["gone"].change), (60, 50));
    }

    #[test]
    fn a_copy_that_lacks_what_its_origin_logged_feeds_only_what_follows_and_its_copies_read_it_again() {
        let marks = HashMap::from([
            ("a".to_string(), new_server(mark("la", 1), &[("gone", mark("lg", 50))], &[("gone", mark("lg", 0))])),
            ("c".to_string(), server(mark("lc", 1), &[("gone", mark("lg", 60))])),
            ("d".to_string(), new_server(mark("ld", 1), &[], &[])),
        ]);

        let plan: Vec<Transfer> =
            plan(&marks, &origins(&["gone"]), false).into_iter().filter(|transfer| transfer.origin == "gone").collect();

        assert_eq!(transfers(&plan), vec![("gone", "c", "a", 50, false), ("gone", "c", "d", 0, false)]);
        assert!(plan.iter().all(|transfer| !transfer.whole));
        let mut a = marks["a"].clone();
        a.carried(&plan[0], mark("lg", 60));
        assert_eq!((a.copies["gone"].change, a.rereads["gone"].change), (60, 0));
        let mut d = marks["d"].clone();
        d.carried(&plan[1], mark("lg", 60));
        assert_eq!((d.copies["gone"].change, d.rereads["gone"].change), (60, 0));
    }

    #[test]
    fn a_whole_copy_feeds_what_passes_the_bucket_to_its_readers_then_the_furthest_its_tail_but_not_past_a_gap() {
        let mut reader = new_server(mark("lt", 1), &[("gone", mark("lg", 1180))], &[]);
        reader.bucket.insert("gone".to_string());
        let marks = HashMap::from([
            ("l".to_string(), new_server(mark("ll", 1), &[("gone", mark("lg", 1210))], &[])),
            ("t".to_string(), reader),
            ("u".to_string(), new_server(mark("lu", 1), &[("gone", mark("lg", 20))], &[("gone", mark("lg", 0))])),
            ("v".to_string(), server(mark("lv", 1), &[("gone", mark("lg", 1300))])),
        ]);

        let plan = plan(&marks, &origins(&["gone"]), true);
        let plan: Vec<Transfer> = plan.into_iter().filter(|transfer| transfer.origin == "gone").collect();

        assert_eq!(
            transfers(&plan),
            vec![("gone", "l", "t", 1180, false), ("gone", "v", "l", 1210, false), ("gone", "v", "t", 1210, false)]
        );
        assert_eq!(plan.iter().map(|transfer| transfer.whole).collect::<Vec<_>>(), vec![true, false, false]);
        let mut t = marks["t"].clone();
        t.carried(&plan[0], mark("lg", 1210));
        t.carried(&plan[2], mark("lg", 1300));
        assert_eq!((t.copies["gone"].change, t.whole_to("gone", "lg")), (1300, 1210));
    }

    #[test]
    fn a_copy_vouches_for_what_it_has_whole_and_hands_on_the_rest_as_not_whole() {
        let mut reader = new_server(mark("lt", 1), &[("gone", mark("lg", 1180))], &[]);
        reader.bucket.insert("gone".to_string());
        let marks = HashMap::from([
            ("l".to_string(), new_server(mark("ll", 1), &[("gone", mark("lg", 1210))], &[("gone", mark("lg", 1200))])),
            ("t".to_string(), reader),
        ]);

        let plan = plan(&marks, &origins(&["gone"]), false);
        let plan: Vec<Transfer> = plan.into_iter().filter(|transfer| transfer.origin == "gone").collect();

        assert_eq!(transfers(&plan), vec![("gone", "l", "t", 1180, false), ("gone", "l", "t", 1200, false)]);
        assert_eq!(
            plan.iter().map(|transfer| (transfer.until, transfer.whole)).collect::<Vec<_>>(),
            vec![(1200, true), (1210, false)]
        );
        let mut t = marks["t"].clone();
        t.carried(&plan[0], mark("lg", 1200));
        t.carried(&plan[1], mark("lg", 1210));
        assert_eq!((t.copies["gone"].change, t.whole_to("gone", "lg")), (1210, 1200));
    }

    #[test]
    fn on_a_metered_network_only_what_follows_a_copy_is_carried() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 10), &[])),
            ("b".to_string(), server(mark("lb", 7), &[("a", mark("la", 4))])),
        ]);

        let plan = plan(&marks, &origins(&["a", "b"]), true);

        assert_eq!(transfers(&plan), vec![("a", "a", "b", 4, false)]);
    }

    /// A server whose own log is at `own` when asked, and at `grown` by the time its changes are read.
    #[derive(Clone)]
    struct Busy {
        own: Watermark,
        grown: u64,
    }

    impl Ask for Busy {
        async fn ask(&self, request: Request) -> anyhow::Result<Message> {
            Ok(match request {
                Request::Watermarks => Message::Watermarks {
                    own: self.own.clone(),
                    copies: Vec::new(),
                    bucket: Vec::new(),
                    bots: true,
                    rereads: Vec::new(),
                },
                Request::Changes { after, .. } => Message::Changes {
                    batch: ChangeBatch {
                        log_id: self.own.log_id.clone(),
                        after,
                        up_to: self.grown,
                        more: false,
                        data: String::new(),
                    },
                },
                _ => Message::Ok,
            })
        }
    }

    #[tokio::test]
    async fn a_log_that_grows_during_a_round_leaves_its_copy_whole() {
        let origin = |name: &str| (name.to_string(), Origin { name: name.to_string(), platform: "linux".into() });
        let peers = HashMap::from([
            ("a".to_string(), Busy { own: mark("la", 5), grown: 8 }),
            ("b".to_string(), Busy { own: mark("lb", 3), grown: 3 }),
        ]);

        let round = round(peers, HashMap::from([origin("a"), origin("b")]), false, |_| {}).await;

        assert_eq!(round.marks["b"].copies["a"], mark("la", 8));
        assert!(plan(&round.marks, &origins(&["a", "b"]), false).is_empty());
    }

    #[test]
    fn a_server_that_copies_an_origin_from_its_bucket_is_carried_only_the_others() {
        let mut b = server(mark("lb", 1), &[]);
        b.bucket = HashSet::from(["a".to_string()]);
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 10), &[])),
            ("b".to_string(), b),
            ("c".to_string(), server(mark("lc", 2), &[])),
        ]);

        let plan = plan(&marks, &origins(&["a", "b", "c"]), false);

        assert_eq!(
            transfers(&plan),
            vec![
                ("a", "a", "c", 0, false),
                ("b", "b", "a", 0, false),
                ("b", "b", "c", 0, false),
                ("c", "c", "a", 0, false),
                ("c", "c", "b", 0, false)
            ]
        );
    }

    #[test]
    fn an_origin_nobody_has_or_that_is_up_to_date_is_left_alone() {
        let marks = HashMap::from([
            ("a".to_string(), server(mark("la", 3), &[("b", mark("lb", 2))])),
            ("b".to_string(), server(mark("lb", 2), &[("a", mark("la", 3))])),
        ]);

        assert!(plan(&marks, &origins(&["a", "b", "elsewhere"]), false).is_empty());
    }
}
