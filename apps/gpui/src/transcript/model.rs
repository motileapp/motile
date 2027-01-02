//! The rows of a transcript, kept in step with the core. Rows are made ready to draw on the
//! core's thread (`prepare`), so the main thread only splices them in.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use motile_core::api::{Event, FindFrom, Lit, ScrollAt};
use motile_core::goals::GoalView;
use motile_core::render::agents::AgentState;
use motile_core::render::markdown::{ParaKind, utf16_len};
use motile_core::render::rows::{After, HandoffLabel, MessageAvatar, Row, RowKind, SkillChip, searched_text};

use super::find::Marks;
use super::prose::{self, PreparedProse};
use crate::models::{Activity, AttachedFile};

/// One row of the transcript, with what drawing it needs worked out.
pub struct RowModel {
    pub row: Row,
    /// A prose row's or a thought's blocks.
    pub prose: Option<PreparedProse>,
    /// A code row's colours, by byte range of its code.
    pub code_spans: Option<Vec<(Range<usize>, u32)>>,
}

impl RowModel {
    pub fn new(row: Row) -> Self {
        let prose = match &row.kind {
            RowKind::Prose { prose } | RowKind::Thinking { prose } => Some(prose::prepare(prose)),
            _ => None,
        };
        let code_spans = match &row.kind {
            RowKind::Code { code, spans: Some(spans), .. } => Some(prose::code_spans(code, spans)),
            _ => None,
        };
        Self { row, prose, code_spans }
    }

    pub const PENDING_ID: &str = "pending";

    /// A message on its way to the server. One sent while the agent works will wait for it, so
    /// it shows as it will once the server has it: with the chips of the links and the files it has, and of the
    /// skills and the command its composer showed. `queued` is the model it switches to, if any.
    pub fn pending(
        text: String,
        attachments: Vec<AttachedFile>,
        queued: Option<Option<HandoffLabel>>,
        shown: Vec<SkillChip>,
    ) -> Self {
        let attachments: Vec<motile_core::render::rows::Attached> = attachments
            .into_iter()
            .map(|file| motile_core::render::rows::Attached {
                name: file.name,
                media: file.media,
                video: file.video,
                poster: file.poster,
                file: file.file,
                size: file.size,
            })
            .collect();
        let files: Vec<&str> = attachments.iter().map(|file| file.name.as_str()).collect();
        let mut skills = motile_core::render::rows::message_chips(&text, &[], &files);
        skills.extend(shown);
        skills.sort_by_key(|chip| chip.start);
        let kind = if let Some(switches_to) = queued {
            let (status, sends) = motile_core::render::rows::waits(false, switches_to.is_some(), false);
            RowKind::Queued { text, skills, attachments, status, switches_to, sends, after_own: false }
        } else {
            RowKind::User {
                collapsible: motile_core::render::rows::collapses(&text, &skills),
                text,
                links: Vec::new(),
                skills,
                attachments,
                at: crate::models::now(),
                avatar: MessageAvatar::None,
                sender: Default::default(),
                sender_bot: None,
                work_below: false,
                after_own: false,
                highlights: Vec::new(),
            }
        };
        Self::new(Row {
            id: Self::PENDING_ID.into(),
            item: Self::PENDING_ID.into(),
            nested: false,
            kind,
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        })
    }

    /// The time above the message on its way, which starts a chat's run of messages anew.
    fn pending_time(now: f64) -> Self {
        let label = motile_core::render::clock::chat_time(now, now, &chrono::Local);
        Self::new(Row {
            id: format!("{}/time", Self::PENDING_ID),
            item: Self::PENDING_ID.into(),
            nested: false,
            kind: RowKind::Time { at: now, label },
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        })
    }

    pub fn is_pending(&self) -> bool {
        self.row.id == Self::PENDING_ID
    }

    /// The space the row keeps from the row above it. A reply is cut into rows, and its rows are
    /// as far apart as its paragraphs: a paragraph after another, and a tool row after a
    /// paragraph or before one.
    pub fn above(&self) -> f32 {
        let Some(after) = self.row.after else { return 0. };
        match &self.row.kind {
            RowKind::Prose { prose } => {
                let first_heading =
                    prose.paras.first().is_some_and(|para| matches!(para.kind, ParaKind::Heading { .. }));
                let heading = if first_heading { prose::HEADING_GAP } else { 0. };
                match after {
                    After::Prose | After::Media | After::Work => {
                        prose::LINE_SPACING + prose::BLOCK_GAP - super::rows::PROSE_GAP + heading
                    }
                    After::Table => prose::BLOCK_GAP - super::rows::PROSE_GAP + heading,
                    After::Code => heading,
                }
            }
            RowKind::Tool { .. }
            | RowKind::Thinking { .. }
            | RowKind::Group { .. }
            | RowKind::Fold { .. }
            | RowKind::FoldEnd => match after {
                After::Prose | After::Media => super::rows::AFTER_PROSE,
                _ => 0.,
            },
            _ => 0.,
        }
    }

    pub fn is_user(&self) -> bool {
        matches!(self.row.kind, RowKind::User { .. })
    }

    /// The fold of a chat's running turn, its working line.
    pub fn is_live_fold(&self) -> bool {
        matches!(self.row.kind, RowKind::Fold { live: Some(_), .. })
    }

    pub fn is_queued(&self) -> bool {
        matches!(self.row.kind, RowKind::Queued { .. })
    }

    /// What a message says, as it was written.
    fn message_text(&self) -> Option<&str> {
        match &self.row.kind {
            RowKind::User { text, .. } | RowKind::Queued { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The row is a message the server has: one in the transcript, or one that waits for the agent.
    pub fn is_sent_message(&self) -> bool {
        self.is_user() || self.is_queued()
    }

    /// The row has code that came without highlighting.
    pub fn needs_highlight(&self) -> bool {
        match &self.row.kind {
            RowKind::Code { spans, .. } => spans.is_none(),
            RowKind::Prose { prose } | RowKind::Thinking { prose } => prose
                .paras
                .iter()
                .any(|para| matches!(&para.kind, motile_core::render::markdown::ParaKind::Pre { spans: None, .. })),
            _ => false,
        }
    }

    /// The plain text of the row, for copying a whole reply.
    pub fn plain_text(&self) -> Option<String> {
        match &self.row.kind {
            RowKind::Prose { .. } => self.prose.as_ref().map(|prose| prose.plain.clone()),
            RowKind::Code { language, code, .. } => Some(format!("```{language}\n{code}\n```")),
            _ => None,
        }
    }
}

/// What the core's thread made of a transcript's event.
pub enum Prepared {
    Rows {
        thread_id: String,
        reset: bool,
        start: usize,
        remove: usize,
        rows: Vec<Arc<RowModel>>,
        earlier: bool,
        at: Option<ScrollAt>,
        time_after: Option<f64>,
        loading: bool,
    },
    AgentRows {
        thread_id: String,
        agent_id: String,
        reset: bool,
        start: usize,
        remove: usize,
        rows: Vec<Arc<RowModel>>,
        at: Option<ScrollAt>,
    },
}

/// A message the user wrote, rather than an agent or a bot, sent or queued.
fn is_users_own(row: &Row) -> bool {
    match &row.kind {
        RowKind::User { avatar: MessageAvatar::None, sender, sender_bot: None, .. } => sender.thread_id.is_empty(),
        RowKind::Queued { .. } => true,
        _ => false,
    }
}

/// Makes the rows of an event ready to draw; any other event is handed back as it is.
#[allow(clippy::result_large_err)]
pub fn prepare(event: Event) -> Result<Prepared, Event> {
    match event {
        Event::Rows { thread_id, reset, start, remove, rows, earlier, at, time_after, loading } => Ok(Prepared::Rows {
            thread_id,
            reset,
            start,
            remove,
            rows: rows.into_iter().map(|row| Arc::new(RowModel::new(row))).collect(),
            earlier,
            at,
            time_after,
            loading,
        }),
        Event::AgentRows { thread_id, agent_id, reset, start, remove, rows, at } => Ok(Prepared::AgentRows {
            thread_id,
            agent_id,
            reset,
            start,
            remove,
            rows: rows.into_iter().map(|row| Arc::new(RowModel::new(row))).collect(),
            at,
        }),
        event => Err(event),
    }
}

/// A turn of the open thread that changed files.
#[derive(Clone, PartialEq, Debug)]
pub struct TurnChange {
    /// The item that ended the turn.
    pub id: String,
    pub at: f64,
    pub files: usize,
}

/// An item of the list that shows a transcript.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Item {
    /// The room above the first row, which the list counts as content for its scroll bar.
    Top,
    /// The row of the transcript at that index.
    Row(usize),
    /// The line that says the agent works.
    Working,
    /// The row at that index of the message on its way to the server: it, after the time in a chat.
    Pending(usize),
    /// The way back to the thread whose agent started this one, above the first row or, with
    /// `true`, under the last.
    StartedBy(bool),
    /// What the thread's agent works towards, under the last row and the working line.
    Goal,
    /// The room under the last row for what floats over the transcript's end.
    Bottom,
}

/// What the goal's line comes under, which says how far below it stands.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AboveGoal {
    /// The working line or a turn's end, which keep room under them.
    TurnLine,
    Roomy,
    /// What keeps no room under it, as a chat's bubble.
    Bare,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Key {
    Top,
    Row(String),
    /// Whether the row above keeps the room above the line, and whether a waiting message under it
    /// gave its room up, if one is there: the line's height follows both.
    Working(bool, Option<bool>),
    Pending(usize),
    StartedBy(bool),
    /// All of the goal while the line is open, and what is above it: its height follows both.
    Goal(Option<String>, AboveGoal),
    /// Whether the last row keeps a speaker's gap under it, which the room under it takes in.
    Bottom(bool),
}

/// How long a row that streams in takes to fade in.
pub const FADE: Duration = Duration::from_millis(350);
/// How many pages above the end the viewport has to be for the thread to open there again.
const KEEPS_PLACE_AFTER_PAGES: f32 = 0.5;

/// A row to scroll to: the part of its text and what to light there, and the image or the video
/// it lights.
pub struct Revealing {
    pub row_id: String,
    pub range: Option<[u32; 2]>,
    pub lit: Option<Lit>,
    pub media: Option<String>,
}

/// The rows of the open thread, and the list that shows them: a row for each of them, the line
/// that says the agent works above the messages that wait for it, and the message on its way.
pub struct Transcript {
    pub thread_id: Option<String>,
    /// Shared with the frame that draws them, so that drawing doesn't copy them.
    pub rows: Rc<Vec<Arc<RowModel>>>,
    /// The rows of the message on its way, shown after the core's: the message, with the time
    /// above it when it starts a chat's run of messages anew.
    pub pending: Vec<Arc<RowModel>>,
    /// The long messages and the tool calls the user opened.
    pub expanded: HashSet<String>,
    /// In a chat, when a message sent from then on gets the time above it, as the core says.
    time_after: Option<f64>,
    pub activity: Activity,
    /// The thread has turns before the first row.
    pub earlier: bool,
    /// The thread whose agent started this one.
    pub started_by: Option<String>,
    pub goal: Option<GoalView>,
    pub goal_open: bool,
    /// The thread has caught up with its server. What it had before that is simply there when
    /// the thread opens; only what arrives after it streams in.
    pub live: bool,
    /// The rows shown are another thread's, kept until this one's arrive so the view isn't
    /// empty in between. What is around them stays too, so that they all change in one pass.
    pub keeps_rows: bool,
    /// The rows the thread opens with haven't come.
    pub awaits_rows: bool,
    /// The thread has rows, which its server has yet to send.
    pub loads: bool,
    /// Where the core last kept the thread's place, so that a viewport settling there isn't kept again.
    kept_place: Option<Option<ScrollAt>>,
    /// What the agent of the thread opened does, shown once its rows replace the ones kept.
    opened_activity: Activity,
    pub list: ListState,
    /// Room left under the last row for what floats over the transcript's end.
    pub bottom_inset: f32,
    /// The viewport glides after a reply that streams, which follows the end as the list does.
    pub gliding: bool,
    /// How many times the rows were replaced, which stops a glide that followed the ones before.
    pub resets: u64,
    /// What the list shows, in order.
    pub items: Rc<Vec<Item>>,
    keys: Vec<Key>,
    /// The row that ended the turn the server still reports as running.
    end_of_running_turn: Option<String>,
    /// Rows that just streamed in, which fade in, and when they came.
    fresh: HashMap<String, Instant>,
    /// Prose rows that grew while a reply streamed, and when.
    grown: HashMap<String, Instant>,
    /// The group or fold just clicked, which stays where it is while its rows show at once.
    pub toggled: Option<String>,
    /// Counts up whenever the rows change, so views that keep state about them can tell.
    pub version: u64,
    /// What finding in the thread found, by row.
    pub found: Rc<HashMap<String, Marks>>,
    /// The row to scroll to and what to light there, which the view takes.
    pub revealing: Option<Revealing>,
    /// The row a reveal placed, which stays where it is as rows come in above it, until the user
    /// scrolls, opens a row or goes to either end.
    pub revealed: Option<String>,
    /// The words a quote's chip lit in a row, until they fade, and how many were lit so far.
    lit_words: Option<(String, Marks)>,
    lights: u64,
}

impl Transcript {
    pub fn new() -> Self {
        // Rows are laid out this far past the viewport, as the Mac keeps views for them.
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            thread_id: None,
            rows: Rc::default(),
            pending: Vec::new(),
            expanded: HashSet::new(),
            time_after: None,
            activity: Activity::default(),
            earlier: false,
            started_by: None,
            goal: None,
            goal_open: false,
            live: false,
            keeps_rows: false,
            awaits_rows: false,
            loads: false,
            kept_place: None,
            opened_activity: Activity::default(),
            list,
            bottom_inset: 0.,
            gliding: false,
            resets: 0,
            items: Rc::default(),
            keys: Vec::new(),
            end_of_running_turn: None,
            fresh: HashMap::new(),
            grown: HashMap::new(),
            toggled: None,
            version: 0,
            found: Rc::default(),
            revealing: None,
            revealed: None,
            lit_words: None,
            lights: 0,
        }
    }

    /// Whether what arrives streams in: rows fade in and the view glides after them.
    pub fn animates(&self) -> bool {
        self.live && self.activity.running && !crate::media::native::reduces_motion()
    }

    /// The rows that streamed in and still fade in, and when they came.
    pub fn fresh_rows(&self) -> HashMap<String, Instant> {
        self.fresh.iter().filter(|(_, at)| at.elapsed() < FADE).map(|(id, at)| (id.clone(), *at)).collect()
    }

    /// The prose rows that grew while a reply streamed, and when, while what they grew by fades in.
    pub fn grown_rows(&self) -> HashMap<String, Instant> {
        self.grown.iter().filter(|(_, at)| at.elapsed() < FADE).map(|(id, at)| (id.clone(), *at)).collect()
    }

    /// Whether a time on screen goes on: the turn's, or that of agents that work.
    pub fn ticks(&self) -> bool {
        self.activity.running
            || self.rows.iter().any(|model| match &model.row.kind {
                RowKind::Agent { agent } => {
                    agent.at.is_none() && matches!(agent.state, AgentState::Working | AgentState::Waiting)
                }
                RowKind::Agents { started_at, .. } => started_at.is_some(),
                _ => false,
            })
    }

    /// The open thread's rows are in and there are none.
    pub fn is_empty(&self) -> bool {
        !self.is_loading() && self.rows.is_empty() && self.pending.is_empty()
    }

    /// The thread's rows are still to come.
    pub fn is_loading(&self) -> bool {
        self.awaits_rows || self.loads
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The turns that changed files, the first one first.
    pub fn turns(&self) -> Vec<TurnChange> {
        self.rows
            .iter()
            .filter_map(|model| match &model.row.kind {
                RowKind::Changes { files, at, .. } => {
                    Some(TurnChange { id: model.row.item.clone(), at: *at, files: *files })
                }
                _ => None,
            })
            .collect()
    }

    /// Whether the line that says the agent is at work shows. The row that ends a turn replaces
    /// it right away, a moment before the server says that the agent stopped, unless agents it
    /// started work on.
    pub fn shows_working(&self) -> bool {
        if !self.activity.running || self.activity.out_of_reach || self.shows_live_fold() {
            return false;
        }
        self.activity.agents > 0
            || self.end_of_running_turn.is_none()
            || self.rows.last().map(|row| row.row.id.as_str()) != self.end_of_running_turn.as_deref()
    }

    /// Whether the fold of a chat's running turn is its working line. Only the calls an open one
    /// shows and the messages that wait come after it.
    fn shows_live_fold(&self) -> bool {
        self.rows.iter().rev().find(|row| !row.is_queued() && !row.row.in_fold).is_some_and(|row| row.is_live_fold())
    }

    /// Where the working line goes, counting the message on its way as the last row: above the
    /// messages that wait for the agent, which are the last rows, the one on its way among them.
    /// Without them it goes under every row.
    fn working_index(&self) -> usize {
        let count = self.rows.len() + self.pending.len();
        let queued = |index: usize| match self.rows.get(index) {
            Some(row) => row.is_queued(),
            None => self.pending.get(index - self.rows.len()).is_some_and(|row| row.is_queued()),
        };
        let pending_sent = self.pending.last().is_some_and(|row| !row.is_queued());
        let end = count - if pending_sent { self.pending.len() } else { 0 };
        let mut index = end;
        while index > 0 && queued(index - 1) {
            index -= 1;
        }
        if index == end { count } else { index }
    }

    /// Lays the items out again and has the list measure the ones that changed: those with a
    /// new key, and the rows in `changed`.
    fn sync(&mut self, changed: &HashSet<String>) {
        self.sync_with(changed, false);
    }

    fn model_of(&self, item: &Item) -> Option<&Arc<RowModel>> {
        match item {
            Item::Row(index) => self.rows.get(*index),
            Item::Pending(index) => self.pending.get(*index),
            _ => None,
        }
    }

    fn sync_with(&mut self, changed: &HashSet<String>, pending_changed: bool) {
        let working = self.shows_working().then(|| self.working_index());
        let mut items = vec![Item::Top];
        let mut keys = vec![Key::Top];
        if self.started_by.is_some() && !self.earlier {
            items.push(Item::StartedBy(false));
            keys.push(Key::StartedBy(false));
        }
        items.reserve(self.rows.len() + 3);
        keys.reserve(self.rows.len() + 3);
        for (index, row) in self.rows.iter().enumerate() {
            if working == Some(index) {
                items.push(Item::Working);
                keys.push(Key::Working(false, None));
            }
            items.push(Item::Row(index));
            keys.push(Key::Row(row.row.id.clone()));
        }
        for index in 0..self.pending.len() {
            if working == Some(self.rows.len() + index) {
                items.push(Item::Working);
                keys.push(Key::Working(false, None));
            }
            items.push(Item::Pending(index));
            keys.push(Key::Pending(index));
        }
        if working == Some(self.rows.len() + self.pending.len()) {
            items.push(Item::Working);
            keys.push(Key::Working(false, None));
        }
        if let Some(goal) = &self.goal {
            keys.push(Key::Goal(self.goal_open.then(|| goal.detail.clone()), self.above_goal(items.last())));
            items.push(Item::Goal);
        }
        if self.started_by.is_some() {
            items.push(Item::StartedBy(true));
            keys.push(Key::StartedBy(true));
        }
        for index in (0..items.len()).filter(|index| matches!(items[*index], Item::Working)) {
            let above = index.checked_sub(1).and_then(|above| self.model_of(&items[above]));
            let below = items.get(index + 1).and_then(|item| self.model_of(item));
            keys[index] = Key::Working(
                above.is_some_and(|model| super::rows::keeps_room_below(&model.row)),
                below.filter(|model| model.is_queued()).map(|model| model.row.under_line),
            );
        }
        let last_gap = matches!(items.last(), Some(Item::Row(index)) if self.rows[*index].row.gap_below);
        items.push(Item::Bottom);
        keys.push(Key::Bottom(last_gap));
        let same = |old: &Key, new: &Key| {
            old == new
                && !matches!(new, Key::Row(id) if changed.contains(id))
                && !(pending_changed && matches!(new, Key::Pending(_)))
        };
        let prefix = self.keys.iter().zip(&keys).take_while(|(old, new)| same(old, new)).count();
        let room = self.keys.len().min(keys.len()) - prefix;
        let suffix =
            self.keys.iter().rev().zip(keys.iter().rev()).take(room).take_while(|(old, new)| same(old, new)).count();
        let old_end = self.keys.len() - suffix;
        let new_count = keys.len() - suffix - prefix;
        if old_end > prefix || new_count > 0 {
            let top = self.list.logical_scroll_top();
            self.list.splice(prefix..old_end, new_count);
            // The list goes to the start of a replaced item. One that is still there, as when its
            // code gets its colours, stays where the viewport had it.
            if (prefix..old_end).contains(&top.item_ix)
                && !self.list.is_following_tail()
                && let Some(item_ix) = keys.iter().position(|key| *key == self.keys[top.item_ix])
            {
                self.list.scroll_to(ListOffset { item_ix, ..top });
            }
        }
        self.items = Rc::new(items);
        self.keys = keys;
        self.version += 1;
    }

    /// Starts showing another thread, or none. Its rows follow from the core. With `keeping_rows`
    /// the rows shown stay until they do, so that the view isn't empty in between.
    pub fn begin(&mut self, thread_id: Option<String>, live: bool, keeping_rows: bool) {
        self.thread_id = thread_id;
        self.found = Rc::default();
        self.revealing = None;
        self.revealed = None;
        self.lit_words = None;
        self.pending.clear();
        self.expanded.remove(RowModel::PENDING_ID);
        self.time_after = None;
        self.earlier = false;
        self.live = live;
        self.opened_activity = Activity::default();
        self.kept_place = None;
        self.awaits_rows = keeping_rows;
        self.loads = false;
        self.keeps_rows = keeping_rows && !self.rows.is_empty();
        if self.keeps_rows {
            return;
        }
        self.clear();
    }

    /// The thread's rows take long, or when they `failed` aren't coming: the view lets go of the
    /// ones it kept.
    pub fn drop_kept_rows(&mut self, failed: bool) {
        self.awaits_rows &= !failed;
        if std::mem::take(&mut self.keeps_rows) {
            self.clear();
            self.activity = std::mem::take(&mut self.opened_activity);
        }
    }

    fn clear(&mut self) {
        self.rows = Rc::default();
        self.expanded.clear();
        self.activity = Activity::default();
        self.end_of_running_turn = None;
        self.fresh.clear();
        self.grown.clear();
        self.keys.clear();
        self.items = Rc::default();
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
        self.version += 1;
    }

    /// The message on screen now belongs to a thread; its rows are about to arrive.
    pub fn adopt(&mut self, thread_id: String) {
        self.thread_id = Some(thread_id);
    }

    pub fn set_live(&mut self, live: bool) {
        self.live = live;
        self.loads &= !live;
    }

    /// Where the viewport shows the rows: the first row at or under its top, and how far the top
    /// is below the row's. None while it follows the end.
    pub fn place(&self) -> Option<ScrollAt> {
        if self.gliding || self.list.is_following_tail() {
            return None;
        }
        let top = self.list.logical_scroll_top();
        let (shown, row) = self.items.iter().enumerate().skip(top.item_ix).find_map(|(shown, item)| match item {
            Item::Row(row) => Some((shown, *row)),
            _ => None,
        })?;
        let above: f32 = (top.item_ix..shown)
            .map(|shown| self.list.bounds_for_item(shown).map_or(0., |bounds| f32::from(bounds.size.height)))
            .sum();
        let delta = f32::from(top.offset_in_item) - above;
        Some(ScrollAt { row_id: self.rows[row].row.id.clone(), delta: f64::from(delta) })
    }

    /// How far the viewport's top is below the top of the list, and how far it can go.
    pub fn scroll_offsets(&self) -> (f32, f32) {
        let top = -f32::from(self.list.scroll_px_offset_for_scrollbar().y);
        let end = f32::from(self.list.max_offset_for_scrollbar().y);
        (top, end)
    }

    /// Whether the viewport is far enough above the end for the thread to open there again. The
    /// list counts rows it never measured as no height; those are past the ones it lays out ahead.
    fn is_far_from_end(&self) -> bool {
        let mut below = self.list.logical_scroll_top().item_ix..self.items.len();
        if below.any(|item| self.list.bounds_for_item(item).is_none()) {
            return true;
        }
        let page = f32::from(self.list.viewport_bounds().size.height) - self.bottom_inset;
        let (top, end) = self.scroll_offsets();
        end - top >= page * KEEPS_PLACE_AFTER_PAGES
    }

    /// Where the thread opens again: None, its end, when the viewport isn't far from it. Where it
    /// opened stays, as how far the end is can only be told once the rows below are measured.
    pub fn place_to_keep(&self) -> Option<ScrollAt> {
        let place = self.place()?;
        let opened = self.kept_place.as_ref() == Some(&Some(place.clone()));
        (opened || self.is_far_from_end()).then_some(place)
    }

    /// The thread and where it opens again now that the viewport settled, None at the end, when
    /// that changed since the core last kept it. Not before the thread's own rows are in.
    pub fn settled(&mut self) -> Option<(String, Option<ScrollAt>)> {
        let thread_id = self.thread_id.clone()?;
        if self.awaits_rows || self.rows.is_empty() {
            return None;
        }
        let place = self.place_to_keep();
        if self.kept_place.as_ref() == Some(&place) {
            return None;
        }
        self.kept_place = Some(place.clone());
        Some((thread_id, place))
    }

    /// Where finding starts: the first row that shows below a find bar that covers `cover` of
    /// the viewport's top, and where its first whole line there is in its searched text.
    pub fn find_from(&self, cover: f32) -> Option<FindFrom> {
        let top = self.list.viewport_bounds().top() + px(cover);
        let first = self.list.logical_scroll_top().item_ix;
        let row = (first..self.items.len())
            .map_while(|shown| Some((&self.items[shown], self.list.bounds_for_item(shown)?)))
            .find_map(|(item, bounds)| match item {
                Item::Row(row) if bounds.bottom() > top => Some(*row),
                _ => None,
            })?;
        let row = &self.rows[row].row;
        let offset = crate::ui::rich_text::first_line_below(super::rows::row_key(&row.id), top)
            .or_else(|| searched_text(row).map(|text| utf16_len(&text)))
            .unwrap_or(0);
        Some(FindFrom { row_id: row.id.clone(), offset })
    }

    pub fn set_found(&mut self, found: HashMap<String, Marks>) {
        if *self.found != found {
            self.found = Rc::new(found);
        }
    }

    /// What finding found, by row, and else the words a quote's chip lit.
    pub fn marks(&self) -> Rc<HashMap<String, Marks>> {
        let lit = self.lit_words.as_ref().filter(|(row_id, _)| !self.found.contains_key(row_id));
        let Some((row_id, marks)) = lit else { return self.found.clone() };
        let mut marks_by_row = (*self.found).clone();
        marks_by_row.insert(row_id.clone(), marks.clone());
        Rc::new(marks_by_row)
    }

    /// Scrolls to the row, and with `Lit::Range` lights that part of its text as finding lights its
    /// current match, or with `Lit::Media` the image or the video `media`. Says which
    /// light it is, for `unlight`.
    pub fn reveal(&mut self, row_id: String, range: Option<[u32; 2]>, lit: Option<Lit>, media: Option<String>) -> u64 {
        if let (Some(Lit::Range), Some(range)) = (lit, range) {
            self.lights += 1;
            self.lit_words = Some((row_id.clone(), Marks { ranges: vec![range], current: Some(0) }));
        }
        self.revealing = Some(Revealing { row_id, range, lit, media });
        self.revealed = None;
        self.lights
    }

    /// Puts out the words a quote's chip lit, unless others were lit since. Whether it did.
    pub fn unlight(&mut self, lights: u64) -> bool {
        if self.lights != lights || self.lit_words.is_none() {
            return false;
        }
        self.lit_words = None;
        true
    }

    /// The list's item that shows the row.
    pub fn item_of(&self, row_id: &str) -> Option<usize> {
        let row = self.row_index(row_id)?;
        self.items.iter().position(|item| *item == Item::Row(row))
    }

    /// The list's first and last items that show the rows of the reply that starts at the row.
    pub fn reply_items(&self, row_id: &str) -> Option<(usize, usize)> {
        let first = self.row_index(row_id)?;
        let item = &self.rows[first].row.item;
        let run = first..first + self.rows[first..].iter().take_while(|model| model.row.item == *item).count();
        let mut shown = self.items.iter().enumerate().filter_map(|(index, shown)| match shown {
            Item::Row(row) if run.contains(row) => Some(index),
            _ => None,
        });
        let start = shown.next()?;
        Some((start, shown.next_back().unwrap_or(start)))
    }

    /// Puts the viewport at the place, or at the end when its row isn't among the rows.
    fn show(&mut self, at: Option<ScrollAt>) {
        self.list.set_follow_mode(FollowMode::Tail);
        let shown = at.as_ref().and_then(|at| {
            self.items.iter().position(|item| matches!(item, Item::Row(row) if self.rows[*row].row.id == at.row_id))
        });
        let (Some(at), Some(shown)) = (at, shown) else {
            self.list.scroll_to_end();
            return;
        };
        let delta = at.delta as f32;
        self.list.scroll_to(ListOffset { item_ix: shown, offset_in_item: px(delta.max(0.)) });
        if delta < 0. {
            self.list.scroll_by(px(delta));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        reset: bool,
        start: usize,
        remove: usize,
        rows: Vec<Arc<RowModel>>,
        earlier: bool,
        at: Option<ScrollAt>,
        time_after: Option<f64>,
    ) {
        // A thread opens with a reset: what comes before it was sent while it was last open.
        if self.awaits_rows && !reset {
            return;
        }
        self.awaits_rows = false;
        self.loads &= !reset && rows.is_empty();
        self.earlier = earlier;
        self.time_after = time_after;
        // The server has the message now, so the copy shown while it travelled goes. Rows put in
        // front are earlier turns.
        let in_front = !reset && start == 0 && remove == 0 && !self.rows.is_empty();
        let sent = !self.pending.is_empty() && !in_front && rows.iter().any(|row| row.is_sent_message());
        // The rows of a new thread come around its first message, which stays where the user reads it.
        let comes_around =
            reset && !self.keeps_rows && self.rows.is_empty() && self.expanded.contains(RowModel::PENDING_ID);
        let mut kept_open = false;
        if sent {
            kept_open = self.keep_pending_open(&rows);
            self.pending.clear();
        }
        let changed: HashSet<String> = rows.iter().map(|row| row.row.id.clone()).collect();
        if comes_around {
            self.kept_place = Some(at);
        } else if reset {
            if rows.is_empty() {
                let shown: HashSet<&str> = match self.keeps_rows {
                    true => HashSet::new(),
                    false => self.rows.iter().chain(&self.pending).map(|row| row.row.id.as_str()).collect(),
                };
                self.expanded.retain(|id| shown.contains(id.split("/part/").next().unwrap_or_default()));
            }
            if std::mem::take(&mut self.keeps_rows) {
                self.activity = std::mem::take(&mut self.opened_activity);
            }
            self.rows = Rc::new(rows);
            self.resets += 1;
            self.revealed = None;
            self.end_of_running_turn = None;
            self.fresh.clear();
            self.grown.clear();
            self.keys.clear();
            self.list.reset(0);
            self.sync(&changed);
            self.kept_place = Some(at.clone());
            self.show(at);
            return;
        }
        if start + remove > self.rows.len() {
            return;
        }
        // The rows around the clicked one can change with it, as a reply above a fold does; it
        // stays where it was all the same. So does a revealed row as the turns above it load.
        let opening = self.toggled.take_if(|id| rows.iter().any(|row| row.row.id == *id));
        if self.gliding || self.list.is_following_tail() {
            self.revealed = None;
        }
        let held = opening.clone().or_else(|| self.revealed.clone()).and_then(|id| {
            let top = self.list.bounds_for_item(self.item_of(&id)?)?.top() - self.list.viewport_bounds().top();
            Some((id, top))
        });
        if self.animates() && opening.is_none() {
            self.mark_fresh(start, remove, &rows);
        }
        Rc::make_mut(&mut self.rows).splice(start..start + remove, rows);
        if self.activity.running
            && let Some(last) = self.rows.last()
            && matches!(last.row.kind, RowKind::TurnEnd { .. })
            && changed.contains(&last.row.id)
        {
            self.end_of_running_turn = Some(last.row.id.clone());
        }
        self.sync(&changed);
        if kept_open && self.list.is_following_tail() {
            self.list.scroll_to_end();
        }
        if let Some((id, top)) = held
            && let Some(item) = self.item_of(&id)
        {
            self.list.scroll_to_item_at(item, top);
        }
    }

    /// The message on its way that the user opened is open, and in the same place, as the row the
    /// server has it as. Whether there was one.
    fn keep_pending_open(&mut self, rows: &[Arc<RowModel>]) -> bool {
        if !self.expanded.remove(RowModel::PENDING_ID) {
            return false;
        }
        let text = self.pending.last().and_then(|row| row.message_text());
        let Some(sent) = rows.iter().rfind(|row| row.is_sent_message() && row.message_text() == text) else {
            return false;
        };
        self.expanded.insert(sent.row.id.clone());
        let pending = Key::Pending(self.pending.len() - 1);
        if let Some(key) = self.keys.iter_mut().find(|key| **key == pending) {
            *key = Key::Row(sent.row.id.clone());
        }
        true
    }

    /// Notes the rows that streamed in and the prose that grew, which fade in. A member's bubbles
    /// that take the place of its line show at once, as the line did.
    fn mark_fresh(&mut self, start: usize, remove: usize, rows: &[Arc<RowModel>]) {
        let now = Instant::now();
        self.fresh.retain(|_, at| at.elapsed() < FADE);
        self.grown.retain(|_, at| at.elapsed() < FADE);
        let old = &self.rows[start..start + remove];
        let known: HashSet<&str> = old.iter().map(|row| row.row.id.as_str()).collect();
        let kept: HashSet<&str> = rows.iter().map(|row| row.row.id.as_str()).collect();
        let replaced: HashSet<&str> = old
            .iter()
            .filter(|row| !kept.contains(row.row.id.as_str()))
            .filter_map(|row| match &row.row.kind {
                RowKind::Member { bot_id, .. } => Some(bot_id.as_str()),
                _ => None,
            })
            .collect();
        let replaces_line = |row: &RowModel| {
            let member = row.row.bubble.as_ref().and_then(|bubble| bubble.member.as_ref());
            member.is_some_and(|member| replaced.contains(member.bot_id.as_str()))
        };
        for row in rows {
            if !known.contains(row.row.id.as_str()) {
                if !row.is_sent_message() && !replaces_line(row) {
                    self.fresh.insert(row.row.id.clone(), now);
                }
            } else if row.prose.is_some() {
                self.grown.insert(row.row.id.clone(), now);
            }
        }
    }

    /// Shows the message on its way, or takes it away again. In a chat it comes under the time as
    /// it will once the server has it, so that the time doesn't push it up then. A queued message
    /// waits under the work, without one.
    pub fn set_pending(&mut self, pending: Option<RowModel>) {
        let text = |row: Option<&RowModel>| row.and_then(RowModel::message_text).map(str::to_string);
        if text(pending.as_ref()) != text(self.pending.last().map(Arc::as_ref)) {
            self.expanded.remove(RowModel::PENDING_ID);
        }
        self.pending.clear();
        if let Some(mut message) = pending {
            let now = crate::models::now();
            if message.is_user() && self.time_after.is_some_and(|after| now >= after) {
                self.pending.push(Arc::new(RowModel::pending_time(now)));
                // Right under the time, it keeps no gap above it, as the core's row won't.
                message.row.under_line = true;
            } else if (message.is_user() || message.is_queued())
                && self.time_after.is_some()
                && self.rows.last().is_some_and(|last| super::rows::keeps_room_below(&last.row))
            {
                // So it does under the end of a turn's work or a line, which keep the room above it.
                message.row.under_line = true;
            } else if let RowKind::User { after_own, .. } | RowKind::Queued { after_own, .. } = &mut message.row.kind
                && self.rows.last().is_some_and(|last| is_users_own(&last.row))
            {
                *after_own = true;
            }
            self.pending.push(Arc::new(message));
        }
        self.sync_with(&HashSet::new(), true);
        if !self.pending.is_empty() {
            self.revealed = None;
            self.list.scroll_to_end();
        }
    }

    pub fn set_activity(&mut self, activity: Activity) {
        if self.keeps_rows {
            self.opened_activity = activity;
            return;
        }
        if !activity.running || activity.started_at != self.activity.started_at {
            self.end_of_running_turn = None;
        }
        self.activity = activity;
        self.sync(&HashSet::new());
    }

    pub fn set_spans(&mut self, row_id: &str, spans: motile_core::render::highlight::Spans) {
        let Some(index) = self.rows.iter().rposition(|model| model.row.id == row_id) else { return };
        let RowKind::Code { language, code, .. } = &self.rows[index].row.kind else { return };
        let mut row = self.rows[index].row.clone();
        row.kind = RowKind::Code { language: language.clone(), code: code.clone(), spans: Some(spans) };
        Rc::make_mut(&mut self.rows)[index] = Arc::new(RowModel::new(row));
        let mut changed = HashSet::new();
        changed.insert(row_id.to_string());
        self.sync(&changed);
    }

    /// Applies a program's patch to its row, wherever the row is.
    pub fn patch_ui(&mut self, row_id: &str, ops: &[motile_core::render::openui::UiOp]) {
        let Some(index) = self.rows.iter().rposition(|model| model.row.id == row_id) else { return };
        let mut row = self.rows[index].row.clone();
        let RowKind::Ui { ui } = &mut row.kind else { return };
        super::openui::patch::apply(&mut ui.tree, &mut ui.errors, ops);
        Rc::make_mut(&mut self.rows)[index] = Arc::new(RowModel::new(row));
        let mut changed = HashSet::new();
        changed.insert(row_id.to_string());
        self.sync(&changed);
    }

    /// Has the list measure the room above the first row again, which changed.
    pub fn top_changed(&self) {
        if self.items.is_empty() {
            return;
        }
        self.list.splice(0..1, 1);
    }

    /// Changes the room under the last row, which the list measures again.
    pub fn set_bottom_inset(&mut self, inset: f32) {
        self.bottom_inset = inset;
        let Some(last) = self.items.len().checked_sub(1) else { return };
        self.list.splice(last..last + 1, 1);
    }

    /// Names the thread whose agent started this one, which the list leads back to.
    pub fn set_started_by(&mut self, started_by: Option<String>) {
        if self.keeps_rows || self.started_by == started_by {
            return;
        }
        self.started_by = started_by;
        self.sync(&HashSet::new());
    }

    /// Shows what the thread's agent works towards, closed when it is another goal.
    pub fn set_goal(&mut self, goal: Option<GoalView>) {
        if self.keeps_rows || self.goal == goal {
            return;
        }
        let detail = |goal: &Option<GoalView>| goal.as_ref().map(|goal| goal.detail.clone());
        self.goal_open &= detail(&self.goal) == detail(&goal);
        self.goal = goal;
        self.sync(&HashSet::new());
    }

    pub fn toggle_goal(&mut self) {
        self.goal_open = !self.goal_open;
        self.sync(&HashSet::new());
    }

    pub fn above_goal(&self, item: Option<&Item>) -> AboveGoal {
        if matches!(item, Some(Item::Working)) {
            return AboveGoal::TurnLine;
        }
        match item.and_then(|item| self.model_of(item)) {
            Some(model) if matches!(model.row.kind, RowKind::TurnEnd { .. }) => AboveGoal::TurnLine,
            Some(model) if !self.shows_working() && !super::rows::keeps_room_below(&model.row) => AboveGoal::Bare,
            _ => AboveGoal::Roomy,
        }
    }

    pub fn row_index(&self, row_id: &str) -> Option<usize> {
        self.rows.iter().position(|model| model.row.id == row_id)
    }

    /// The row whose time and copy button the pointer over the item reveals: the message or the
    /// fold under it, or the end of the reply under it.
    pub fn meta_row(&self, item: &Item) -> Option<String> {
        let index = match item {
            Item::Row(index) => *index,
            Item::Pending(index) => {
                return self.pending.get(*index).filter(|row| row.is_user()).map(|row| row.row.id.clone());
            }
            Item::Working | Item::Goal | Item::Top | Item::Bottom | Item::StartedBy(_) => return None,
        };
        let under = self.rows.get(index)?;
        if under.is_user() || matches!(under.row.kind, RowKind::Fold { .. }) {
            return Some(under.row.id.clone());
        }
        for row in &self.rows[index..] {
            if row.is_user() {
                return None;
            }
            if matches!(row.row.kind, RowKind::TurnEnd { .. }) {
                return Some(row.row.id.clone());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use motile_core::render::rows::Live;
    use motile_protocol::wire::{Goal, GoalState};

    use super::*;

    fn message(queued: bool) -> Option<RowModel> {
        Some(RowModel::pending("Hi".into(), Vec::new(), queued.then_some(None), Vec::new()))
    }

    fn time_after(transcript: &mut Transcript, after: Option<f64>) {
        transcript.apply(true, 0, 0, Vec::new(), false, None, after);
    }

    fn shown(transcript: &Transcript) -> Vec<String> {
        transcript.pending.iter().map(|row| row.row.id.clone()).collect()
    }

    #[test]
    fn a_chat_shows_the_time_above_a_message_on_its_way_when_it_will_have_one() {
        let mut transcript = Transcript::new();
        time_after(&mut transcript, Some(0.));
        transcript.set_pending(message(false));
        assert_eq!(shown(&transcript), ["pending/time", "pending"]);
        assert!(matches!(&transcript.pending[0].row.kind, RowKind::Time { label, .. } if label.starts_with("Today ")));
        assert_eq!(transcript.items[1..3], [Item::Pending(0), Item::Pending(1)]);
        assert!(transcript.pending[1].row.under_line, "under the time it keeps no gap, as the core's row won't");

        transcript.set_pending(None);
        assert!(transcript.pending.is_empty() && transcript.is_empty());
    }

    #[test]
    fn a_message_on_its_way_has_no_time_above_it_when_it_wont_or_waits() {
        let mut transcript = Transcript::new();
        time_after(&mut transcript, None);
        transcript.set_pending(message(false));
        assert_eq!(shown(&transcript), ["pending"]);

        time_after(&mut transcript, Some(crate::models::now() + 3600.));
        transcript.set_pending(message(false));
        assert_eq!(shown(&transcript), ["pending"]);

        time_after(&mut transcript, Some(0.));
        transcript.set_pending(message(true));
        assert_eq!(shown(&transcript), ["pending"]);
    }

    #[test]
    fn the_working_line_goes_under_a_message_on_its_way_and_its_time() {
        let mut transcript = Transcript::new();
        time_after(&mut transcript, Some(0.));
        transcript.set_activity(Activity { running: true, started_at: Some(1.), ..Activity::default() });
        transcript.set_pending(message(false));
        assert_eq!(transcript.items[1..4], [Item::Pending(0), Item::Pending(1), Item::Working]);
    }

    #[test]
    fn the_fold_of_a_chats_running_turn_is_its_working_line() {
        let row = |kind: RowKind, in_fold: bool| {
            let mut model = RowModel::pending("Hi".into(), Vec::new(), None, Vec::new());
            (model.row.kind, model.row.in_fold) = (kind, in_fold);
            Arc::new(model)
        };
        let fold = |live: Option<Live>| RowKind::Fold { duration_ms: None, stopped: false, open: true, at: 1., live };
        let shows_working = |live: Option<Live>| {
            let mut transcript = Transcript::new();
            transcript.set_activity(Activity { running: true, started_at: Some(1.), ..Activity::default() });
            let rows = vec![row(fold(live), false), row(RowKind::FoldEnd, true)];
            transcript.apply(true, 0, 0, rows, false, None, None);
            transcript.shows_working()
        };
        assert!(!shows_working(Some(Live::default())), "the fold over the calls it shows says it");
        assert!(shows_working(None), "a finished turn's fold doesn't");
    }

    #[test]
    fn the_goal_goes_under_the_working_line_and_closes_when_it_is_another() {
        let goal = |text: &str| {
            let goal = Goal { text: text.into(), state: GoalState::Active, reason: None };
            Some(motile_core::goals::view(&goal, &Default::default(), true, false))
        };
        let mut transcript = Transcript::new();
        transcript.set_activity(Activity { running: true, started_at: Some(1.), ..Activity::default() });
        transcript.set_pending(message(false));
        transcript.set_goal(goal("every test passes"));
        assert_eq!(transcript.items[1..], [Item::Pending(0), Item::Working, Item::Goal, Item::Bottom]);
        assert_eq!(transcript.above_goal(Some(&Item::Working)), AboveGoal::TurnLine);

        transcript.toggle_goal();
        assert!(transcript.goal_open);
        transcript.set_goal(goal("the build is green"));
        assert!(!transcript.goal_open, "another goal");
        transcript.set_goal(None);
        assert_eq!(transcript.items[1..], [Item::Pending(0), Item::Working, Item::Bottom]);
    }

    #[test]
    fn a_place_is_kept_only_once_the_threads_own_rows_are_in_and_only_when_it_changed() {
        let mut transcript = Transcript::new();
        transcript.begin(Some("t".into()), false, false);
        assert_eq!(transcript.settled(), None, "no rows yet");

        let row = Arc::new(RowModel::pending("Hi".into(), Vec::new(), None, Vec::new()));
        transcript.apply(true, 0, 0, vec![row], false, None, None);
        assert_eq!(transcript.settled(), None, "it opened at the end, which the core knows");

        transcript.begin(Some("u".into()), false, true);
        assert_eq!(transcript.settled(), None, "the rows shown are still t's");

        transcript.drop_kept_rows(false);
        assert!(transcript.rows.is_empty() && !transcript.is_empty(), "u loads, and may have rows");
        assert_eq!(transcript.settled(), None, "u's rows aren't in");
        let row = Arc::new(RowModel::pending("Yo".into(), Vec::new(), None, Vec::new()));
        transcript.apply(true, 0, 0, vec![row], false, Some(ScrollAt { row_id: "gone".into(), delta: 0. }), None);
        assert_eq!(transcript.settled(), Some(("u".into(), None)), "back at the end, after opening above it");
        assert_eq!(transcript.settled(), None);
    }

    #[test]
    fn a_row_replaced_at_the_viewports_top_stays_where_it_was_until_it_goes() {
        let row = |id: &str| {
            let mut row = RowModel::pending("Hi".into(), Vec::new(), None, Vec::new());
            row.row.id = id.into();
            Arc::new(row)
        };
        let mut transcript = Transcript::new();
        transcript.begin(Some("t".into()), false, false);
        let at = Some(ScrollAt { row_id: "b".into(), delta: 222. });
        transcript.apply(true, 0, 0, vec![row("a"), row("b"), row("c")], false, at.clone(), None);
        assert_eq!(transcript.place(), at);

        transcript.apply(false, 1, 1, vec![row("b")], false, None, None);
        assert_eq!(transcript.place(), at, "its code got its colours");
        transcript.apply(false, 0, 2, vec![row("z"), row("a"), row("b")], false, None, None);
        assert_eq!(transcript.place(), at, "it changed with a row above it");
        transcript.apply(false, 2, 1, vec![row("d")], false, None, None);
        assert_eq!(transcript.place(), Some(ScrollAt { row_id: "d".into(), delta: 0. }));
    }

    #[test]
    fn a_message_opened_on_its_way_stays_open_where_it_is_once_the_server_has_it() {
        let said = |id: &str, text: &str| {
            let mut row = RowModel::pending(text.into(), Vec::new(), None, Vec::new());
            row.row.id = id.into();
            Arc::new(row)
        };
        let long = "A long message. ".repeat(60);
        // A new thread's rows come after it opens, a new thread opens with its rows, the thread is open already.
        for landing in [[true, false].as_slice(), &[true], &[false]] {
            for at_end in [true, false] {
                let mut transcript = Transcript::new();
                transcript.begin(None, false, false);
                transcript.set_pending(Some(RowModel::pending(long.clone(), Vec::new(), None, Vec::new())));
                transcript.expanded.insert(RowModel::PENDING_ID.into());
                if !at_end {
                    transcript.list.scroll_to(ListOffset { item_ix: 1, offset_in_item: px(222.) });
                }
                transcript.adopt("t".into());
                for (step, reset) in landing.iter().enumerate() {
                    let rows = if step + 1 == landing.len() { vec![said("sent/0", &long)] } else { Vec::new() };
                    transcript.apply(*reset, 0, 0, rows, false, None, None);
                }
                assert_eq!(transcript.expanded, HashSet::from(["sent/0".to_string()]));
                let place = (!at_end).then(|| ScrollAt { row_id: "sent/0".into(), delta: 222. });
                assert_eq!(transcript.place(), place);
                if at_end {
                    assert_eq!(transcript.list.logical_scroll_top().item_ix, transcript.items.len());
                }
            }
        }
    }

    #[test]
    fn only_what_the_user_opened_in_the_thread_is_open() {
        let row = |id: &str| {
            let mut row = RowModel::pending("Hi".into(), Vec::new(), None, Vec::new());
            row.row.id = id.into();
            Arc::new(row)
        };
        let mut transcript = Transcript::new();
        transcript.begin(Some("t".into()), false, false);
        transcript.set_pending(message(false));
        transcript.expanded.insert(RowModel::PENDING_ID.into());
        transcript.set_pending(Some(RowModel::pending("Yo".into(), Vec::new(), None, Vec::new())));
        assert!(transcript.expanded.is_empty(), "another message is on its way");
        transcript.expanded.insert(RowModel::PENDING_ID.into());
        transcript.apply(true, 0, 0, vec![row("a")], false, None, None);
        assert!(transcript.expanded.is_empty(), "another message came");

        transcript.expanded.insert("a".into());
        transcript.apply(true, 0, 0, Vec::new(), false, None, None);
        transcript.apply(false, 0, 0, vec![row("a")], false, None, None);
        assert!(transcript.expanded.contains("a"), "the server sent the thread anew");
        transcript.begin(Some("u".into()), false, true);
        transcript.apply(true, 0, 0, Vec::new(), false, None, None);
        assert!(transcript.expanded.is_empty(), "another thread opened");
    }

    #[test]
    fn a_thread_whose_server_has_yet_to_send_its_rows_loads_until_they_come_or_there_are_none() {
        let mut transcript = Transcript::new();
        let open = |transcript: &mut Transcript| {
            transcript.begin(Some("t".into()), false, true);
            transcript.apply(true, 0, 0, Vec::new(), false, None, None);
            transcript.loads = true;
            assert!(transcript.is_loading() && !transcript.is_empty());
        };
        open(&mut transcript);
        let row = Arc::new(RowModel::pending("Hi".into(), Vec::new(), None, Vec::new()));
        transcript.apply(false, 0, 0, vec![row], false, None, None);
        assert!(!transcript.is_loading());

        open(&mut transcript);
        transcript.set_live(true);
        assert!(!transcript.is_loading() && transcript.is_empty());
    }
}
