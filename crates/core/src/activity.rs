//! What the user and the agents did on the account's servers, for the usage view's Activity tab:
//! the headline numbers, the work over time by where it came from, the clients, the hours of the
//! week, how turns ended, and the features used, all ready to draw. The user's time is counted
//! once however many devices they used at once.

use std::collections::{HashMap, HashSet};

use motile_protocol::activity as features;
use motile_protocol::wire::{
    ActionBucket, ActivityReport, ActorKind, Agent, ClientForm, ClientKind, ClientRecord, HourBucket, TurnBucket,
    TurnOutcome, TurnStarter,
};
use serde::Serialize;

use crate::engaged::Stretch;
use crate::usage::{Window, agent_name};

const WEEKDAYS: [&str; 7] = ["Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays", "Sundays"];
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const HOUR: f64 = 3_600.0;
const DAY: f64 = 86_400.0;
/// The projects the chart names, before the rest go together.
const PROJECTS_SHOWN: usize = 5;

/// What a server said was done: its own, or its copy of a removed server's.
pub struct Done {
    pub server_id: String,
    pub report: ActivityReport,
}

/// What the view names things by.
#[derive(Default)]
pub struct Names {
    /// The projects' names by server and project.
    pub projects: HashMap<(String, String), String>,
    /// The projects' repositories by server and project, which name each alike on every server.
    repositories: HashMap<(String, String), Repository>,
    /// The origins a server has more than one clone of, whose clones are told apart by their folders.
    cloned: HashSet<String>,
    pub servers: HashMap<String, String>,
    /// The account's devices' names and platforms by key.
    pub devices: HashMap<String, (String, String)>,
    /// This client's own device key.
    pub this_device: String,
}

struct Repository {
    origin: Option<String>,
    folder: String,
    no_project: bool,
}

impl Names {
    pub fn add_projects(&mut self, server_id: &str, projects: &[motile_protocol::wire::Project]) {
        let mut folders: HashMap<(&String, &String), usize> = HashMap::new();
        for project in projects {
            let Some(origin) = project.origin.as_ref() else { continue };
            *folders.entry((origin, &project.name)).or_default() += 1;
        }
        let mut origins: HashSet<&String> = HashSet::new();
        for project in projects {
            let key = (server_id.to_string(), project.id.clone());
            let origin = project.origin.as_ref().filter(|origin| folders[&(*origin, &project.name)] == 1);
            let repository =
                Repository { origin: origin.cloned(), folder: project.name.clone(), no_project: project.no_project };
            self.repositories.insert(key.clone(), repository);
            self.projects.insert(key, project.name.clone());
            if let Some(origin) = project.origin.as_ref().filter(|origin| !origins.insert(origin)) {
                self.cloned.insert(origin.clone());
            }
        }
    }

    /// Names the project alike on every server that has it: by its repository's origin, and its
    /// folder's name too where any server has more than one clone of it. Clones one server can't
    /// tell apart by their folders stay its own.
    fn project_key(&self, server_id: &str, project_id: &str) -> String {
        let key = (server_id.to_string(), project_id.to_string());
        match self.repositories.get(&key) {
            Some(Repository { no_project: true, .. }) => "no-project".into(),
            Some(Repository { origin: Some(origin), folder, .. }) if self.cloned.contains(origin) => {
                format!("{origin}#{folder}")
            }
            Some(Repository { origin: Some(origin), .. }) => origin.clone(),
            _ => format!("{server_id}/{project_id}"),
        }
    }

    fn project_name(&self, server_id: &str, project_id: &str) -> String {
        let key = (server_id.to_string(), project_id.to_string());
        self.projects.get(&key).cloned().unwrap_or_else(|| crate::usage::removed_name(project_id).into())
    }
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct View {
    /// Nothing was done in the time asked about.
    pub empty: bool,
    /// Only the period's shape, with nothing in it, while the servers are asked.
    pub loading: bool,
    pub starts: Vec<f64>,
    pub tiles: Vec<Tile>,
    /// Each with a point for each of `starts`: the user's messages by the kind of client they came
    /// from, then the turns of the agents and of the subagents, the agents that agents started.
    pub sources: Vec<Source>,
    /// The same work by project, for each measure.
    pub project_sources: ProjectSources,
    /// All the work in each measure, with no shares, where the user's time at once on several
    /// devices counts once, as its tile does.
    pub totals: Totals,
    /// Where the chart of the user's time, and of the agents', draws its lines, from 0.
    pub engaged_ticks: Vec<f64>,
    pub second_ticks: Vec<f64>,
    /// What each of those lines says: "1h 30m".
    pub engaged_tick_labels: Vec<String>,
    pub second_tick_labels: Vec<String>,
    pub clients: Vec<ClientRow>,
    pub heatmap: Heatmap,
    /// When the user is in the clients the most, as a sentence.
    pub busiest_time: Option<String>,
    /// When the user sends the most messages, as a sentence.
    pub busiest_messages: Option<String>,
    pub outcomes: Vec<Line>,
    pub agents: Vec<Line>,
    pub models: Vec<Line>,
    pub projects: Vec<Line>,
    pub facts: Vec<Fact>,
    /// The features the user used, by group.
    pub features: Vec<FeatureGroup>,
    /// The motile tools the agents called.
    pub agent_features: Vec<FeatureLine>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Tile {
    pub label: String,
    pub value: String,
    pub detail: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Source {
    pub id: String,
    pub label: String,
    /// One of the clients' symbols, by its name in `Symbol.swift`; empty for a project.
    pub symbol: &'static str,
    /// Which of the six chart colours, from 1, always the same for a kind of device; 0 is the muted
    /// colour of clients that didn't say which they are and of the projects put together, 7 the
    /// agents' colour and 8 its tint.
    pub color: u8,
    pub messages: u32,
    pub turns: u32,
    pub seconds: f64,
    pub message_points: Vec<u32>,
    pub turn_points: Vec<u32>,
    pub second_points: Vec<f64>,
    /// The user's time on its devices.
    pub engaged_seconds: f64,
    pub engaged_points: Vec<f64>,
    pub message_legend: Legend,
    pub turn_legend: Legend,
    pub second_legend: Legend,
    pub engaged_legend: Legend,
}

/// The chart's sources by project in each measure: the biggest five with the rest put together
/// as "Other", which also holds the user's time on no project, or all of them when they are six.
#[derive(Serialize, Debug, Default, PartialEq)]
pub struct ProjectSources {
    pub messages: Vec<Source>,
    pub turns: Vec<Source>,
    pub engaged: Vec<Source>,
    pub time: Vec<Source>,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Totals {
    pub messages: Legend,
    pub turns: Legend,
    pub engaged: Legend,
    pub time: Legend,
}

/// What the chart's legend says of a source in one measure.
#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Legend {
    /// "3h 24m (5%)": its total and its share of all the sources', in whole percentages that add
    /// up to 100.
    pub total: String,
    /// Each point's, with its share of that point.
    pub points: Vec<String>,
    /// Every shape these take, their digits as zeros: the client holds the room of the widest, so
    /// the legend never moves as the pointer does.
    pub shapes: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct ClientRow {
    pub device: String,
    pub name: String,
    /// The client and where it runs: "Mac app · macOS".
    pub client: String,
    /// Its version and how it reaches the servers.
    pub detail: String,
    pub symbol: &'static str,
    pub color: u8,
    pub messages: u32,
    pub turns: u32,
    pub engaged_seconds: f64,
    /// The user's time on it with its share, and its messages: "2h 10m (57%) · 31 messages".
    pub summary: String,
    /// Its part of the user's time on the clients listed, or of their messages before that was
    /// counted, from 0 to 1.
    pub share: f64,
    pub last_seen: Option<f64>,
    /// This device, or connected to a server now.
    pub active: bool,
    pub this_device: bool,
    /// The device is no longer the account's.
    pub removed: bool,
}

/// When the work was done: the hours of the last day in a row, the hours of the last week a row a
/// day, or the last weeks a row a weekday, each day four hours a column for up to thirty days and
/// a column a week for longer.
#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Heatmap {
    /// The rows' names, or none for a single row.
    pub rows: Vec<String>,
    pub columns: usize,
    /// The names under the columns, each from its column on.
    pub axis: Vec<AxisLabel>,
    /// Row by row; one yet to come is `None`.
    pub cells: Vec<Option<HeatCell>>,
    /// The cell of now, which the clients start on.
    pub latest: usize,
    /// What a cell is: "an hour", "four hours" or "a day".
    pub unit: String,
    /// Every shape each part of the cells' `said` takes, their digits as zeros: the client holds
    /// each part in the room of its widest, so the caption never moves.
    pub said_shapes: Vec<Vec<String>>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct AxisLabel {
    pub column: usize,
    pub label: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct HeatCell {
    /// When it is: "Wed, Nov 11, 17:00–18:00", "Wed, Nov 11, 16:00–20:00" or "Wed, Nov 11".
    pub label: String,
    pub messages: u32,
    pub turns: u32,
    pub engaged_seconds: f64,
    /// The user's time in it, or empty: "42m".
    pub time: String,
    /// The user's time in it next to the slice they spent the most time in, from 0, nothing, to 4.
    pub time_level: u8,
    /// Its messages next to the slice with the most, from 0 to 4.
    pub message_level: u8,
    /// What it says when chosen, part by part: when it is, the user's time in it once any cell
    /// has some, its messages and its turns.
    pub said: Vec<String>,
}

/// Where the heatmap's slices lie in time: slices of `slice_secs` from `since`, of which the first
/// `filled` have come. For a calendar, `rows` are the weekdays and `columns` the weeks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub since: f64,
    calendar: bool,
    slice_secs: f64,
    rows: usize,
    columns: usize,
    parts: usize,
    filled: usize,
    utc_offset_secs: i32,
}

impl Grid {
    /// The last day by the hour for a window of hours, the last week's days by the hour, and whole
    /// weeks from Monday for longer, their days by four hours up to thirty days and whole beyond.
    pub fn of(window: &Window, now: f64) -> Self {
        let offset = f64::from(window.utc_offset_secs);
        let days = ((window.until - window.since) / DAY).round() as usize;
        let (calendar, since, rows, columns, parts) = if window.bucket_secs < 86_400 {
            (false, window.since, 1, ((window.until - window.since) / HOUR).round() as usize, 1)
        } else if days <= 7 {
            (false, window.since, days, 24, 1)
        } else {
            let today = ((now + offset) / DAY).floor();
            // The first of January 1970 was a Thursday.
            let monday = today - (today + 3.0).rem_euclid(7.0);
            let weeks = days.div_ceil(7);
            let parts = if days <= 30 { 6 } else { 1 };
            (true, (monday - 7.0 * (weeks - 1) as f64) * DAY - offset, 7, weeks, parts)
        };
        let slice_secs = if calendar { DAY / parts as f64 } else { HOUR };
        let filled = (((now - since) / slice_secs).floor() as usize + 1).min(rows * columns * parts);
        Self { since, calendar, slice_secs, rows, columns, parts, filled, utc_offset_secs: window.utc_offset_secs }
    }

    /// Where the `slice`th slice from `since` is drawn: down a week's days, then on to the next.
    fn position(&self, slice: usize) -> usize {
        if !self.calendar {
            return slice;
        }
        let (day, part) = (slice / self.parts, slice % self.parts);
        (day % self.rows) * self.width() + day / self.rows * self.parts + part
    }

    /// The columns drawn: a calendar's end where its last cell is, not where its last week ends.
    fn width(&self) -> usize {
        let full = self.columns * self.parts;
        let Some(last) = self.filled.checked_sub(1).filter(|_| self.calendar) else { return full };
        let (day, part) = (last / self.parts, last % self.parts);
        let week = day / self.rows * self.parts;
        if day % self.rows > 0 { week + self.parts } else { week + part + 1 }
    }

    fn start(&self, slice: usize) -> f64 {
        self.since + slice as f64 * self.slice_secs
    }

    /// From 0, Monday's first hour, to 167.
    fn hour_of_week(&self, at: f64) -> usize {
        let hour = ((at + f64::from(self.utc_offset_secs)) / HOUR).floor() as i64;
        // The first of January 1970 was a Thursday.
        ((hour.div_euclid(24) + 3).rem_euclid(7) * 24 + hour.rem_euclid(24)) as usize
    }

    fn local(&self, at: f64) -> Option<chrono::DateTime<chrono::FixedOffset>> {
        let offset = chrono::FixedOffset::east_opt(self.utc_offset_secs)?;
        Some(chrono::DateTime::from_timestamp(at as i64, 0)?.with_timezone(&offset))
    }

    fn format(&self, at: f64, format: &str) -> String {
        self.local(at).map(|at| at.format(format).to_string()).unwrap_or_default()
    }

    fn hour(&self, at: f64) -> u8 {
        self.format(at, "%-H").parse().unwrap_or(0)
    }

    fn rows(&self) -> Vec<String> {
        match (self.calendar, self.rows) {
            (true, _) => DAYS.iter().map(|day| day.to_string()).collect(),
            (false, 1) => Vec::new(),
            (false, rows) => (0..rows).map(|row| self.format(self.start(row * 24), "%a %-d")).collect(),
        }
    }

    /// Every sixth hour, but where it would run past the last column, or each week's Monday,
    /// every other one when there are many.
    fn axis(&self) -> Vec<AxisLabel> {
        let label = |column: usize, label: String| AxisLabel { column, label };
        if !self.calendar {
            return (0..self.columns.saturating_sub(3))
                .filter_map(|column| {
                    let hour = self.hour(self.start(column));
                    hour.is_multiple_of(6).then(|| label(column, hour_label(hour)))
                })
                .collect();
        }
        let step = if self.columns > 6 { 2 } else { 1 };
        (0..self.columns)
            .step_by(step)
            .map(|column| label(column * self.parts, self.format(self.start(column * 7 * self.parts), "%b %-d")))
            .collect()
    }

    /// "Wed, Nov 11, 17:00–18:00", "Wed, Nov 11, 16:00–20:00" or "Wed, Nov 11".
    fn label(&self, slice: usize) -> String {
        let start = self.start(slice);
        if self.slice_secs >= DAY {
            return self.format(start, "%a, %b %-d");
        }
        let hours = (self.slice_secs / HOUR) as u8;
        format!("{}, {}", self.format(start, "%a, %b %-d"), hour_range(self.hour(start), hours))
    }
}

/// An agent, a model, a project or an outcome of turns and its part of them.
#[derive(Serialize, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub agent: Option<Agent>,
    /// The server a project's line is on, by id.
    pub server_id: Option<String>,
    /// The server's name, shown when the projects are on more than one.
    pub server: Option<String>,
    pub turns: u32,
    /// How long they worked, on average.
    pub detail: String,
    pub share: f64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub detail: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct FeatureGroup {
    pub name: String,
    pub count: u32,
    pub features: Vec<FeatureLine>,
    /// Which of two columns side by side it goes in, 0 or 1: the shorter one when it comes.
    pub column: u8,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct FeatureLine {
    pub id: String,
    pub label: String,
    pub count: u32,
    /// Its count next to the most used of its list, from 0 to 1.
    pub share: f64,
    /// How it was used, when it was used in more than one way.
    pub detail: String,
}

/// What a line of turns is named by, from its server and its turns: a name, an agent and a server.
type LineKey<'a> = dyn Fn(&str, &TurnBucket) -> (String, Option<Agent>, Option<String>) + 'a;
/// How a feature was used, each way with how many times.
type Variants = Vec<(String, u32)>;

#[derive(Default)]
struct Sums {
    turns: u32,
    seconds: f64,
}

impl Sums {
    fn add(&mut self, bucket: &TurnBucket) {
        self.turns += bucket.turns;
        self.seconds += bucket.seconds;
    }
}

/// Where a message came from or whose turn it was, as the chart groups them.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum From {
    Client(ClientKind, ClientForm, String),
    UnknownClient,
    Agents,
    Subagents,
}

impl From {
    fn of_device(device: Option<&str>, clients: &HashMap<String, ClientRecord>) -> Self {
        match device.and_then(|device| clients.get(device)) {
            Some(record) => From::Client(record.client.kind, record.client.form, system_of(record)),
            None => From::UnknownClient,
        }
    }

    fn of_turn(bucket: &TurnBucket) -> Self {
        if bucket.agent_thread { From::Subagents } else { From::Agents }
    }

    fn id(&self) -> String {
        match self {
            From::Client(kind, form, system) => format!("{kind:?}-{form:?}-{system}").to_lowercase(),
            From::UnknownClient => "unknown".into(),
            From::Agents => "agents".into(),
            From::Subagents => "subagents".into(),
        }
    }

    fn label(&self) -> String {
        match self {
            From::Client(kind, form, system) => device_label(*kind, *form, system).to_string(),
            From::UnknownClient => "Unknown client".into(),
            From::Agents => "Agents".into(),
            From::Subagents => "Subagents".into(),
        }
    }

    fn symbol(&self) -> &'static str {
        match self {
            From::Client(_, form, system) => form_symbol(*form, system),
            From::UnknownClient => "monitorSmartphone",
            From::Agents => "bot",
            From::Subagents => "bot",
        }
    }

    /// The chart colour, the same in every period: desktops blue, or pink off a Mac, phones green,
    /// tablets sky; the agents in the agents' colour, as the sidebar counts them, and the subagents
    /// in its tint.
    fn color(&self) -> u8 {
        match self {
            From::Client(ClientKind::Mac, _, _) => 1,
            From::Client(_, ClientForm::Phone, _) => 2,
            From::Client(_, ClientForm::Tablet, _) => 5,
            From::Client(ClientKind::Gpui, _, system) if system == "macos" => 1,
            From::Client(ClientKind::Other, _, _) | From::UnknownClient => 0,
            From::Client(..) => 6,
            From::Agents => 7,
            From::Subagents => 8,
        }
    }

    fn rank(&self) -> u8 {
        match self {
            From::Client(..) => 0,
            From::UnknownClient => 1,
            From::Agents => 2,
            From::Subagents => 3,
        }
    }
}

fn system_of(record: &ClientRecord) -> String {
    record.client.system.clone()
}

fn device_label(kind: ClientKind, form: ClientForm, system: &str) -> &'static str {
    match (kind, form, system) {
        (ClientKind::Mac, _, _) => "Mac",
        (ClientKind::Ios, ClientForm::Tablet, _) => "iPad",
        (ClientKind::Ios, _, _) => "iPhone",
        (ClientKind::Android, ClientForm::Tablet, _) => "Android tablet",
        (ClientKind::Android, _, _) => "Android phone",
        (ClientKind::Gpui, _, "windows") => "Windows",
        (ClientKind::Gpui, _, "macos") => "Mac (GPUI)",
        (ClientKind::Gpui, _, _) => "Linux",
        (ClientKind::Other, _, _) => "Other clients",
    }
}

fn client_label(kind: ClientKind) -> &'static str {
    match kind {
        ClientKind::Mac => "Mac app",
        ClientKind::Ios => "iOS app",
        ClientKind::Android => "Android app",
        ClientKind::Gpui => "GPUI app",
        ClientKind::Other => "Client",
    }
}

fn system_label(system: &str) -> &str {
    match system {
        "macos" => "macOS",
        "ios" => "iOS",
        "ipados" => "iPadOS",
        "android" => "Android",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
}

fn form_symbol(form: ClientForm, system: &str) -> &'static str {
    match (form, system) {
        (ClientForm::Phone, _) => "smartphone",
        (ClientForm::Tablet, _) => "tablet",
        (_, "macos") => "laptop",
        _ => "monitor",
    }
}

/// A stretch of the user's time, on a project of a server or on none (both empty).
#[derive(Clone)]
struct Span {
    device: String,
    server_id: String,
    project_id: String,
    start: f64,
    end: f64,
}

/// What was done in `window`, and in `grid` for its heatmap, which the servers were asked from
/// whichever starts first. `local` is this client's own time that its servers may not have yet,
/// and time on no project only counts with `every_server`.
pub fn view(done: &[Done], window: Window, grid: Grid, names: &Names, local: &[Stretch], every_server: bool) -> View {
    let asked = window.since.min(grid.since);
    let starts = window.starts();
    let point = |start: f64| {
        let index = ((start - window.since) / f64::from(window.bucket_secs)).round();
        (index >= 0.0 && (index as usize) < starts.len()).then_some(index as usize)
    };
    let mut clients: HashMap<String, ClientRecord> = HashMap::new();
    for record in done.iter().flat_map(|done| &done.report.clients) {
        let known = clients.get(&record.device);
        let connected = record.connected || known.is_some_and(|known| known.connected);
        if known.is_none_or(|known| known.seen_at < record.seen_at) {
            clients.insert(record.device.clone(), record.clone());
        }
        if let Some(kept) = clients.get_mut(&record.device) {
            kept.connected = connected;
        }
    }

    let turns: Vec<(&str, &TurnBucket)> = done
        .iter()
        .flat_map(|done| done.report.turns.iter().map(move |bucket| (done.server_id.as_str(), bucket)))
        .filter(|(_, bucket)| bucket.start >= window.since)
        .collect();
    let actions: Vec<&ActionBucket> =
        done.iter().flat_map(|done| &done.report.actions).filter(|bucket| bucket.start >= window.since).collect();
    let messages: Vec<(&str, &ActionBucket)> = done
        .iter()
        .flat_map(|done| done.report.actions.iter().map(move |bucket| (done.server_id.as_str(), bucket)))
        .filter(|(_, bucket)| bucket.start >= window.since)
        .filter(|(_, bucket)| bucket.actor == ActorKind::User && bucket.feature == features::MESSAGE)
        .collect();
    let message_count: u32 = messages.iter().map(|(_, bucket)| bucket.count).sum();
    let turn_count: u32 = turns.iter().map(|(_, bucket)| bucket.turns).sum();
    let asked_spans = spans(done, asked, window.until, names, local, every_server);
    let spans: Vec<Span> = asked_spans
        .iter()
        .filter(|span| span.end > window.since)
        .map(|span| Span { start: span.start.max(window.since), ..span.clone() })
        .collect();
    if message_count == 0 && turn_count == 0 && actions.is_empty() && spans.is_empty() {
        return View { empty: true, starts, ..View::default() };
    }

    let mut sources: Vec<(From, Source)> = Vec::new();
    for (_, bucket) in &messages {
        let index = source_of(&mut sources, From::of_device(bucket.device.as_deref(), &clients), starts.len());
        let entry = &mut sources[index].1;
        entry.messages += bucket.count;
        if let Some(point) = point(bucket.start) {
            entry.message_points[point] += bucket.count;
        }
    }
    for (_, bucket) in &turns {
        let index = source_of(&mut sources, From::of_turn(bucket), starts.len());
        let entry = &mut sources[index].1;
        entry.turns += bucket.turns;
        entry.seconds += bucket.seconds;
        if let Some(point) = point(bucket.start) {
            entry.turn_points[point] += bucket.turns;
            entry.second_points[point] += bucket.seconds;
        }
    }
    for span in &spans {
        let index = source_of(&mut sources, From::of_device(Some(&span.device), &clients), starts.len());
        let entry = &mut sources[index].1;
        entry.engaged_seconds += span.end - span.start;
        split(span.start, span.end, window.since, f64::from(window.bucket_secs), |point, seconds| {
            if let Some(point) = usize::try_from(point).ok().and_then(|point| entry.engaged_points.get_mut(point)) {
                *point += seconds;
            }
        });
    }
    let highest = |points: fn(&Source) -> &[f64]| {
        (0..starts.len())
            .map(|index| sources.iter().map(|(_, source)| points(source)[index]).sum::<f64>())
            .fold(0.0, f64::max)
    };
    let engaged_ticks = duration_ticks(highest(|source| &source.engaged_points));
    let second_ticks = duration_ticks(highest(|source| &source.second_points));
    sources.sort_by(|(a, x), (b, y)| {
        a.rank().cmp(&b.rank()).then((y.messages + y.turns).cmp(&(x.messages + x.turns))).then(x.label.cmp(&y.label))
    });
    let mut sources: Vec<Source> = sources.into_iter().map(|(_, source)| source).collect();
    write_all_legends(&mut sources);
    let project_sources = project_sources(&messages, &turns, &spans, names, &window, point, starts.len());

    let seconds: f64 = turns.iter().map(|(_, bucket)| bucket.seconds).sum();
    let waited: f64 = turns.iter().map(|(_, bucket)| bucket.waited_secs).sum();
    let asks: u32 = turns.iter().map(|(_, bucket)| bucket.asks).sum();
    let together_asked = together(&asked_spans);
    let together = together(&spans);
    let yours: f64 = together.iter().map(|(start, end)| end - start).sum();
    let totals = totals(&sources, &together, yours, &window, starts.len());
    let threads: u32 = actions.iter().filter(|bucket| bucket.feature == "thread.new").map(|bucket| bucket.count).sum();
    let measured_since = done
        .iter()
        .filter_map(|done| done.report.engaged_since)
        .chain(local.iter().map(|stretch| stretch.started_at))
        .min_by(f64::total_cmp);
    let tiles = vec![
        your_time(yours, measured_since, &turns, &window),
        Tile {
            label: "Agent time".into(),
            value: duration(seconds),
            detail: match turn_count {
                0 => "No turns".into(),
                count => {
                    format!("{} · {} on average", plural(count, "turn", "turns"), duration(seconds / f64::from(count)))
                }
            },
        },
        Tile {
            label: "Waiting on you".into(),
            value: duration(waited),
            detail: plural(asks, "approval or question", "approvals and questions"),
        },
        Tile {
            label: "Messages".into(),
            value: number(message_count),
            detail: plural(threads, "thread started", "threads started"),
        },
    ];

    let client_rows = client_rows(&messages, &turns, &spans, &clients, names);
    let hours: Vec<&HourBucket> = done.iter().flat_map(|done| &done.report.hours).collect();
    let (heatmap, busiest_time, busiest_messages) = heatmap(&hours, &together_asked, &grid);

    let lines = |key: &LineKey<'_>| {
        let mut found: Vec<(String, Option<Agent>, Option<String>, Sums)> = Vec::new();
        for (server_id, bucket) in &turns {
            let (name, agent, server) = key(server_id, bucket);
            let index = found.iter().position(|(known, known_agent, known_server, _)| {
                *known == name && *known_agent == agent && *known_server == server
            });
            let index = index.unwrap_or_else(|| {
                found.push((name, agent, server, Sums::default()));
                found.len() - 1
            });
            found[index].3.add(bucket);
        }
        let mut lines: Vec<Line> = found
            .into_iter()
            .map(|(name, agent, server, sums)| Line {
                name,
                agent,
                server_id: None,
                server,
                turns: sums.turns,
                detail: format!("{} on average", duration(sums.seconds / f64::from(sums.turns.max(1)))),
                share: f64::from(sums.turns) / f64::from(turn_count.max(1)),
            })
            .collect();
        lines.sort_by(|a, b| b.turns.cmp(&a.turns).then(a.name.cmp(&b.name)));
        lines
    };
    let outcomes = lines(&|_, bucket| (outcome_label(bucket.outcome).into(), None, None));
    let agents = lines(&|_, bucket| (agent_name(bucket.agent).into(), Some(bucket.agent), None));
    let models = lines(&|_, bucket| {
        let model = if bucket.model.is_empty() { "Default model" } else { &bucket.model };
        (model.to_string(), Some(bucket.agent), None)
    });
    let projects = projects(&turns, &spans, names, turn_count);

    View {
        empty: false,
        loading: false,
        starts,
        tiles,
        sources,
        project_sources,
        totals,
        engaged_tick_labels: engaged_ticks.iter().map(|&tick| duration(tick)).collect(),
        second_tick_labels: second_ticks.iter().map(|&tick| duration(tick)).collect(),
        engaged_ticks,
        second_ticks,
        clients: client_rows,
        heatmap,
        busiest_time,
        busiest_messages,
        outcomes,
        agents,
        models,
        projects,
        facts: facts(&turns, &messages, turn_count),
        features: feature_groups(&actions),
        agent_features: feature_lines(actions.iter().copied().filter(|bucket| bucket.actor == ActorKind::Agent)),
    }
}

/// The period's tiles, chart and heatmap with nothing in them yet, for while the servers are asked.
pub fn loading(window: &Window, grid: &Grid) -> View {
    let tile = |label: &str| Tile { label: label.into(), value: String::new(), detail: String::new() };
    View {
        loading: true,
        starts: window.starts(),
        tiles: ["Your time", "Agent time", "Waiting on you", "Messages"].into_iter().map(tile).collect(),
        heatmap: heatmap(&[], &[], grid).0,
        ..View::default()
    }
}

/// The user's stretches in `window` that the servers reported and this client has that they may
/// not yet, each once.
/// The stretches from `since`, where the servers' are counted from, to `until`.
fn spans(done: &[Done], since: f64, until: f64, names: &Names, local: &[Stretch], every_server: bool) -> Vec<Span> {
    let mut spans = Vec::new();
    for done in done {
        for group in done.report.engaged.iter().filter(|group| every_server || !group.project_id.is_empty()) {
            spans.extend(group.spans.iter().map(|[start, end]| Span {
                device: group.device.clone(),
                server_id: done.server_id.clone(),
                project_id: group.project_id.clone(),
                start: since + f64::from(*start),
                end: since + f64::from(*end),
            }));
        }
    }
    for stretch in local {
        let (start, end) = (stretch.started_at.max(since), stretch.ended_at.min(until));
        let reported = spans.iter().any(|span| span.device == names.this_device && (span.start - start).abs() < 1.0);
        if end <= start || reported {
            continue;
        }
        spans.push(Span {
            device: names.this_device.clone(),
            server_id: stretch.place.server_id.clone(),
            project_id: stretch.place.project_id.clone(),
            start,
            end,
        });
    }
    spans
}

/// The time covered by any of the spans, as stretches that don't overlap: two devices at once
/// count once.
fn together(spans: &[Span]) -> Vec<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = spans.iter().map(|span| (span.start, span.end)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in all {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Hands `add` the part of `start..end` in each slot of `size` seconds from `origin`, by the
/// slot's number.
fn split(start: f64, end: f64, origin: f64, size: f64, mut add: impl FnMut(i64, f64)) {
    let mut at = start;
    while at < end {
        let slot = ((at - origin) / size).floor();
        let next = (origin + (slot + 1.0) * size).min(end);
        if next <= at {
            break;
        }
        add(slot as i64, next - at);
        at = next;
    }
}

/// The user's time next to the agents', which is only compared over the time it was counted.
fn your_time(yours: f64, measured_since: Option<f64>, turns: &[(&str, &TurnBucket)], window: &Window) -> Tile {
    let label = "Your time".to_string();
    let Some(since) = measured_since else {
        return Tile { label, value: "0m".into(), detail: "Counted from now on".into() };
    };
    let size = f64::from(window.bucket_secs);
    let agents: f64 =
        turns.iter().filter(|(_, bucket)| bucket.start + size > since).map(|(_, bucket)| bucket.seconds).sum();
    let mut parts = Vec::new();
    if since > window.since {
        parts.push(format!("Since {}", day(since, window.utc_offset_secs)));
    }
    if yours >= 60.0 && agents > 0.0 {
        let times = agents / yours;
        parts.push(match times {
            10.0.. => format!("Agents: {times:.0}×"),
            0.95.. => format!("Agents: {}×", format!("{times:.1}").trim_end_matches(".0")),
            0.01.. => format!("Agents: {}%", (times * 100.0).round()),
            _ => "Agents: under 1%".to_string(),
        });
    }
    Tile { label, value: if yours < 60.0 { "0m".into() } else { duration(yours) }, detail: parts.join(" · ") }
}

/// Lines for a chart of durations up to `highest` seconds, at most four steps of a length people
/// count time in.
fn duration_ticks(highest: f64) -> Vec<f64> {
    const STEPS: [f64; 22] = [
        1.0,
        2.0,
        5.0,
        10.0,
        15.0,
        30.0,
        60.0,
        120.0,
        300.0,
        600.0,
        900.0,
        1_800.0,
        3_600.0,
        7_200.0,
        10_800.0,
        21_600.0,
        43_200.0,
        86_400.0,
        172_800.0,
        432_000.0,
        864_000.0,
        1_728_000.0,
    ];
    let highest = highest.max(1.0);
    let step = STEPS
        .into_iter()
        .find(|step| highest / step <= 4.0)
        .unwrap_or_else(|| (highest / 4.0 / 86_400.0).ceil() * 86_400.0);
    let steps = (highest / step).ceil() as usize;
    (0..=steps).map(|index| index as f64 * step).collect()
}

/// "Nov 12" on the clock `utc_offset_secs` ahead of UTC.
fn day(at: f64, utc_offset_secs: i32) -> String {
    let offset = chrono::FixedOffset::east_opt(utc_offset_secs).unwrap_or(chrono::FixedOffset::east_opt(0).unwrap());
    chrono::DateTime::from_timestamp(at as i64, 0)
        .map(|at| at.with_timezone(&offset).format("%b %-d").to_string())
        .unwrap_or_default()
}

/// A project on every server that has it.
struct ProjectTotal {
    key: String,
    name: String,
    servers: Vec<String>,
    sums: Sums,
    yours: f64,
}

/// The projects, each with the user's time on it and how long the agents worked on it, the same
/// project on several servers once.
fn projects(turns: &[(&str, &TurnBucket)], spans: &[Span], names: &Names, turn_count: u32) -> Vec<Line> {
    fn entry<'a>(
        found: &'a mut Vec<ProjectTotal>,
        names: &Names,
        server_id: &str,
        project_id: &str,
    ) -> &'a mut ProjectTotal {
        let key = names.project_key(server_id, project_id);
        let index = found.iter().position(|known| known.key == key).unwrap_or_else(|| {
            let name = names.project_name(server_id, project_id);
            found.push(ProjectTotal { key, name, servers: Vec::new(), sums: Sums::default(), yours: 0.0 });
            found.len() - 1
        });
        let total = &mut found[index];
        if !total.servers.iter().any(|known| known == server_id) {
            total.servers.push(server_id.to_string());
        }
        total
    }
    let mut found = Vec::new();
    for (server_id, bucket) in turns {
        entry(&mut found, names, server_id, &bucket.project_id).sums.add(bucket);
    }
    for span in spans.iter().filter(|span| !span.project_id.is_empty()) {
        entry(&mut found, names, &span.server_id, &span.project_id).yours += span.end - span.start;
    }
    let several_servers = found.iter().flat_map(|total| &total.servers).any(|server| *server != found[0].servers[0]);
    let mut lines: Vec<(f64, Line)> = found
        .into_iter()
        .map(|ProjectTotal { name, servers, sums, yours, .. }| {
            let server_id = servers[0].clone();
            let server = (several_servers && servers.len() == 1)
                .then(|| names.servers.get(&server_id).cloned().unwrap_or_else(|| "Unknown server".into()));
            let mut detail = Vec::new();
            if yours >= 60.0 {
                detail.push(format!("You {}", duration(yours)));
            }
            if sums.turns > 0 {
                detail.push(format!("Agents {}", duration(sums.seconds)));
            }
            let line = Line {
                name,
                agent: None,
                server_id: Some(server_id),
                server,
                turns: sums.turns,
                detail: detail.join(" · "),
                share: f64::from(sums.turns) / f64::from(turn_count.max(1)),
            };
            (yours, line)
        })
        .filter(|(yours, line)| line.turns > 0 || *yours >= 60.0)
        .collect();
    lines.sort_by(|(x, a), (y, b)| b.turns.cmp(&a.turns).then(y.total_cmp(x)).then(a.name.cmp(&b.name)));
    lines.into_iter().map(|(_, line)| line).collect()
}

/// The index of the source `from` among `sources`, which it joins with `points` empty points if new.
fn source_of(sources: &mut Vec<(From, Source)>, from: From, points: usize) -> usize {
    if let Some(index) = sources.iter().position(|(known, _)| *known == from) {
        return index;
    }
    let source = blank_source(from.id(), from.label(), from.symbol(), from.color(), points);
    sources.push((from, source));
    sources.len() - 1
}

fn blank_source(id: String, label: String, symbol: &'static str, color: u8, points: usize) -> Source {
    Source {
        id,
        label,
        symbol,
        color,
        messages: 0,
        turns: 0,
        seconds: 0.0,
        message_points: vec![0; points],
        turn_points: vec![0; points],
        second_points: vec![0.0; points],
        engaged_seconds: 0.0,
        engaged_points: vec![0.0; points],
        message_legend: Legend::default(),
        turn_legend: Legend::default(),
        second_legend: Legend::default(),
        engaged_legend: Legend::default(),
    }
}

/// The work by project, with what was on no project under the empty id.
fn project_sources(
    messages: &[(&str, &ActionBucket)],
    turns: &[(&str, &TurnBucket)],
    spans: &[Span],
    names: &Names,
    window: &Window,
    point: impl Fn(f64) -> Option<usize>,
    points: usize,
) -> ProjectSources {
    let mut found: Vec<Source> = Vec::new();
    for (server_id, bucket) in messages {
        let entry = project_entry(&mut found, names, server_id, &bucket.project_id, points);
        entry.messages += bucket.count;
        if let Some(point) = point(bucket.start) {
            entry.message_points[point] += bucket.count;
        }
    }
    for (server_id, bucket) in turns {
        let entry = project_entry(&mut found, names, server_id, &bucket.project_id, points);
        entry.turns += bucket.turns;
        entry.seconds += bucket.seconds;
        if let Some(point) = point(bucket.start) {
            entry.turn_points[point] += bucket.turns;
            entry.second_points[point] += bucket.seconds;
        }
    }
    for span in spans {
        let entry = project_entry(&mut found, names, &span.server_id, &span.project_id, points);
        entry.engaged_seconds += span.end - span.start;
        split(span.start, span.end, window.since, f64::from(window.bucket_secs), |point, seconds| {
            if let Some(point) = usize::try_from(point).ok().and_then(|point| entry.engaged_points.get_mut(point)) {
                *point += seconds;
            }
        });
    }
    let measures: [fn(&Source) -> f64; 4] = [
        |source| f64::from(source.messages),
        |source| f64::from(source.turns),
        |source| source.engaged_seconds,
        |source| source.seconds,
    ];
    let colors = project_colors(&found, &measures);
    let [messages, turns, engaged, time] = measures.map(|total| biggest(&found, total, &colors, points));
    ProjectSources { messages, turns, engaged, time }
}

/// The chart colours of the six projects with the biggest part of the work in all the measures
/// together, so that each keeps its colour from one measure to the next.
fn project_colors(found: &[Source], measures: &[fn(&Source) -> f64]) -> HashMap<String, u8> {
    let whole: Vec<f64> = measures.iter().map(|total| found.iter().map(total).sum::<f64>().max(1.0)).collect();
    let part = |source: &Source| measures.iter().zip(&whole).map(|(total, whole)| total(source) / whole).sum::<f64>();
    let mut named: Vec<&Source> = found.iter().filter(|source| !source.id.is_empty()).collect();
    named.sort_by(|a, b| part(b).total_cmp(&part(a)).then(a.label.cmp(&b.label)));
    named
        .iter()
        .take(PROJECTS_SHOWN + 1)
        .enumerate()
        .map(|(index, source)| (source.id.clone(), index as u8 + 1))
        .collect()
}

/// A project's source among `found`, by the key that names it alike on every server; the work on
/// no project has the empty one.
fn project_entry<'a>(
    found: &'a mut Vec<Source>,
    names: &Names,
    server_id: &str,
    project_id: &str,
    points: usize,
) -> &'a mut Source {
    let key = if project_id.is_empty() { String::new() } else { names.project_key(server_id, project_id) };
    let index = found.iter().position(|known| known.id == key).unwrap_or_else(|| {
        let label = if key.is_empty() { String::new() } else { names.project_name(server_id, project_id) };
        found.push(blank_source(key, label, "", 0, points));
        found.len() - 1
    });
    &mut found[index]
}

/// The projects with any of the measure `total` gives, the biggest first, and the rest together as
/// "Other" once there are more than one more than are named. Each takes its colour of `colors`, or
/// one none of the others shown has.
fn biggest(found: &[Source], total: fn(&Source) -> f64, colors: &HashMap<String, u8>, points: usize) -> Vec<Source> {
    let mut named: Vec<&Source> = found.iter().filter(|source| !source.id.is_empty() && total(source) > 0.0).collect();
    named.sort_by(|a, b| total(b).total_cmp(&total(a)).then(a.label.cmp(&b.label)));
    let nowhere = found.iter().find(|source| source.id.is_empty() && total(source) > 0.0);
    let shown = if named.len() <= PROJECTS_SHOWN + 1 && nowhere.is_none() { named.len() } else { PROJECTS_SHOWN };
    let mut sources: Vec<Source> = named.iter().take(shown).map(|source| (*source).clone()).collect();
    let mut taken: Vec<u8> = sources.iter().filter_map(|source| colors.get(&source.id).copied()).collect();
    for source in &mut sources {
        source.color = colors.get(&source.id).copied().unwrap_or_else(|| {
            let free = (1..=6).find(|color| !taken.contains(color)).unwrap_or(0);
            taken.push(free);
            free
        });
    }
    let rest: Vec<&Source> = named.iter().skip(shown).copied().chain(nowhere).collect();
    if !rest.is_empty() {
        let mut other = blank_source("other".into(), "Other".into(), "", 0, points);
        for source in rest {
            other.messages += source.messages;
            other.turns += source.turns;
            other.seconds += source.seconds;
            other.engaged_seconds += source.engaged_seconds;
            add_points(&mut other.message_points, &source.message_points);
            add_points(&mut other.turn_points, &source.turn_points);
            add_points(&mut other.second_points, &source.second_points);
            add_points(&mut other.engaged_points, &source.engaged_points);
        }
        sources.push(other);
    }
    write_all_legends(&mut sources);
    sources
}

fn add_points<T: Copy + std::ops::AddAssign>(into: &mut [T], from: &[T]) {
    into.iter_mut().zip(from).for_each(|(into, from)| *into += *from);
}

fn totals(sources: &[Source], together: &[(f64, f64)], yours: f64, window: &Window, points: usize) -> Totals {
    let count = |value: f64| number(value.max(0.0).round() as u32);
    let sum = |of: fn(&Source) -> (f64, Vec<f64>)| {
        sources.iter().map(of).fold((0.0, vec![0.0; points]), |(total, mut points), (more, at)| {
            add_points(&mut points, &at);
            (total + more, points)
        })
    };
    let (messages, message_points) = sum(|source| (f64::from(source.messages), counts(&source.message_points)));
    let (turns, turn_points) = sum(|source| (f64::from(source.turns), counts(&source.turn_points)));
    let (seconds, second_points) = sum(|source| (source.seconds, source.second_points.clone()));
    let mut engaged_points = vec![0.0; points];
    for (start, end) in together {
        split(*start, *end, window.since, f64::from(window.bucket_secs), |point, seconds| {
            if let Some(point) = usize::try_from(point).ok().and_then(|point| engaged_points.get_mut(point)) {
                *point += seconds;
            }
        });
    }
    Totals {
        messages: total_legend(messages, message_points, count),
        turns: total_legend(turns, turn_points, count),
        engaged: total_legend(yours, engaged_points, duration),
        time: total_legend(seconds, second_points, duration),
    }
}

fn total_legend(total: f64, points: Vec<f64>, amount: impl Fn(f64) -> String) -> Legend {
    let total = amount(total);
    let points: Vec<String> = points.into_iter().map(&amount).collect();
    let mut shapes: Vec<String> = std::iter::once(&total).chain(&points).map(|text| zeroed(text)).collect();
    shapes.sort();
    shapes.dedup();
    Legend { total, points, shapes }
}

fn counts(points: &[u32]) -> Vec<f64> {
    points.iter().map(|point| f64::from(*point)).collect()
}

fn zeroed(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect()
}

fn write_all_legends(sources: &mut [Source]) {
    let count = |value: f64| number(value.max(0.0).round() as u32);
    write_legends(
        sources,
        |source| (f64::from(source.messages), counts(&source.message_points)),
        count,
        |source, legend| source.message_legend = legend,
    );
    write_legends(
        sources,
        |source| (f64::from(source.turns), counts(&source.turn_points)),
        count,
        |source, legend| source.turn_legend = legend,
    );
    write_legends(
        sources,
        |source| (source.seconds, source.second_points.clone()),
        duration,
        |source, legend| source.second_legend = legend,
    );
    write_legends(
        sources,
        |source| (source.engaged_seconds, source.engaged_points.clone()),
        duration,
        |source, legend| source.engaged_legend = legend,
    );
}

/// Writes each source's legend of the measure `of` gives the total and the points of.
fn write_legends(
    sources: &mut [Source],
    of: impl Fn(&Source) -> (f64, Vec<f64>),
    amount: impl Fn(f64) -> String,
    set: fn(&mut Source, Legend),
) {
    let measured: Vec<(f64, Vec<f64>)> = sources.iter().map(of).collect();
    let totals = whole_percents(&measured.iter().map(|(total, _)| *total).collect::<Vec<_>>());
    let points = measured.first().map_or(0, |(_, points)| points.len());
    let at: Vec<Vec<u32>> = (0..points)
        .map(|index| whole_percents(&measured.iter().map(|(_, points)| points[index]).collect::<Vec<_>>()))
        .collect();
    for (row, (source, (total, values))) in sources.iter_mut().zip(&measured).enumerate() {
        let shown = |value: f64, percent: u32| format!("{} ({percent}%)", amount(value));
        let total = shown(*total, totals[row]);
        let points: Vec<String> =
            values.iter().zip(&at).map(|(value, percents)| shown(*value, percents[row])).collect();
        let mut shapes: Vec<String> = std::iter::once(&total).chain(&points).map(|text| zeroed(text)).collect();
        shapes.sort();
        shapes.dedup();
        set(source, Legend { total, points, shapes });
    }
}

fn client_rows(
    messages: &[(&str, &ActionBucket)],
    turns: &[(&str, &TurnBucket)],
    spans: &[Span],
    clients: &HashMap<String, ClientRecord>,
    names: &Names,
) -> Vec<ClientRow> {
    #[derive(Default)]
    struct Seen {
        messages: u32,
        turns: u32,
        direct: u32,
        relay: u32,
        rtt_ms: u64,
        timed: u32,
        engaged: f64,
    }
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for span in spans {
        seen.entry(span.device.clone()).or_default().engaged += span.end - span.start;
    }
    let engaged_total: f64 = seen.values().map(|seen| seen.engaged).sum();
    for (_, bucket) in messages {
        let Some(device) = &bucket.device else { continue };
        let entry = seen.entry(device.clone()).or_default();
        entry.messages += bucket.count;
        entry.direct += bucket.direct;
        entry.relay += bucket.relay;
        entry.rtt_ms += bucket.rtt_ms;
        entry.timed += bucket.timed;
    }
    for (_, bucket) in turns.iter().filter(|(_, bucket)| bucket.starter == TurnStarter::User) {
        let Some(device) = &bucket.device else { continue };
        seen.entry(device.clone()).or_default().turns += bucket.turns;
    }
    let listed: u32 = seen.values().map(|seen| seen.messages).sum();
    let rows: Vec<(ClientRow, Vec<String>)> = seen
        .into_iter()
        .map(|(device, seen)| {
            let record = clients.get(&device);
            let account = names.devices.get(&device);
            let from = From::of_device(Some(&device), clients);
            let client = match record {
                Some(record) => {
                    format!("{} · {}", client_label(record.client.kind), system_label(&record.client.system))
                }
                None => {
                    account.map(|(_, platform)| system_label(platform).to_string()).unwrap_or_else(|| "Client".into())
                }
            };
            let mut detail = Vec::new();
            if let Some(record) = record {
                detail.push(format!("Version {}", record.client.version));
            }
            let reached = seen.direct + seen.relay;
            if reached > 0 {
                detail.push(match seen.relay {
                    0 => "Direct".to_string(),
                    relay if relay == reached => "Through a relay".to_string(),
                    relay => format!("{} through a relay", percent(f64::from(relay), f64::from(reached))),
                });
            }
            if seen.timed > 0 {
                detail.push(format!("{} ms", seen.rtt_ms / u64::from(seen.timed)));
            }
            // The bar is the time once time is counted, so the time comes first.
            let mut summary = Vec::new();
            if engaged_total > 0.0 {
                summary.push(duration(seen.engaged));
            }
            if seen.messages > 0 || summary.is_empty() {
                summary.push(plural(seen.messages, "message", "messages"));
            }
            let share = match engaged_total {
                0.0 => f64::from(seen.messages) / f64::from(listed.max(1)),
                total => seen.engaged / total,
            };
            let row = ClientRow {
                name: account.map(|(name, _)| name.clone()).unwrap_or_else(|| from.label()),
                client,
                detail: detail.join(" · "),
                symbol: from.symbol(),
                color: from.color(),
                messages: seen.messages,
                turns: seen.turns,
                engaged_seconds: seen.engaged,
                summary: String::new(),
                share,
                last_seen: record.map(|record| record.seen_at),
                active: device == names.this_device || record.is_some_and(|record| record.connected),
                this_device: device == names.this_device,
                removed: account.is_none(),
                device,
            };
            (row, summary)
        })
        .collect();
    let percents = whole_percents(&rows.iter().map(|(row, _)| row.share).collect::<Vec<_>>());
    let mut rows: Vec<ClientRow> = rows
        .into_iter()
        .zip(percents)
        .map(|((mut row, mut summary), percent)| {
            summary[0] = format!("{} ({percent}%)", summary[0]);
            row.summary = summary.join(" · ");
            row
        })
        .collect();
    rows.sort_by(|a, b| {
        (b.engaged_seconds.total_cmp(&a.engaged_seconds))
            .then(b.messages.cmp(&a.messages))
            .then(b.turns.cmp(&a.turns))
            .then(a.name.cmp(&b.name))
    });
    rows
}

/// What was done in a cell of the heatmap, or in an hour of the week.
#[derive(Clone, Copy, Default)]
struct Tally {
    messages: u32,
    turns: u32,
    engaged_seconds: f64,
}

impl Tally {
    /// The user's time in it, once it is a minute.
    fn time(&self) -> f64 {
        if self.engaged_seconds >= 60.0 { self.engaged_seconds.round() } else { 0.0 }
    }
}

/// The heatmap of `grid`, and when the user is in the clients and sends messages the most, as
/// sentences: in its hours for a day, or in the hours of the week for longer.
fn heatmap(hours: &[&HourBucket], together: &[(f64, f64)], grid: &Grid) -> (Heatmap, Option<String>, Option<String>) {
    let until = grid.start(grid.filled);
    let mut slices = vec![Tally::default(); grid.filled];
    let mut week = [Tally::default(); 168];
    for hour in hours {
        let Some(start) = hour.start.filter(|start| (grid.since..until).contains(start)) else { continue };
        let slice = &mut slices[((start - grid.since) / grid.slice_secs) as usize];
        slice.messages += hour.messages;
        slice.turns += hour.turns;
        week[grid.hour_of_week(start)].messages += hour.messages;
    }
    for (start, end) in together {
        let (start, end) = (start.max(grid.since), end.min(until));
        split(start, end, grid.since, grid.slice_secs, |slice, seconds| {
            if let Some(slice) = usize::try_from(slice).ok().and_then(|slice| slices.get_mut(slice)) {
                slice.engaged_seconds += seconds;
            }
        });
        split(start, end, grid.since, HOUR, |hour, seconds| {
            week[grid.hour_of_week(grid.since + hour as f64 * HOUR)].engaged_seconds += seconds;
        });
    }

    let most = |weight: fn(&Tally) -> f64| slices.iter().map(weight).fold(0.0, f64::max);
    let (most_time, most_messages) = (most(Tally::time), most(|slice| f64::from(slice.messages)));
    let mut cells: Vec<Option<HeatCell>> = (0..grid.rows * grid.width()).map(|_| None).collect();
    for (index, slice) in slices.iter().enumerate() {
        let label = grid.label(index);
        let time = if slice.time() > 0.0 { duration(slice.time()) } else { String::new() };
        let mut said = vec![label.clone()];
        if most_time > 0.0 {
            said.push(if time.is_empty() { "0m".into() } else { time.clone() });
        }
        said.push(if slice.messages == 1 {
            "1 message".into()
        } else {
            format!("{} messages", number(slice.messages))
        });
        said.push(if slice.turns == 1 { "1 turn".into() } else { format!("{} turns", number(slice.turns)) });
        cells[grid.position(index)] = Some(HeatCell {
            label,
            messages: slice.messages,
            turns: slice.turns,
            engaged_seconds: slice.engaged_seconds,
            time,
            time_level: level(slice.time(), most_time),
            message_level: level(f64::from(slice.messages), most_messages),
            said,
        });
    }
    let parts = cells.iter().flatten().map(|cell| cell.said.len()).max().unwrap_or(0);
    let said_shapes = (0..parts)
        .map(|part| {
            let mut shapes: Vec<String> =
                cells.iter().flatten().filter_map(|cell| cell.said.get(part)).map(|text| zeroed(text)).collect();
            shapes.sort();
            shapes.dedup();
            shapes
        })
        .collect();
    let heatmap = Heatmap {
        rows: grid.rows(),
        columns: grid.width(),
        axis: grid.axis(),
        cells,
        latest: grid.position(grid.filled.saturating_sub(1)),
        unit: match grid.slice_secs {
            DAY => "a day",
            HOUR => "an hour",
            _ => "four hours",
        }
        .into(),
        said_shapes,
    };

    let when: Vec<(String, Tally)> = match grid.calendar {
        false => slices
            .iter()
            .enumerate()
            .map(|(slice, tally)| {
                let start = grid.start(slice);
                (format!("on {} around {}", grid.format(start, "%A"), hour_label(grid.hour(start))), *tally)
            })
            .collect(),
        true => week
            .iter()
            .enumerate()
            .map(|(index, tally)| {
                (format!("on {} around {}", WEEKDAYS[index / 24], hour_label((index % 24) as u8)), *tally)
            })
            .collect(),
    };
    let busiest_time = busiest(&when, Tally::time, "You're in Motile the most");
    let busiest_messages = busiest(&when, |tally| f64::from(tally.messages), "You send the most messages");
    (heatmap, busiest_time, busiest_messages)
}

/// How busy `value` is next to `most`, from 0, nothing, to 4.
fn level(value: f64, most: f64) -> u8 {
    if most == 0.0 || value == 0.0 {
        return 0;
    }
    (value / most * 4.0).ceil().clamp(1.0, 4.0) as u8
}

/// "<what> on Wednesdays around 17:00", of the busiest by `weight`, the earliest of a tie.
fn busiest(when: &[(String, Tally)], weight: fn(&Tally) -> f64, what: &str) -> Option<String> {
    let (phrase, _) = when.iter().filter(|(_, tally)| weight(tally) > 0.0).fold(
        None::<&(String, Tally)>,
        |best, entry| match best {
            Some(best) if weight(&best.1) >= weight(&entry.1) => Some(best),
            _ => Some(entry),
        },
    )?;
    Some(format!("{what} {phrase}"))
}

fn facts(turns: &[(&str, &TurnBucket)], messages: &[(&str, &ActionBucket)], turn_count: u32) -> Vec<Fact> {
    let sum = |value: fn(&TurnBucket) -> u64| -> u64 { turns.iter().map(|(_, bucket)| value(bucket)).sum() };
    let tools = sum(|bucket| u64::from(bucket.tools));
    let steers = sum(|bucket| u64::from(bucket.steers));
    let agents = sum(|bucket| u64::from(bucket.agents));
    let subagents = sum(|bucket| u64::from(bucket.subagents));
    let output = sum(|bucket| bucket.output_tokens);
    let reasoning = sum(|bucket| bucket.reasoning_tokens);
    let fast: u32 = turns.iter().filter(|(_, bucket)| bucket.fast).map(|(_, bucket)| bucket.turns).sum();
    let reached: u32 = messages.iter().map(|(_, bucket)| bucket.direct + bucket.relay).sum();
    let direct: u32 = messages.iter().map(|(_, bucket)| bucket.direct).sum();
    let timed: u32 = messages.iter().map(|(_, bucket)| bucket.timed).sum();
    let rtt: u64 = messages.iter().map(|(_, bucket)| bucket.rtt_ms).sum();
    let per_turn = |value: u64| format!("{:.1} a turn", value as f64 / f64::from(turn_count.max(1)));
    let mut facts = vec![Fact { label: "Tool calls".into(), value: number(tools as u32), detail: per_turn(tools) }];
    facts.push(Fact {
        label: "Steered".into(),
        value: number(steers as u32),
        detail: "Messages taken mid-turn".into(),
    });
    if agents + subagents > 0 {
        let detail = match (agents, subagents) {
            (0, _) => "Inside an agent's session".to_string(),
            (_, 0) => "In threads of their own".to_string(),
            _ => format!("{} in threads · {} inside a session", number(agents as u32), number(subagents as u32)),
        };
        facts.push(Fact { label: "Subagents".into(), value: number((agents + subagents) as u32), detail });
    }
    if fast > 0 {
        facts.push(Fact {
            label: "Fast mode".into(),
            value: plural(fast, "turn", "turns"),
            detail: format!("{} of turns", percent(f64::from(fast), f64::from(turn_count))),
        });
    }
    if reasoning > 0 {
        facts.push(Fact {
            label: "Reasoning".into(),
            value: percent(reasoning as f64, output.max(reasoning) as f64),
            detail: format!("{} of {} output tokens", abbreviated(reasoning), abbreviated(output.max(reasoning))),
        });
    }
    if reached > 0 {
        let detail = match timed {
            0 => "Of messages".to_string(),
            timed => format!("{} ms round trip on average", rtt / u64::from(timed)),
        };
        facts.push(Fact { label: "Direct".into(), value: percent(f64::from(direct), f64::from(reached)), detail });
    }
    facts
}

fn feature_groups(actions: &[&ActionBucket]) -> Vec<FeatureGroup> {
    let users: Vec<&ActionBucket> = actions.iter().copied().filter(|bucket| bucket.actor == ActorKind::User).collect();
    let lines = feature_lines(users.iter().copied());
    let mut groups: Vec<FeatureGroup> = Vec::new();
    for line in lines {
        let Some(feature) = features::find(&line.id) else { continue };
        let name = feature.group.label().to_string();
        let index = groups.iter().position(|group| group.name == name).unwrap_or_else(|| {
            groups.push(FeatureGroup { name, count: 0, features: Vec::new(), column: 0 });
            groups.len() - 1
        });
        groups[index].count += line.count;
        groups[index].features.push(line);
    }
    for group in &mut groups {
        let most = group.features.iter().map(|line| line.count).max().unwrap_or(1).max(1);
        group.features.iter_mut().for_each(|line| line.share = f64::from(line.count) / f64::from(most));
    }
    groups.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    let mut heights = [0usize; 2];
    for group in &mut groups {
        group.column = u8::from(heights[1] < heights[0]);
        // The header is about a row and a half.
        heights[usize::from(group.column)] += 3 + 2 * group.features.len();
    }
    groups
}

fn feature_lines<'a>(buckets: impl Iterator<Item = &'a ActionBucket>) -> Vec<FeatureLine> {
    let mut counted: Vec<(&'static features::Feature, u32, Variants)> = Vec::new();
    for bucket in buckets {
        let Some(feature) = features::find(&bucket.feature) else { continue };
        let index = counted.iter().position(|(known, _, _)| known.id == feature.id).unwrap_or_else(|| {
            counted.push((feature, 0, Vec::new()));
            counted.len() - 1
        });
        let (_, count, variants) = &mut counted[index];
        *count += bucket.count;
        if !bucket.variant.is_empty() {
            match variants.iter_mut().find(|(variant, _)| *variant == bucket.variant) {
                Some((_, times)) => *times += bucket.count,
                None => variants.push((bucket.variant.clone(), bucket.count)),
            }
        }
    }
    let most = counted.iter().map(|(_, count, _)| *count).max().unwrap_or(1).max(1);
    let mut lines: Vec<FeatureLine> = counted
        .into_iter()
        .map(|(feature, count, mut variants)| {
            variants.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let detail = match variants.len() {
                0 | 1 if variants.first().is_none_or(|(_, times)| *times == count) => String::new(),
                _ => variants
                    .iter()
                    .take(3)
                    .map(|(variant, times)| format!("{} {}", number(*times), variant_label(feature.id, variant)))
                    .collect::<Vec<_>>()
                    .join(" · "),
            };
            FeatureLine {
                id: feature.id.into(),
                label: feature.label.into(),
                count,
                share: f64::from(count) / f64::from(most),
                detail,
            }
        })
        .collect();
    lines.sort_by(|a, b| b.count.cmp(&a.count).then(a.label.cmp(&b.label)));
    lines
}

fn variant_label<'a>(feature: &str, variant: &'a str) -> &'a str {
    match (feature, variant) {
        (features::MESSAGE, "new") => "new threads",
        (features::MESSAGE, "reply") => "replies",
        (features::MESSAGE, "now") => "sent now",
        (features::MESSAGE, "program") => "from programs",
        ("approval", "allow") => "allowed",
        ("approval", "refuse") => "refused",
        ("approval", "answer") => "answered",
        ("thread.new", "local") => "in the project",
        ("thread.new", "worktree") => "in worktrees",
        ("thread.new", "copy") => "from copies",
        ("project.add", "folder") => "folders",
        ("project.add", "new") => "new",
        ("project.add", "clone") => "cloned",
        ("account.save", "new") => "added",
        ("account.save", "change") => "changed",
        (_, "on") => "on",
        (_, "off") => "off",
        (_, other) => other,
    }
}

fn outcome_label(outcome: TurnOutcome) -> &'static str {
    match outcome {
        TurnOutcome::Done => "Finished",
        TurnOutcome::Stopped => "Stopped",
        TurnOutcome::Failed => "Failed",
        TurnOutcome::Limit => "Hit the usage limit",
        TurnOutcome::Restart => "Cut off by a restart",
        TurnOutcome::Other => "Other",
    }
}

/// A whole number with its thousands set apart.
pub fn number(value: u32) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

pub(crate) fn abbreviated(value: u64) -> String {
    match value {
        0..1_000 => value.to_string(),
        1_000..1_000_000 => format!("{:.1}K", value as f64 / 1e3).replace(".0K", "K"),
        1_000_000..1_000_000_000 => format!("{:.1}M", value as f64 / 1e6).replace(".0M", "M"),
        _ => format!("{:.1}B", value as f64 / 1e9).replace(".0B", "B"),
    }
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{} {}", number(count), if count == 1 { one } else { many })
}

/// Shares as whole percentages that add up to 100, the rounding left over going to the ones
/// closest to the next.
fn whole_percents(shares: &[f64]) -> Vec<u32> {
    let total: f64 = shares.iter().sum();
    if total <= 0.0 {
        return vec![0; shares.len()];
    }
    let exact: Vec<f64> = shares.iter().map(|share| share / total * 100.0).collect();
    let mut whole: Vec<u32> = exact.iter().map(|exact| exact.floor() as u32).collect();
    let left = 100u32.saturating_sub(whole.iter().sum());
    let mut nearest: Vec<usize> = (0..shares.len()).collect();
    nearest.sort_by(|&a, &b| exact[b].fract().total_cmp(&exact[a].fract()));
    for &index in nearest.iter().take(left as usize) {
        whole[index] += 1;
    }
    whole
}

fn percent(part: f64, whole: f64) -> String {
    if whole <= 0.0 {
        return "0%".into();
    }
    format!("{}%", (part / whole * 100.0).round() as u32)
}

/// How long something took, to the minute once it took an hour, the minutes in two digits so that
/// its width holds as it changes: "4h 07m".
pub fn duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..360_000 if seconds % 3600 < 60 => format!("{}h", seconds / 3600),
        3600..360_000 => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
        _ => format!("{}h", number((seconds / 3600) as u32)),
    }
}

/// "00:00", "06:00", "12:00", "18:00".
fn hour_label(hour: u8) -> String {
    format!("{hour:02}:00")
}

/// "17:00–18:00" for `hours` from `hour`.
fn hour_range(hour: u8, hours: u8) -> String {
    format!("{}–{}", hour_label(hour), hour_label((hour + hours) % 24))
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::ClientInfo;

    use super::*;

    /// The heatmap's cells for `window` on its last hour.
    fn grid(window: &Window) -> Grid {
        Grid::of(window, window.until - 1.0)
    }

    fn client(device: &str, kind: ClientKind, system: &str, form: ClientForm) -> ClientRecord {
        ClientRecord {
            device: device.into(),
            client: ClientInfo { kind, system: system.into(), form, version: "0.1.9".into() },
            seen_at: 50.0,
            connected: false,
        }
    }

    fn turn(
        start: f64,
        starter: TurnStarter,
        device: Option<&str>,
        outcome: TurnOutcome,
        turns: u32,
        seconds: f64,
    ) -> TurnBucket {
        TurnBucket {
            start,
            device: device.map(str::to_string),
            starter,
            agent: Agent::Claude,
            agent_account: String::new(),
            model: "claude-opus".into(),
            project_id: "p".into(),
            outcome,
            fast: false,
            turns,
            seconds,
            waited_secs: 30.0,
            asks: 1,
            steers: 0,
            tools: 4 * turns,
            agents: 0,
            subagents: 0,
            output_tokens: 0,
            reasoning_tokens: 0,
            agent_thread: false,
        }
    }

    fn action(
        start: f64,
        actor: ActorKind,
        device: Option<&str>,
        feature: &str,
        variant: &str,
        count: u32,
    ) -> ActionBucket {
        ActionBucket {
            start,
            actor,
            device: device.map(str::to_string),
            feature: feature.into(),
            variant: variant.into(),
            count,
            direct: if device.is_some() { count } else { 0 },
            relay: 0,
            rtt_ms: if device.is_some() { 20 * u64::from(count) } else { 0 },
            timed: if device.is_some() { count } else { 0 },
            project_id: if feature == features::MESSAGE { "p".into() } else { String::new() },
        }
    }

    fn names() -> Names {
        Names {
            projects: HashMap::from([(("studio".into(), "p".into()), "Motile".into())]),
            repositories: HashMap::new(),
            cloned: HashSet::new(),
            servers: HashMap::from([("studio".into(), "Studio".into())]),
            devices: HashMap::from([
                ("mac".into(), ("Studio Mac".into(), "macos".into())),
                ("phone".into(), ("Pocket".into(), "ios".into())),
            ]),
            this_device: "mac".into(),
        }
    }

    #[test]
    fn work_is_told_apart_by_the_client_it_came_from() {
        let window = Window { since: 0.0, until: 2.0 * DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = ActivityReport {
            turns: vec![
                turn(0.0, TurnStarter::User, Some("mac"), TurnOutcome::Done, 3, 600.0),
                turn(DAY, TurnStarter::User, Some("phone"), TurnOutcome::Stopped, 1, 60.0),
                turn(DAY, TurnStarter::Server, None, TurnOutcome::Done, 2, 120.0),
            ],
            actions: vec![
                action(0.0, ActorKind::User, Some("mac"), "message", "reply", 3),
                action(DAY, ActorKind::User, Some("phone"), "message", "new", 1),
                action(DAY, ActorKind::User, Some("phone"), "thread.new", "local", 1),
                action(DAY, ActorKind::Agent, None, "agent.start_agent", "", 2),
            ],
            hours: vec![HourBucket {
                start: Some(DAY + 15.0 * HOUR),
                weekday: 4,
                hour: 15,
                messages: 4,
                turns: 6,
                seconds: 780.0,
            }],
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
            ],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);

        let tiles: Vec<_> =
            view.tiles.iter().map(|tile| (tile.label.as_str(), tile.value.as_str(), tile.detail.as_str())).collect();
        assert_eq!(
            tiles,
            [
                ("Your time", "0m", "Counted from now on"),
                ("Agent time", "13m", "6 turns · 2m on average"),
                ("Waiting on you", "1m", "3 approvals and questions"),
                ("Messages", "4", "1 thread started"),
            ]
        );
        let sources: Vec<_> = view
            .sources
            .iter()
            .map(|source| {
                (
                    source.label.as_str(),
                    source.symbol,
                    source.color,
                    &source.message_points[..],
                    &source.turn_points[..],
                )
            })
            .collect();
        assert_eq!(
            sources,
            [
                ("Mac", "laptop", 1, &[3, 0][..], &[0, 0][..]),
                ("iPhone", "smartphone", 2, &[0, 1][..], &[0, 0][..]),
                ("Agents", "bot", 7, &[0, 0][..], &[3, 3][..]),
            ]
        );
        let clients: Vec<_> = view
            .clients
            .iter()
            .map(|row| (row.name.as_str(), row.client.as_str(), row.messages, row.this_device))
            .collect();
        assert_eq!(clients, [("Studio Mac", "Mac app · macOS", 3, true), ("Pocket", "iOS app · iOS", 1, false)]);
        assert_eq!(view.clients[0].detail, "Version 0.1.9 · Direct · 20 ms");
        assert_eq!(view.busiest_messages.as_deref(), Some("You send the most messages on Friday around 15:00"));
        assert_eq!(view.busiest_time, None);
        let busy = view.heatmap.cells[24 + 15].as_ref().unwrap();
        assert_eq!((busy.label.as_str(), busy.messages, busy.message_level), ("Fri, Jan 2, 15:00–16:00", 4, 4));
        assert!(view.heatmap.cells.iter().flatten().all(|cell| cell.time_level == 0));
        assert_eq!(view.projects[0].name, "Motile");
        assert_eq!(view.features[0].features[0].label, "Messages sent");
        assert_eq!(view.features[0].features[0].detail, "3 replies · 1 new threads");
        assert_eq!(view.agent_features[0].label, "Agents started");
    }

    #[test]
    fn the_chart_by_project_counts_a_project_once_on_every_server_and_puts_the_smallest_together() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let worked = |project: &str, turns: u32| TurnBucket {
            project_id: project.into(),
            ..turn(0.0, TurnStarter::User, Some("mac"), TurnOutcome::Done, turns, 60.0 * f64::from(turns))
        };
        let sent = |project: &str, count: u32| ActionBucket {
            project_id: project.into(),
            ..action(0.0, ActorKind::User, Some("mac"), "message", "reply", count)
        };
        let studio = ActivityReport {
            turns: ["a", "b", "c", "d", "e", "f", "g"]
                .iter()
                .zip([9, 8, 7, 6, 5, 4, 3])
                .map(|(project, turns)| worked(project, turns))
                .collect(),
            actions: vec![sent("a", 2), sent("b", 1)],
            ..ActivityReport::default()
        };
        let mini = ActivityReport {
            turns: vec![worked("g-clone", 7)],
            actions: vec![sent("g-clone", 4)],
            ..ActivityReport::default()
        };
        let project = |id: &str, name: &str, origin: Option<&str>| motile_protocol::wire::Project {
            id: id.into(),
            path: format!("/code/{name}"),
            name: name.into(),
            branch: None,
            git: None,
            icon: None,
            worktrees: Vec::new(),
            setup: None,
            no_project: false,
            origin: origin.map(str::to_string),
            created_at: 0.0,
            voice_words: Vec::new(),
        };
        let motile = Some("github.com/motileapp/motile");
        let site = Some("github.com/motileapp/site");
        let mut names = names();
        let mut on_studio: Vec<_> =
            ["a", "b", "c", "d", "e", "f"].iter().map(|id| project(id, &id.to_uppercase(), None)).collect();
        on_studio.extend([project("g", "Motile", motile), project("g2", "Motile 2", motile)]);
        names.add_projects("studio", &on_studio);
        names.add_projects(
            "mini",
            &[project("g-clone", "Motile", motile), project("h", "Site", site), project("h2", "Site", site)],
        );
        assert_ne!(names.project_key("mini", "h"), names.project_key("mini", "h2"));
        let done =
            [Done { server_id: "studio".into(), report: studio }, Done { server_id: "mini".into(), report: mini }];
        let view = view(&done, window, grid(&window), &names, &[], true);

        let shown = |sources: &[Source], total: fn(&Source) -> u32| {
            sources.iter().map(|source| (source.label.clone(), source.color, total(source))).collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&view.project_sources.turns, |source| source.turns),
            [
                ("Motile".into(), 1, 10),
                ("A".into(), 2, 9),
                ("B".into(), 3, 8),
                ("C".into(), 4, 7),
                ("D".into(), 5, 6),
                ("Other".into(), 0, 9),
            ]
        );
        assert_eq!(
            shown(&view.project_sources.messages, |source| source.messages),
            [("Motile".into(), 1, 4), ("A".into(), 2, 2), ("B".into(), 3, 1)]
        );
        assert_eq!(view.project_sources.messages[0].message_legend.total, "4 (57%)");
        let motile: Vec<_> = view.projects.iter().filter(|line| line.name == "Motile").collect();
        assert_eq!((motile.len(), motile[0].turns, motile[0].server.as_deref()), (1, 10, None));
    }

    #[test]
    fn a_client_is_active_on_this_device_or_while_a_server_has_it_connected() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = |phone: ClientRecord| ActivityReport {
            turns: vec![],
            actions: vec![
                action(0.0, ActorKind::User, Some("mac"), "message", "reply", 1),
                action(0.0, ActorKind::User, Some("phone"), "message", "reply", 1),
                action(0.0, ActorKind::User, Some("tablet"), "message", "reply", 1),
            ],
            hours: vec![],
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                phone,
                client("tablet", ClientKind::Ios, "ipados", ClientForm::Tablet),
            ],
            ..ActivityReport::default()
        };
        let phone = client("phone", ClientKind::Ios, "ios", ClientForm::Phone);
        let done = [
            Done { server_id: "studio".into(), report: report(ClientRecord { connected: true, ..phone.clone() }) },
            Done { server_id: "attic".into(), report: report(ClientRecord { seen_at: 90.0, ..phone }) },
        ];
        let view = view(&done, window, grid(&window), &names(), &[], true);

        let mut active: Vec<_> =
            view.clients.iter().map(|row| (row.device.as_str(), row.active, row.last_seen)).collect();
        active.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(active, [("mac", true, Some(50.0)), ("phone", true, Some(90.0)), ("tablet", false, Some(50.0))]);
    }

    #[test]
    fn a_kind_of_device_keeps_its_colour_whichever_did_the_most() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = |mac: u32, phone: u32| ActivityReport {
            actions: vec![
                action(0.0, ActorKind::User, Some("mac"), "message", "reply", mac),
                action(0.0, ActorKind::User, Some("phone"), "message", "reply", phone),
                action(0.0, ActorKind::User, Some("old"), "message", "reply", 1),
            ],
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
            ],
            ..ActivityReport::default()
        };
        let colors = |report: ActivityReport| -> Vec<(String, u8)> {
            let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
            let mut colors: Vec<_> = view.sources.into_iter().map(|source| (source.label, source.color)).collect();
            colors.sort();
            colors
        };
        let expected = [("Mac".to_string(), 1), ("Unknown client".to_string(), 0), ("iPhone".to_string(), 2)];
        assert_eq!(colors(report(9, 1)), expected);
        assert_eq!(colors(report(1, 9)), expected);
    }

    #[test]
    fn a_thread_an_agent_started_is_a_subagent_s_work() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let in_agent_thread = |starter, device, seconds| TurnBucket {
            agent_thread: true,
            ..turn(0.0, starter, device, TurnOutcome::Done, 1, seconds)
        };
        let report = ActivityReport {
            turns: vec![
                in_agent_thread(TurnStarter::Agent, None, 60.0),
                in_agent_thread(TurnStarter::Server, None, 120.0),
                in_agent_thread(TurnStarter::User, None, 240.0),
                in_agent_thread(TurnStarter::User, Some("mac"), 30.0),
                turn(0.0, TurnStarter::User, None, TurnOutcome::Done, 1, 10.0),
                turn(0.0, TurnStarter::Notice, None, TurnOutcome::Done, 1, 5.0),
            ],
            clients: vec![client("mac", ClientKind::Mac, "macos", ClientForm::Desktop)],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
        let sources: Vec<_> =
            view.sources.iter().map(|source| (source.label.as_str(), source.turns, source.seconds)).collect();
        assert_eq!(sources, [("Agents", 2, 15.0), ("Subagents", 4, 450.0)]);
    }

    #[test]
    fn each_measure_of_the_sources_adds_up_to_a_hundred_percent() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = ActivityReport {
            turns: vec![
                turn(0.0, TurnStarter::User, Some("mac"), TurnOutcome::Done, 2, 100.0),
                TurnBucket { agent_thread: true, ..turn(0.0, TurnStarter::Agent, None, TurnOutcome::Done, 1, 200.0) },
            ],
            actions: ["mac", "phone", "tablet"]
                .into_iter()
                .map(|device| action(0.0, ActorKind::User, Some(device), "message", "reply", 1))
                .collect(),
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
                client("tablet", ClientKind::Ios, "ios", ClientForm::Tablet),
            ],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
        let percents: Vec<_> = view
            .sources
            .iter()
            .map(|source| {
                let legends = [&source.message_legend, &source.turn_legend, &source.second_legend];
                (source.label.as_str(), legends.map(|legend| legend.total.as_str()))
            })
            .collect();
        assert_eq!(
            percents,
            [
                ("Mac", ["1 (34%)", "0 (0%)", "0s (0%)"]),
                ("iPad", ["1 (33%)", "0 (0%)", "0s (0%)"]),
                ("iPhone", ["1 (33%)", "0 (0%)", "0s (0%)"]),
                ("Agents", ["0 (0%)", "2 (67%)", "1m (33%)"]),
                ("Subagents", ["0 (0%)", "1 (33%)", "3m (67%)"])
            ]
        );
    }

    #[test]
    fn the_legend_gives_each_point_its_share_of_that_point_and_every_shape_it_takes() {
        let window = Window { since: 0.0, until: 2.0 * DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = ActivityReport {
            turns: vec![
                turn(0.0, TurnStarter::User, Some("mac"), TurnOutcome::Done, 1, 100.0),
                turn(DAY, TurnStarter::User, Some("mac"), TurnOutcome::Done, 1, 4_000.0),
                TurnBucket {
                    agent_thread: true,
                    ..turn(DAY, TurnStarter::Agent, None, TurnOutcome::Done, 1, 12_000.0)
                },
            ],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
        let agents = &view.sources[0].second_legend;
        assert_eq!(agents.total, "1h 08m (25%)");
        assert_eq!(agents.points, ["1m (100%)", "1h 06m (25%)"]);
        assert_eq!(agents.shapes, ["0h 00m (00%)", "0m (000%)"]);
        assert_eq!(view.sources[1].second_legend.points, ["0s (0%)", "3h 20m (75%)"]);
    }

    #[test]
    fn a_clients_share_is_of_the_messages_the_clients_listed_sent() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = ActivityReport {
            actions: vec![
                action(0.0, ActorKind::User, Some("mac"), "message", "reply", 3),
                action(0.0, ActorKind::User, Some("phone"), "message", "reply", 1),
                action(0.0, ActorKind::User, None, "message", "reply", 1000),
            ],
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
            ],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
        let shares: Vec<_> = view.clients.iter().map(|row| (row.name.as_str(), row.share)).collect();
        assert_eq!(shares, [("Studio Mac", 0.75), ("Pocket", 0.25)]);
    }

    #[test]
    fn the_clients_percentages_add_up_to_a_hundred() {
        let window = Window { since: 0.0, until: DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let report = ActivityReport {
            actions: ["mac", "phone", "tablet"]
                .into_iter()
                .map(|device| action(0.0, ActorKind::User, Some(device), "message", "reply", 1))
                .collect(),
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
                client("tablet", ClientKind::Ios, "ios", ClientForm::Tablet),
            ],
            ..ActivityReport::default()
        };
        let view = view(&[Done { server_id: "studio".into(), report }], window, grid(&window), &names(), &[], true);
        let mut summaries: Vec<_> = view.clients.iter().map(|row| row.summary.as_str()).collect();
        summaries.sort();
        assert_eq!(summaries, ["1 message (33%)", "1 message (33%)", "1 message (34%)"]);
    }

    #[test]
    fn your_time_counts_two_devices_at_once_once_and_is_compared_since_it_was_counted() {
        use motile_protocol::wire::EngagedSpans;

        use crate::engaged::{Place, Stretch};

        let window = Window { since: 0.0, until: 2.0 * DAY, bucket_secs: 86_400, utc_offset_secs: 0 };
        let spans = |device: &str, project: &str, spans: Vec<[u32; 2]>| EngagedSpans {
            device: device.into(),
            project_id: project.into(),
            spans,
        };
        let report = ActivityReport {
            turns: vec![
                turn(0.0, TurnStarter::User, Some("mac"), TurnOutcome::Done, 1, 7_200.0),
                turn(DAY, TurnStarter::User, Some("mac"), TurnOutcome::Done, 4, 36_000.0),
            ],
            engaged: vec![
                spans("mac", "p", vec![[DAY as u32 + 36_000, DAY as u32 + 39_600]]),
                spans("mac", "", vec![[DAY as u32 + 41_400, DAY as u32 + 42_000]]),
                spans("phone", "p", vec![[DAY as u32 + 37_800, DAY as u32 + 41_400]]),
            ],
            engaged_since: Some(DAY + 36_000.0),
            clients: vec![
                client("mac", ClientKind::Mac, "macos", ClientForm::Desktop),
                client("phone", ClientKind::Ios, "ios", ClientForm::Phone),
            ],
            ..ActivityReport::default()
        };
        let local = [Stretch {
            place: Place { server_id: "studio".into(), project_id: "p".into() },
            started_at: DAY + 36_000.0,
            ended_at: DAY + 39_600.0,
        }];
        let done = [Done { server_id: "studio".into(), report }];

        let shown = view(&done, window, grid(&window), &names(), &local, true);
        assert_eq!(shown.tiles[0].value, "1h 40m");
        assert_eq!(
            (shown.totals.engaged.total.as_str(), shown.totals.engaged.points[1].as_str()),
            ("1h 40m", "1h 40m")
        );
        assert_eq!(shown.tiles[0].detail, "Since Jan 2 · Agents: 6×");
        assert_eq!(shown.engaged_ticks, [0.0, 3_600.0, 7_200.0, 10_800.0]);
        assert_eq!(shown.engaged_tick_labels, ["0s", "1h", "2h", "3h"]);
        let mac = shown.sources.iter().find(|source| source.label == "Mac").unwrap();
        assert_eq!(mac.engaged_points, [0.0, 4_200.0]);
        let clients: Vec<_> = shown.clients.iter().map(|row| (row.name.as_str(), row.summary.as_str())).collect();
        assert_eq!(clients, [("Studio Mac", "1h 10m (54%)"), ("Pocket", "1h (46%)")]);
        assert_eq!(shown.projects[0].detail, "You 2h · Agents 12h");
        assert_eq!(shown.busiest_time.as_deref(), Some("You're in Motile the most on Friday around 10:00"));
        let friday = |hour: usize| shown.heatmap.cells[24 + hour].as_ref().unwrap().time.as_str();
        assert_eq!((friday(10), friday(11)), ("1h", "40m"));
        let said = |hour: usize| shown.heatmap.cells[24 + hour].as_ref().unwrap().said.clone();
        assert_eq!(said(11)[1], "40m");
        assert_eq!(said(12)[1..], ["0m", "0 messages", "0 turns"]);
        assert_eq!(shown.heatmap.said_shapes.len(), 4);
        assert!(shown.heatmap.said_shapes[1].iter().all(|shape| ["0h", "0m", "00m"].contains(&shape.as_str())));

        let one_server = view(&done, window, grid(&window), &names(), &[], false);
        assert_eq!(one_server.tiles[0].value, "1h 30m");
    }

    #[test]
    fn the_heatmap_has_the_hours_of_a_day_or_the_days_of_weeks_split_into_hours() {
        // Thursday, November 12 2026, 3:46 am.
        let now = 1_794_455_160.0;
        let shape = |bucket_secs: u32, buckets: u32| {
            let window = Window::ending(now, bucket_secs, buckets, 0);
            let done = [Done {
                server_id: "studio".into(),
                report: ActivityReport {
                    actions: vec![action(window.since, ActorKind::User, Some("mac"), "message", "reply", 1)],
                    hours: vec![HourBucket {
                        start: Some(now - 46.0 * 60.0),
                        weekday: 3,
                        hour: 3,
                        messages: 2,
                        turns: 0,
                        seconds: 0.0,
                    }],
                    ..ActivityReport::default()
                },
            }];
            view(&done, window, Grid::of(&window, now), &names(), &[], true).heatmap
        };
        let axis = |heatmap: &Heatmap| -> Vec<(usize, String)> {
            heatmap.axis.iter().map(|label| (label.column, label.label.clone())).collect()
        };
        let label = |heatmap: &Heatmap, index: usize| heatmap.cells[index].as_ref().map(|cell| cell.label.clone());

        let day = shape(3600, 24);
        assert_eq!((day.rows.len(), day.columns, day.cells.len(), day.unit.as_str()), (0, 24, 24, "an hour"));
        assert_eq!(axis(&day), [(2, "06:00".into()), (8, "12:00".into()), (14, "18:00".into()), (20, "00:00".into())]);
        assert_eq!(day.cells[23].as_ref().unwrap().messages, 2);
        assert_eq!(day.latest, 23);

        let week = shape(86_400, 7);
        assert_eq!(week.rows, ["Fri 6", "Sat 7", "Sun 8", "Mon 9", "Tue 10", "Wed 11", "Thu 12"]);
        assert_eq!((week.columns, week.unit.as_str()), (24, "an hour"));
        assert_eq!(axis(&week), [(0, "00:00".into()), (6, "06:00".into()), (12, "12:00".into()), (18, "18:00".into())]);
        assert_eq!(label(&week, 6 * 24 + 3), Some("Thu, Nov 12, 03:00–04:00".into()));
        assert_eq!(week.cells[6 * 24 + 3].as_ref().unwrap().messages, 2);
        assert_eq!(
            week.cells[6 * 24 + 3].as_ref().unwrap().said,
            ["Thu, Nov 12, 03:00–04:00", "2 messages", "0 turns"]
        );
        assert_eq!(week.said_shapes[1..], [vec!["0 messages"], vec!["0 turns"]]);
        assert!(
            ["Fri, Nov 0, 00:00–00:00", "Mon, Nov 0, 00:00–00:00"]
                .iter()
                .all(|shape| week.said_shapes[0].iter().any(|said| said == shape))
        );
        assert_eq!(label(&week, 6 * 24 + 4), None);
        assert_eq!(week.latest, 6 * 24 + 3);

        let month = shape(86_400, 30);
        assert_eq!(month.rows, ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
        assert_eq!((month.columns, month.unit.as_str()), (5 * 6, "four hours"));
        let mondays = ["Oct 12", "Oct 19", "Oct 26", "Nov 2", "Nov 9"];
        let expected: Vec<(usize, String)> =
            mondays.iter().enumerate().map(|(week, day)| (week * 6, day.to_string())).collect();
        assert_eq!(axis(&month), expected);
        let thursday = |heatmap: &Heatmap, column: usize| 3 * heatmap.columns + column;
        assert_eq!(label(&month, thursday(&month, 24)), Some("Thu, Nov 12, 00:00–04:00".into()));
        assert_eq!(month.cells[thursday(&month, 24)].as_ref().unwrap().messages, 2);
        assert_eq!(label(&month, thursday(&month, 25)), None);
        assert_eq!(month.latest, thursday(&month, 24));
        assert_eq!(label(&month, thursday(&month, 23)), Some("Thu, Nov 5, 20:00–00:00".into()));

        let quarter = shape(86_400, 90);
        assert_eq!((quarter.columns, quarter.unit.as_str()), (13, "a day"));
        assert_eq!(quarter.cells.iter().flatten().count(), 12 * 7 + 4);
        assert_eq!(label(&quarter, thursday(&quarter, 12)), Some("Thu, Nov 12".into()));
        assert_eq!(quarter.cells[thursday(&quarter, 12)].as_ref().unwrap().messages, 2);
        assert_eq!(quarter.latest, thursday(&quarter, 12));
        assert_eq!(axis(&quarter).first(), Some(&(0, "Aug 17".into())));
        assert_eq!(axis(&quarter).len(), 7);
    }

    #[test]
    fn a_calendar_heatmap_ends_at_its_last_cell() {
        let month = |now: f64| heatmap(&[], &[], &Grid::of(&Window::ending(now, 86_400, 30, 0), now)).0;
        // Monday, November 9 2026, 3:46 am, then 4:46 am, then Tuesday.
        let monday = month(1_794_455_160.0 - 3.0 * DAY);
        assert_eq!((monday.columns, monday.cells.len()), (25, 7 * 25));
        assert_eq!(monday.latest, 24);
        assert_eq!(monday.cells[24].as_ref().map(|cell| cell.label.as_str()), Some("Mon, Nov 9, 00:00–04:00"));
        assert!(monday.cells[25 + 24].is_none() && monday.cells[25 + 23].is_some());
        assert_eq!(monday.axis.last().map(|label| label.column), Some(24));
        assert_eq!(month(1_794_455_160.0 - 3.0 * DAY + HOUR).columns, 26);
        assert_eq!(month(1_794_455_160.0 - 2.0 * DAY).columns, 30);
    }

    #[test]
    fn the_loading_view_has_the_shape_of_the_answer() {
        let now = 1_794_455_160.0;
        for (bucket_secs, buckets) in [(3600, 24), (86_400, 7), (86_400, 30), (86_400, 90)] {
            let window = Window::ending(now, bucket_secs, buckets, 0);
            let grid = Grid::of(&window, now);
            let done = [Done {
                server_id: "studio".into(),
                report: ActivityReport {
                    actions: vec![action(window.since, ActorKind::User, Some("mac"), "message", "reply", 1)],
                    ..ActivityReport::default()
                },
            }];
            let answer = view(&done, window, grid, &names(), &[], true);
            let loading = loading(&window, &grid);
            assert!(loading.loading && !answer.loading);
            assert_eq!(loading.starts, answer.starts);
            let labels = |view: &View| view.tiles.iter().map(|tile| tile.label.clone()).collect::<Vec<_>>();
            assert_eq!(labels(&loading), labels(&answer));
            let cells = |heatmap: &Heatmap| {
                heatmap.cells.iter().map(|cell| cell.as_ref().map(|cell| cell.label.clone())).collect::<Vec<_>>()
            };
            assert_eq!(
                (&loading.heatmap.rows, loading.heatmap.columns, loading.heatmap.latest, cells(&loading.heatmap)),
                (&answer.heatmap.rows, answer.heatmap.columns, answer.heatmap.latest, cells(&answer.heatmap))
            );
        }
    }

    #[test]
    fn each_group_of_features_goes_in_the_shorter_column() {
        let use_ = |feature: &str, count: u32| action(0.0, ActorKind::User, Some("mac"), feature, "", count);
        let actions = [
            ["message", "thread.new", "thread.archive", "search", "approval", "file.upload"]
                .map(|feature| use_(feature, 50))
                .to_vec(),
            vec![use_("git.worktree", 30), use_("git.pull", 1)],
            vec![use_("pull_request.merge", 20)],
            vec![use_("git.commit", 5)],
        ]
        .concat();
        let groups = feature_groups(&actions.iter().collect::<Vec<_>>());
        let columns: Vec<_> = groups.iter().map(|group| (group.name.as_str(), group.column)).collect();
        assert_eq!(columns, [("Threads", 0), ("Git", 1), ("Pull requests", 1)]);
    }

    #[test]
    fn a_duration_keeps_its_width_with_every_unit_under_the_first_in_two_digits() {
        assert_eq!(duration(45.0), "45s");
        assert_eq!(duration(7.0 * 60.0 + 20.0), "7m");
        assert_eq!(duration(4.0 * 3_600.0), "4h");
        assert_eq!(duration(4.0 * 3_600.0 + 7.0 * 60.0), "4h 07m");
        assert_eq!(duration(4.0 * 3_600.0 + 17.0 * 60.0), "4h 17m");
        assert_eq!(duration(120.0 * 3_600.0 + 7.0 * 60.0), "120h");
    }

    #[test]
    fn a_chart_of_durations_has_its_lines_where_people_count_time() {
        assert_eq!(duration_ticks(0.0), [0.0, 1.0]);
        assert_eq!(duration_ticks(170.0), [0.0, 60.0, 120.0, 180.0]);
        assert_eq!(duration_ticks(4_000.0), [0.0, 1_800.0, 3_600.0, 5_400.0]);
        assert_eq!(duration_ticks(30.0 * 3_600.0), [0.0, 43_200.0, 86_400.0, 129_600.0]);
    }
}
