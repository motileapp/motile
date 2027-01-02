//! The transcript: a column of rows of which only the ones on screen are laid out. It follows
//! the end as the thread grows, gliding after a reply that streams, asks for earlier turns as it
//! nears the first row, and lets go of the turns far above while it rests on the end.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{ScrollBounce, ScrollbarHandle, TextSelection};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::{Command, Lit};
use motile_core::goals::GoalView;

use motile_core::render::rows::{ChipMember, RowKind};
use motile_protocol::wire::ToolStatus;

use super::model::{FADE, Item, Revealing, RowModel, Transcript};
use super::rows::{self, META_FADE, RowContext};
use super::selection_bar::{Release, WithSelectionBar};
use super::sender::AVATAR_FACE;
use crate::store::find::LIT_FOR;
use crate::store::gallery::Finding;
use crate::store::highlights::HighlightChange;
use crate::store::{ComposerScope, Store};
use crate::theme::{self, ControlSize, Radius, colors};
use crate::ui::jump_button::{JUMP_BUTTON_GAP, jump_button};
use crate::ui::selection_bar::{SelectionAction, SelectionBar};

/// Room above the first row, which the transcript fades out in.
pub const TOP_PADDING: f32 = 20.;
/// How close to the end the viewport has to be to go to the end when the room under the rows grows.
const NEAR_END: f32 = 80.;
/// How long the rows still glide after the user's scroll last moved them: its events come every
/// frame while they do.
const GLIDE_FRAMES: Duration = Duration::from_millis(100);
/// How long the viewport rests before where it settled is kept for the next launch.
const PLACE_SETTLES: Duration = Duration::from_millis(500);

pub struct TranscriptView {
    store: Entity<Store>,
    model: Entity<Transcript>,
    /// This transcript is the one of an agent the thread started, shown in the thread's place.
    agent: bool,
    /// This transcript is the one of a side chat, shown in the right panel beside its parent.
    side_chat: bool,
    /// It shows in the right panel: a side chat, or a bot's chat beside its page.
    in_panel: bool,
    /// The gap rows and cut tool calls asked for, each once.
    fetched: HashSet<String>,
    /// The rows went: the cut tool calls open among those that come are asked for again.
    requested_highlight: HashSet<String>,
    /// The rows that came into view needing highlighting, to ask for after the frame.
    needs_highlight: Rc<RefCell<Vec<String>>>,
    /// The rows the list drew in the frame, told to the core after it when they changed.
    drawn: Rc<RefCell<Drawn>>,
    in_view: HashSet<String>,
    copied: Option<String>,
    copied_task: Option<Task<()>>,
    /// The item of the list the pointer is over, whose message or reply shows its time and copy
    /// button.
    hovered: Option<Item>,
    /// The rows whose time and copy button are fading in or out, and when they set out.
    meta_fades: HashMap<String, (bool, Instant)>,
    /// Whether earlier turns are asked for, or turns far above let go of, until the core answers.
    loading_earlier: bool,
    /// Whether the way to the top waits for every earlier turn before it goes there.
    loading_start: bool,
    /// The way back at the top of the list is in sight, so the one at the end leaves its room empty.
    top_in_sight: bool,
    trimming: bool,
    /// The room asked for under the last row, for what floats over the transcript's end. It waits
    /// while the rows of the thread open before are kept.
    wanted_bottom_inset: f32,
    /// Room above the first row for the find bar, so that it scrolls clear of the bar.
    find_cover: f32,
    /// The rows changed: once they are laid out, whether to ask for earlier turns or let go of
    /// the ones far above is looked at again.
    measures_after_layout: bool,
    /// Moves the viewport to the end with every frame while a reply streams.
    glide: Option<Task<()>>,
    /// The model's resets the glide knows of.
    resets: u64,
    /// Where the user's last scroll left the viewport's top, and when it last moved it.
    scrolled: (f32, Option<Instant>),
    /// Waits for the viewport to rest before keeping where it is.
    place_settling: bool,
    /// The match of finding in the thread being scrolled to.
    revealing: Option<Reveal>,
    /// The first row of the reply a reply's chip outlined, and since when, until it has faded.
    outlined: Option<(String, Instant)>,
    /// The image or the video Show in Chat lit, until its ring is gone.
    lit_media: Option<LitMedia>,
    /// What a selection of a reply can do, over it, and where it was drawn last.
    selection_bar: Option<Selected>,
    /// Where the button went down for the first of a row of clicks.
    pressed_at: Rc<Cell<Option<Point<Pixels>>>>,
    selection_bar_placed: Rc<Cell<Option<Bounds<Pixels>>>>,
    _ticks: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl TranscriptView {
    pub fn new(store: Entity<Store>, model: Entity<Transcript>, agent: bool, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&model, |this, model, cx| {
            let resets = model.read(cx).resets;
            if this.resets != resets {
                this.resets = resets;
                this.set_glide(None, cx);
                this.selection_bar = None;
                this.lit_media = None;
                this.fetched.retain(|id| !id.starts_with("gap/"));
                this.loading_earlier = false;
                this.loading_start = false;
            }
            let shown = model.read(cx);
            this.fetched.retain(|id| !id.starts_with("gap/") || shown.row_index(id).is_some());
            if shown.rows.is_empty() {
                this.lit_media = None;
                this.fetched.clear();
                this.hovered = None;
                this.meta_fades.clear();
                this.requested_highlight.clear();
                this.loading_earlier = false;
                this.loading_start = false;
                this.trimming = false;
                this.set_glide(None, cx);
            }
            for row_id in model.read(cx).expanded.clone() {
                this.complete(&row_id, cx);
            }
            this.follow_stream(cx);
            this.measures_after_layout = true;
            cx.notify();
        })];
        model.update(cx, |model, _| model.expanded.clear());
        // The times of what runs go on, once a second.
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(ticks) = this.read_with(cx, |this, cx| this.model.read(cx).ticks()) else { break };
                if ticks && this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let view = Self {
            store,
            model,
            agent,
            side_chat: false,
            in_panel: false,
            fetched: HashSet::new(),
            requested_highlight: HashSet::new(),
            needs_highlight: Rc::default(),
            drawn: Rc::default(),
            in_view: HashSet::new(),
            copied: None,
            copied_task: None,
            hovered: None,
            meta_fades: HashMap::new(),
            loading_earlier: false,
            loading_start: false,
            top_in_sight: false,
            trimming: false,
            wanted_bottom_inset: 0.,
            find_cover: 0.,
            measures_after_layout: false,
            glide: None,
            resets: 0,
            scrolled: (0., None),
            place_settling: false,
            revealing: None,
            outlined: None,
            lit_media: None,
            selection_bar: None,
            pressed_at: Rc::default(),
            selection_bar_placed: Rc::default(),
            _ticks: ticks,
            _subscriptions: subscriptions,
        };
        view.watch_scroll(cx);
        view
    }

    /// A scroll by the user takes the viewport from the glide, and may bring the first row near or
    /// leave many rows far above.
    fn watch_scroll(&self, cx: &mut Context<Self>) {
        let list = self.model.read(cx).list.clone();
        let view = cx.entity().downgrade();
        list.set_scroll_handler(move |event, _, cx| {
            let view = view.clone();
            let top_in_sight = event.visible_range.start <= 1;
            cx.defer(move |cx| {
                let _ = view.update(cx, |view, cx| {
                    if view.top_in_sight != top_in_sight {
                        view.top_in_sight = top_in_sight;
                        cx.notify();
                    }
                    view.set_glide(None, cx);
                    view.let_revealed_go(cx);
                    let top = view.scroll_offsets(cx).0;
                    if top != view.scrolled.0 {
                        view.scrolled = (top, Some(Instant::now()));
                    }
                    view.load_earlier_if_near(cx);
                    view.trim_earlier_if_far(cx);
                    view.place_moved(cx);
                });
            });
        });
    }

    /// Has the core keep where the open thread's viewport settled, a moment after it moved, so that
    /// the thread opens there again, after a launch too. Nothing while it follows the end.
    fn place_moved(&mut self, cx: &mut Context<Self>) {
        if self.agent || self.side_chat || self.place_settling {
            return;
        }
        self.place_settling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PLACE_SETTLES).await;
                let Ok(settled) = this.update(cx, |this, cx| {
                    if this.scrolled.1.is_some_and(|at| at.elapsed() < PLACE_SETTLES) {
                        return false;
                    }
                    this.place_settling = false;
                    this.keep_settled_place(cx);
                    true
                }) else {
                    break;
                };
                if settled {
                    break;
                }
            }
        })
        .detach();
    }

    fn keep_settled_place(&mut self, cx: &mut Context<Self>) {
        let Some((thread_id, at)) = self.model.update(cx, |model, _| model.settled()) else { return };
        self.store.update(cx, |store, _| store.send(Command::KeepPlace { thread_id, agent_id: None, at }));
    }

    /// Room above the first row, which the transcript fades out in: less in the panel, as its
    /// composer has.
    fn top_padding(&self) -> f32 {
        if self.side_chat || self.in_panel { theme::PANEL_COMPOSER_PADDING } else { TOP_PADDING }
    }

    /// How far the rows keep from the sides: in the panel, as far in from its composer as the
    /// thread's are.
    fn side_padding(&self) -> f32 {
        if self.side_chat || self.in_panel {
            theme::PANEL_COMPOSER_PADDING + theme::COMPOSER_REACH
        } else {
            theme::CONTENT_PADDING
        }
    }

    pub fn set_in_panel(&mut self, in_panel: bool, cx: &mut Context<Self>) {
        if self.in_panel != in_panel {
            self.in_panel = in_panel;
            cx.notify();
        }
    }

    /// The transcript of a side chat, which no find bar covers and no way back leads from.
    pub fn of_side_chat(mut self) -> Self {
        self.side_chat = true;
        self
    }

    /// Whether the user's scroll still moves the rows, so that a press on them catches it.
    pub fn glides(&self) -> bool {
        self.scrolled.1.is_some_and(|at| at.elapsed() < GLIDE_FRAMES)
    }

    fn list(&self, cx: &App) -> ListState {
        self.model.read(cx).list.clone()
    }

    fn viewport_height(&self, cx: &App) -> f32 {
        f32::from(self.list(cx).viewport_bounds().size.height)
    }

    /// How far the viewport's top is below the top of the list, and how far it can go.
    fn scroll_offsets(&self, cx: &App) -> (f32, f32) {
        self.model.read(cx).scroll_offsets()
    }

    /// How far the end is below the viewport.
    fn distance_to_end(&self, cx: &App) -> f32 {
        let (top, end) = self.scroll_offsets(cx);
        (end - top).max(0.)
    }

    /// Whether the view rests on the end and follows it, or glides there.
    fn pinned(&self, cx: &App) -> bool {
        self.glide.is_some() || self.list(cx).is_following_tail()
    }

    /// Where the rows show in the window, out from under what floats over their end.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn shown_area(&self, cx: &App) -> Bounds<Pixels> {
        let bounds = self.list(cx).viewport_bounds();
        let height = (bounds.size.height - px(self.model.read(cx).bottom_inset)).max(px(0.));
        Bounds::new(bounds.origin, size(bounds.size.width, height))
    }

    /// Scrolls a part of the rows, by its bounds in the window, into the shown area (its top, when
    /// it is taller), and keeps the rows still there. How far it scrolled them.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn reveal(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) -> Pixels {
        self.hold_still(cx);
        let area = self.shown_area(cx);
        let distance = if bounds.top() < area.top() {
            bounds.top() - area.top()
        } else {
            (bounds.bottom() - area.bottom()).max(px(0.)).min(bounds.top() - area.top())
        };
        if distance != px(0.) {
            self.list(cx).scroll_by(distance);
            cx.notify();
        }
        distance
    }

    /// Room under the last row for what floats over its end. More room near the end, as when
    /// the composer grows, keeps the end in view.
    pub fn set_bottom_inset(&mut self, inset: f32, cx: &mut Context<Self>) {
        self.wanted_bottom_inset = inset;
        self.show_bottom_inset(cx);
    }

    fn show_bottom_inset(&mut self, cx: &mut Context<Self>) {
        let inset = self.wanted_bottom_inset;
        let shown = self.model.read(cx).bottom_inset;
        if inset == shown || self.model.read(cx).keeps_rows {
            return;
        }
        // Before the rows are laid out the end can't be told apart from a place they opened at.
        let near_end = self.viewport_height(cx) > 0. && self.distance_to_end(cx) < NEAR_END;
        if inset > shown && near_end && !self.pinned(cx) {
            self.list(cx).set_follow_mode(FollowMode::Tail);
        }
        self.model.update(cx, |model, _| model.set_bottom_inset(inset));
        cx.notify();
    }

    /// Room above the first row while the find bar covers the top. The rows in view stay where
    /// they are, unless they start at the top, where they make room for the bar.
    fn show_find_cover(&mut self, cx: &mut Context<Self>) {
        let cover = self.find_cover_now(cx);
        if cover == self.find_cover {
            return;
        }
        let list = self.list(cx);
        let top = list.logical_scroll_top();
        let moved = cover - self.find_cover;
        self.find_cover = cover;
        self.model.read(cx).top_changed();
        if top.item_ix == 0 && top.offset_in_item > px(0.) {
            list.scroll_to(ListOffset { item_ix: 0, offset_in_item: (top.offset_in_item + px(moved)).max(px(0.)) });
        }
    }

    fn find_cover_now(&self, cx: &App) -> f32 {
        let covered = !self.agent && !self.side_chat && self.store.read(cx).find.shown;
        if covered { crate::thread::find_bar::COVER } else { 0. }
    }

    /// While a reply streams in, the viewport glides after the end instead of jumping to it.
    fn follow_stream(&mut self, cx: &mut Context<Self>) {
        let list = self.list(cx);
        if !self.model.read(cx).animates() || !list.is_following_tail() || self.viewport_height(cx) <= 0. {
            return;
        }
        list.pause_following_tail();
        if self.glide.is_some() {
            return;
        }
        let glide = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let Ok(gliding) = this.update(cx, |this, cx| this.glide_step(cx)) else { break };
                if !gliding {
                    break;
                }
            }
        });
        self.set_glide(Some(glide), cx);
    }

    /// The model knows of the glide, which follows the end as the list does.
    fn set_glide(&mut self, glide: Option<Task<()>>, cx: &mut App) {
        let gliding = glide.is_some();
        self.glide = glide;
        if self.model.read(cx).gliding != gliding {
            self.model.update(cx, |model, _| model.gliding = gliding);
        }
    }

    /// Goes a little over a fifth of the way in every sixtieth of a second, and never slower than
    /// two points in that time. An end further than the viewport is jumped to.
    fn glide_step(&mut self, cx: &mut Context<Self>) -> bool {
        let list = self.list(cx);
        let remaining = self.distance_to_end(cx);
        if list.is_following_tail() || remaining <= 0.5 || remaining >= self.viewport_height(cx) {
            list.set_follow_mode(FollowMode::Tail);
            self.set_glide(None, cx);
            cx.notify();
            self.trim_earlier_if_far(cx);
            self.place_moved(cx);
            return false;
        }
        list.scroll_by(px((remaining * 0.22).max(2.).min(remaining)));
        cx.notify();
        true
    }

    /// Asks for the earlier turns when the first row comes within three viewports, again once
    /// they are among the rows.
    fn load_earlier_if_near(&mut self, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        if self.agent || self.loading_earlier || self.loading_start || !model.earlier || model.rows.is_empty() {
            return;
        }
        let Some(thread_id) = model.thread_id.clone() else { return };
        let viewport = self.viewport_height(cx);
        if viewport <= 0. || self.scroll_offsets(cx).0 >= viewport * 3. {
            return;
        }
        self.loading_earlier = true;
        let view = cx.entity().downgrade();
        self.store.update(cx, |store, _| {
            store.ask(Command::LoadEarlier { thread_id }, move |_, _, cx| {
                cx.defer(move |cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.loading_earlier = false;
                        view.load_earlier_if_near(cx);
                    });
                });
            });
        });
    }

    /// Lets go of the turns more than twelve viewports above the end while the view rests on it,
    /// keeping the last six viewports.
    fn trim_earlier_if_far(&mut self, cx: &mut Context<Self>) {
        if self.agent
            || self.trimming
            || self.revealing.is_some()
            || self.glide.is_some()
            || !self.list(cx).is_following_tail()
        {
            return;
        }
        let viewport = self.viewport_height(cx);
        let (top, _) = self.scroll_offsets(cx);
        if viewport <= 0. || top <= viewport * 12. {
            return;
        }
        let model = self.model.read(cx);
        let Some(thread_id) = model.thread_id.clone() else { return };
        // The rows above are measured as they were shown; they are taken as alike in height.
        let first_shown = model.list.logical_scroll_top().item_ix;
        let first_kept = ((first_shown as f32) * (top - viewport * 6.) / top) as usize;
        let Some(kept_row) = model.items[first_kept.min(model.items.len().saturating_sub(1))..]
            .iter()
            .find_map(|item| if let Item::Row(row) = item { Some(*row) } else { None })
        else {
            return;
        };
        let keep_rows = model.rows.len() - kept_row;
        self.trimming = true;
        let view = cx.entity().downgrade();
        self.store.update(cx, |store, _| {
            store.ask(Command::TrimEarlier { thread_id, keep_rows }, move |_, _, cx| {
                cx.defer(move |cx| {
                    let _ = view.update(cx, |view, _| view.trimming = false);
                });
            });
        });
    }

    /// The pointer came over an item of the list, or left it. Rows are stacked without room
    /// between them and are as wide as the column, so the pointer never leaves a message on
    /// its way to the message's copy button.
    fn set_hovered(&mut self, item: Item, hovered: bool, cx: &mut Context<Self>) {
        let before = self.meta_row(cx);
        if hovered {
            self.hovered = Some(item);
        } else if self.hovered.as_ref() == Some(&item) {
            self.hovered = None;
        }
        let after = self.meta_row(cx);
        if after == before {
            return;
        }
        let now = Instant::now();
        self.meta_fades.retain(|_, (_, at)| at.elapsed() < META_FADE);
        if let Some(before) = before {
            self.meta_fades.insert(before, (false, now));
        }
        if let Some(after) = after {
            self.meta_fades.insert(after, (true, now));
        }
        cx.notify();
    }

    /// The row whose time and copy button the pointer reveals.
    fn meta_row(&self, cx: &App) -> Option<String> {
        let item = self.hovered.as_ref()?;
        self.model.read(cx).meta_row(item)
    }

    /// Shows the check mark for a moment. Then, when the pointer has left, the time and the copy
    /// button fade out as they do when it leaves.
    pub fn show_copied(&mut self, key: String, cx: &mut Context<Self>) {
        self.copied = Some(key);
        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let _ = this.update(cx, |this, cx| {
                let Some(copied) = this.copied.take() else { return };
                if this.meta_row(cx).as_deref() != Some(copied.as_str()) {
                    this.meta_fades.insert(copied, (false, Instant::now()));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Opens or closes a tool call's detail, keeping the row where it is.
    pub fn toggle_expanded(&mut self, row_id: &str, cx: &mut Context<Self>) {
        self.let_revealed_go(cx);
        let closed = self.model.update(cx, |model, _| model.expanded.remove(row_id));
        if !closed {
            self.model.update(cx, |model, _| model.expanded.insert(row_id.to_string()));
            self.complete(row_id, cx);
        } else {
            self.leave(row_id, cx);
        }
        self.measure_again(row_id, cx);
    }

    /// The goal of the thread whose transcript it is. One whose server is out of reach can't be cleared.
    fn shown_goal(&self, cx: &App) -> Option<GoalView> {
        let thread_id = self.model.read(cx).thread_id.clone()?;
        let thread = self.store.read(cx).threads.get(&thread_id).filter(|thread| !thread.out_of_reach)?;
        thread.goal_shown.clone()
    }

    pub fn toggle_goal(&mut self, cx: &mut Context<Self>) {
        self.model.update(cx, |model, _| model.toggle_goal());
        cx.notify();
    }

    /// Opens or closes a part of an open tool row, such as a long command.
    pub fn toggle_part(&mut self, part_id: &str, row_id: &str, cx: &mut Context<Self>) {
        self.let_revealed_go(cx);
        self.model.update(cx, |model, _| {
            if !model.expanded.remove(part_id) {
                model.expanded.insert(part_id.to_string());
            }
        });
        self.measure_again(row_id, cx);
    }

    fn measure_again(&mut self, row_id: &str, cx: &mut Context<Self>) {
        self.hold_still(cx);
        let model = self.model.read(cx);
        if let Some(index) = model.row_index(row_id) {
            let item = model.items.iter().position(|item| *item == Item::Row(index));
            if let Some(item) = item {
                model.list.splice(item..item + 1, 1);
            }
        }
        cx.notify();
    }

    /// Fetches the whole input and output of the open tool call when it came cut, follows what one that
    /// runs prints, and asks for the colours of what has none yet.
    fn complete(&mut self, row_id: &str, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let Some(row) = model.row_index(row_id).and_then(|index| model.rows.get(index)).cloned() else { return };
        let RowKind::Tool { tool } = &row.row.kind else { return };
        let Some(thread_id) = model.thread_id.clone() else { return };
        let item_id = row.row.item.clone();
        let runs = tool.status == ToolStatus::Running;
        let key = if runs { format!("runs/{item_id}") } else { format!("tool/{item_id}") };
        if (runs || tool.cut) && self.fetched.insert(key) {
            let thread_id = thread_id.clone();
            self.store.update(cx, |store, _| store.send(Command::LoadToolCall { thread_id, item_id }));
        }
        let mut asks = false;
        for (index, part) in tool.parts.iter().enumerate().filter(|(_, part)| part.is_uncoloured()) {
            asks |= self.requested_highlight.insert(format!("{row_id}/{index}/{}", part.text.len()));
        }
        if asks {
            let row_ids = vec![row_id.to_string()];
            self.store.update(cx, |store, _| store.send(Command::Highlight { thread_id, row_ids }));
        }
    }

    /// Stops following what the tool call of a row that closed prints.
    fn leave(&mut self, row_id: &str, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let Some(row) = model.row_index(row_id).and_then(|index| model.rows.get(index)) else { return };
        let (Some(thread_id), item_id) = (model.thread_id.clone(), row.row.item.clone()) else { return };
        if self.fetched.remove(&format!("runs/{item_id}")) {
            self.store.update(cx, |store, _| store.send(Command::LeaveToolCall { thread_id, item_id }));
        }
    }

    /// Fetches the turns of a gap row that shows, once for each of its ids.
    pub fn load_gap(&mut self, row_id: String, cx: &mut Context<Self>) {
        let Some(thread_id) = self.model.read(cx).thread_id.clone() else { return };
        if self.agent || !self.fetched.insert(row_id.clone()) {
            return;
        }
        self.store.update(cx, |store, _| store.send(Command::LoadGap { thread_id, row_id }));
    }

    /// The picture Show in Chat waits for is shown, or isn't coming: its ring lights, and it has been found.
    pub fn picture_landed(&mut self, row_id: &str, media: &str, cx: &mut Context<Self>) {
        let waiting = |lit: &&mut LitMedia| lit.at.is_none() && lit.row_id == row_id && lit.media == media;
        let Some(lit) = self.lit_media.as_mut().filter(waiting) else { return };
        lit.at = Some(Instant::now());
        let row_id = lit.row_id.clone();
        self.store.update(cx, |store, cx| store.revealed(&row_id, cx));
        cx.notify();
    }

    /// Keeps the revealed row where it is as rows come in above it, as the turns of a gap there do.
    fn hold_revealed(&mut self, row_id: &str, cx: &mut Context<Self>) {
        self.model.update(cx, |model, _| model.revealed = Some(row_id.to_string()));
    }

    /// The user moved the rows, or opened one: what is in view stays as the list keeps it.
    fn let_revealed_go(&mut self, cx: &mut Context<Self>) {
        if self.model.read(cx).revealed.is_some() {
            self.model.update(cx, |model, _| model.revealed = None);
        }
    }

    /// Opening a row shouldn't drag the view to the end: the rows on screen stay where they are,
    /// and the view follows the end again once it is back there.
    fn hold_still(&mut self, cx: &mut Context<Self>) {
        self.set_glide(None, cx);
        self.list(cx).pause_following_tail();
        self.place_moved(cx);
    }

    /// Opens or closes a group or a fold, whose rows the core adds and removes.
    pub fn toggle_in_core(&mut self, row_id: &str, cx: &mut Context<Self>) {
        let Some(thread_id) = self.model.read(cx).thread_id.clone() else { return };
        // At the end, what a running turn has done opens into sight and goes on there.
        let live = self.model.read(cx).rows.iter().any(|row| row.row.id == row_id && row.is_live_fold());
        let row_id = row_id.to_string();
        if !(live && self.pinned(cx)) {
            self.hold_still(cx);
            self.model.update(cx, |model, _| model.toggled = Some(row_id.clone()));
        }
        self.let_revealed_go(cx);
        self.store.update(cx, |store, _| store.send(Command::ToggleRow { thread_id, row_id }));
    }

    /// Opens or closes a folder among a turn's changed files.
    pub fn toggle_folder(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(thread_id) = self.model.read(cx).thread_id.clone() else { return };
        self.hold_still(cx);
        self.let_revealed_go(cx);
        let row_id = entry_id.to_string();
        self.store.update(cx, |store, _| store.send(Command::ToggleRow { thread_id, row_id }));
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.set_glide(None, cx);
        self.let_revealed_go(cx);
        let list = self.list(cx);
        list.set_follow_mode(FollowMode::Tail);
        list.scroll_to_end();
        self.trim_earlier_if_far(cx);
        self.place_moved(cx);
        cx.notify();
    }

    /// Goes to the thread's first row, with the thread's first turns fetched first. The core is asked even
    /// when they are loaded: it lets go of a reveal that still waits for the server.
    fn scroll_to_start(&mut self, cx: &mut Context<Self>) {
        if self.loading_start {
            return;
        }
        self.leave_for_start(cx);
        let Some(thread_id) = self.model.read(cx).thread_id.clone().filter(|_| !self.agent) else {
            return self.show_start(cx);
        };
        self.loading_start = true;
        cx.notify();
        let (view, resets) = (cx.entity().downgrade(), self.resets);
        self.store.update(cx, |store, _| {
            store.ask(Command::LoadStart { thread_id }, move |_, _, cx| {
                cx.defer(move |cx| {
                    let _ = view.update(cx, |view, cx| {
                        // Another thread shows, whose own way to the top may be loading.
                        if view.resets != resets {
                            return;
                        }
                        view.loading_start = false;
                        view.show_start(cx);
                    });
                });
            });
        });
    }

    /// Lets go of whatever else would move the viewport.
    fn leave_for_start(&mut self, cx: &mut Context<Self>) {
        self.hold_still(cx);
        self.let_revealed_go(cx);
        self.revealing = None;
        self.model.update(cx, |model, _| model.revealing = None);
    }

    fn show_start(&mut self, cx: &mut Context<Self>) {
        self.leave_for_start(cx);
        self.list(cx).scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        cx.notify();
    }

    /// The way to the top shows once the viewport is three viewports up from the end, unless the
    /// view is at the thread's top already or something else lies over the top of the rows.
    fn shows_top_button(&self, cx: &App) -> bool {
        let model = self.model.read(cx);
        let viewport = self.viewport_height(cx);
        if viewport <= 0. {
            return false;
        }
        // The list counts the rows above it hasn't measured as no height, so only its first rows are the top.
        let at_top =
            !model.earlier && self.list(cx).logical_scroll_top().item_ix <= 1 && self.scroll_offsets(cx).0 < viewport;
        let store = self.store.read(cx);
        let top_taken = self.find_cover_now(cx) > 0. || store.open_toast().is_some() || store.shows_finding(cx);
        !model.rows.is_empty() && !at_top && !top_taken && self.distance_to_end(cx) >= viewport * 3.
    }

    /// Scrolls to the row, and to the current match in it, a frame at a time: the row into the
    /// viewport first, then the match to its middle unless it is in sight already, between the
    /// top's fade and the find bar and what floats over the end. A reply's chip brings the whole
    /// reply into sight, or its top when it is taller. A long message that hides the match opens.
    fn advance_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut reveal) = self.revealing.take() else { return };
        reveal.frames += 1;
        let viewport = self.viewport_height(cx);
        let model = self.model.read(cx);
        let item = model.item_of(&reveal.row_id);
        let reply = reveal.lit == Some(Lit::Reply);
        let reply_end = model.reply_items(&reveal.row_id).filter(|_| reply).map(|(_, last)| last);
        let collapsible = model
            .row_index(&reveal.row_id)
            .is_some_and(|row| matches!(model.rows[row].row.kind, RowKind::User { collapsible: true, .. }));
        let (Some(item), true) = (item, viewport > 0.) else {
            if reveal.frames < REVEAL_FRAMES {
                self.revealing = Some(reveal);
                cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
            }
            return;
        };
        if !reveal.placed {
            let row_id = reveal.row_id.clone();
            if reveal.lit == Some(Lit::Reply) {
                self.outlined = Some((row_id.clone(), Instant::now()));
                cx.notify();
            }
        }
        let list = self.list(cx);
        let area = list.viewport_bounds();
        // The rows are scrolled clear of the top's fade, the find bar and a reply's outline.
        let reach = if reply { OUTLINE_REACH } else { 0. };
        let covered = self.top_padding() + self.find_cover_now(cx) + reach;
        let shown_top = area.top() + px(covered);
        let shown_bottom = area.bottom() - px(self.model.read(cx).bottom_inset + reach);
        let row = list.bounds_for_item(item);
        let row_in_sight = row.is_some_and(|row| row.bottom() > shown_top && row.top() < shown_bottom);
        if !reveal.placed {
            self.hold_still(cx);
            self.hold_revealed(&reveal.row_id, cx);
            reveal.placed = true;
            if !row_in_sight {
                list.scroll_to(ListOffset { item_ix: item, offset_in_item: px(0.) });
                list.scroll_by(px(-(covered + (viewport - covered - self.model.read(cx).bottom_inset - reach) * 0.4)));
                // Rows above that were never measured count as no height, which lands past them.
                if list.logical_scroll_top().item_ix > item {
                    list.scroll_to(ListOffset { item_ix: item, offset_in_item: px(0.) });
                }
                crate::ui::rich_text::forget_current_match();
                self.revealing = Some(reveal);
                cx.notify();
                cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
                return;
            }
        }
        let Some(row) = row else {
            if reveal.frames < REVEAL_FRAMES {
                self.revealing = Some(reveal);
                cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
            } else {
                self.landed(&reveal, cx);
            }
            return;
        };
        let painted = reveal.range.and_then(|_| crate::ui::rich_text::painted_current_match());
        if reveal.range.is_some() && painted.is_none() && reveal.frames < REVEAL_FRAMES {
            self.revealing = Some(reveal);
            cx.notify();
            cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
            return;
        }
        if let Some(painted) = painted
            && collapsible
            && !self.model.read(cx).expanded.contains(&reveal.row_id)
            && painted.bottom() > row.bottom() - px(CUT_ROOM)
        {
            self.toggle_expanded(&reveal.row_id.clone(), cx);
            self.hold_revealed(&reveal.row_id, cx);
            crate::ui::rich_text::forget_current_match();
            self.revealing = Some(reveal);
            cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
            return;
        }
        let visible = shown_bottom - shown_top;
        let target = match (painted, reply_end) {
            (Some(painted), _) => painted,
            (None, Some(end)) => {
                let height = list.bounds_for_item(end).map_or(visible, |end| end.bottom() - row.top());
                Bounds::new(row.origin, size(row.size.width, height.min(visible)))
            }
            (None, None) => row,
        };
        if !(target.top() >= shown_top && target.bottom() <= shown_bottom) {
            let middle = shown_top + visible / 2.;
            let center = if target.size.height > visible { target.top() + visible / 2. } else { target.center().y };
            list.scroll_by(center - middle);
            cx.notify();
        }
        self.landed(&reveal, cx);
    }

    /// The reveal has put its row where it stays: an image or a video lights once its picture is
    /// there, and only then has it been found; anything else has been found now.
    fn landed(&mut self, reveal: &Reveal, cx: &mut Context<Self>) {
        let row_id = reveal.row_id.clone();
        let model = self.model.read(cx);
        let pictured =
            |media: &String| model.row_index(&row_id).is_some_and(|index| model.rows[index].row.shows_picture(media));
        if let (Some(Lit::Media), Some(media)) = (reveal.lit, reveal.media.clone().filter(pictured)) {
            self.lit_media = Some(LitMedia { row_id, media, at: None, since: Instant::now() });
            cx.notify();
            return;
        }
        self.store.update(cx, |store, cx| store.revealed(&row_id, cx));
    }

    /// The composer whose draft the replies can be quoted in: none in an agent's transcript.
    fn quotes_in(&self, cx: &App) -> Option<ComposerScope> {
        if self.agent {
            return None;
        }
        if !self.side_chat {
            return Some(ComposerScope::Main);
        }
        self.model.read(cx).thread_id.clone().map(ComposerScope::SideChat)
    }

    /// The pointer let go of a selection in the row `key`: the selection bar shows over the words of
    /// a reply or a message, until a press elsewhere, Esc, or the selection or the thread goes.
    fn selection_released(&mut self, key: u64, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.show_selection_bar(key, at, None, cx);
    }

    /// A click on a highlight shows the bar that removes it.
    fn highlight_clicked(&mut self, key: u64, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.side_chat {
            return;
        }
        let Some(clicked) = crate::ui::rich_text::highlight_at(key, at) else { return };
        self.show_selection_bar(key, at, Some(clicked), cx);
    }

    fn show_selection_bar(
        &mut self,
        key: u64,
        at: Point<Pixels>,
        clicked: Option<(SharedString, String)>,
        cx: &mut Context<Self>,
    ) {
        let model = self.model.read(cx);
        let reply = model.rows.iter().find(|model| {
            rows::row_key(&model.row.id) == key
                && (matches!(model.row.kind, RowKind::Prose { .. }) || model.is_user() && !model.is_pending())
        });
        let Some((reply, scope)) = reply.zip(self.quotes_in(cx)) else { return };
        let (row_id, item_id, thread_id) = (reply.row.id.clone(), reply.row.item.clone(), model.thread_id.clone());
        let view = cx.entity().downgrade();
        let escape = cx.intercept_keystrokes(move |event, _, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key != "escape" || keystroke.modifiers.modified() {
                return;
            }
            let hid = view.update(cx, |view, cx| view.hide_shown_selection_bar(cx)).unwrap_or(false);
            if hid {
                cx.stop_propagation();
            }
        });
        let release = Rc::new(Cell::new(Release::InWindow(at)));
        let (clicked, words) = clicked.unzip();
        let (words, highlight) =
            (words.unwrap_or_default(), clicked.as_ref().map(|id| HighlightChange::Remove(vec![id.to_string()])));
        self.selection_bar =
            Some(Selected { row_id, release, item_id, thread_id, scope, words, highlight, clicked, _escape: escape });
        cx.notify();
    }

    fn hide_selection_bar(&mut self, cx: &mut Context<Self>) {
        if self.selection_bar.take().is_some() {
            self.selection_bar_placed.set(None);
            cx.notify();
        }
    }

    /// Puts the selection bar away while it is in sight. Whether it was.
    fn hide_shown_selection_bar(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selection_bar_placed.get().is_none() {
            return false;
        }
        self.hide_selection_bar(cx);
        true
    }

    fn press_selection_bar(
        &mut self,
        act: impl FnOnce(&mut Store, Selected, &mut Context<Store>),
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.selection_bar.take() else { return };
        self.selection_bar_placed.set(None);
        cx.notify();
        if selected.words.trim().is_empty() {
            return;
        }
        self.store.update(cx, |store, cx| act(store, selected, cx));
    }

    /// The selection bar this frame, with the words selected now, once the selection is still there
    /// and of the thread shown.
    fn follow_selection_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, SelectionBar, Rc<Cell<Release>>)> {
        let thread_id = self.model.read(cx).thread_id.clone();
        let selected = self.selection_bar.as_ref()?;
        let clicked = selected.clicked.is_some();
        if selected.thread_id != thread_id || !clicked && !TextSelection::has_selection(window, cx) {
            self.selection_bar = None;
            return None;
        }
        if !clicked {
            let words = TextSelection::selected_text(window, cx);
            let change =
                crate::ui::rich_text::highlight_change(&words, cx).filter(|_| selected.scope == ComposerScope::Main);
            let selected = self.selection_bar.as_mut()?;
            (selected.words, selected.highlight) = (words, change);
        }
        let selected = self.selection_bar.as_ref()?;
        let view = cx.entity().downgrade();
        let press = move |act: fn(&mut Store, Selected, &mut Context<Store>)| {
            let view = view.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |view, cx| view.press_selection_bar(act, cx));
            }
        };
        let mut actions = vec![SelectionAction::new(
            "quote",
            "Quote",
            press(|store, selected, cx| store.quote(selected.words, &selected.item_id, selected.scope, cx)),
        )];
        if selected.scope == ComposerScope::Main && self.store.read(cx).starts_side_chats() {
            actions.push(SelectionAction::new(
                "messages-square",
                "Side Chat",
                press(|store, selected, cx| store.side_chat_quoting(selected.words, &selected.item_id, cx)),
            ));
        }
        if let Some(change) = &selected.highlight {
            let act = press(|store, selected, cx| {
                let Some(change) = selected.highlight else { return };
                store.highlight(change, &selected.row_id, &selected.item_id, cx);
            });
            actions.push(SelectionAction::new(change.symbol(), change.title(), act));
        }
        Some((selected.row_id.clone(), SelectionBar::new("selection-bar", actions), selected.release.clone()))
    }

    /// A press anywhere but on the selection bar puts it away, and a release that ends a selection
    /// in a reply shows it.
    fn watch_around_selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, placed) = (cx.entity().downgrade(), self.selection_bar_placed.clone());
        let shown = self.selection_bar.is_some();
        let down = self.pressed_at.clone();
        let from = down.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let pressed = view.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    let on_bar = placed.get().is_some_and(|bar| bar.contains(&event.position));
                    if phase.capture() && event.button == MouseButton::Left {
                        down.set((!on_bar && event.click_count == 1).then_some(event.position));
                    }
                    if shown && phase.capture() && !on_bar {
                        let _ = pressed.update(cx, |view, cx| view.hide_selection_bar(cx));
                    }
                });
                let released = view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if !phase.bubble() || event.button != MouseButton::Left {
                        return;
                    }
                    let Some(key) = crate::ui::rich_text::pressed_row(cx) else { return };
                    if !TextSelection::has_selection(window, cx) {
                        let still = |from: Point<Pixels>| (event.position - from).magnitude() <= 4.;
                        if from.take().is_some_and(still) {
                            let _ = released.update(cx, |view, cx| view.highlight_clicked(key, event.position, cx));
                        }
                        return;
                    }
                    let _ = released.update(cx, |view, cx| view.selection_released(key, event.position, cx));
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Asks the core for the highlighting of the rows that came into view without it.
    fn request_highlights(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<String> = self.needs_highlight.borrow_mut().drain(..).collect();
        let fresh: Vec<String> = waiting.into_iter().filter(|id| self.requested_highlight.insert(id.clone())).collect();
        if fresh.is_empty() {
            return;
        }
        let Some(thread_id) = self.model.read(cx).thread_id.clone() else { return };
        self.store.update(cx, |store, _| store.send(Command::Highlight { thread_id, row_ids: fresh }));
    }

    /// Tells the core the rows on screen when they changed, so that it reads ahead the files their
    /// replies name.
    fn tell_in_view(&mut self, cx: &mut Context<Self>) {
        let drawn = {
            let mut drawn = self.drawn.borrow_mut();
            drawn.pending = false;
            std::mem::take(&mut drawn.rows)
        };
        if self.agent || drawn == self.in_view {
            return;
        }
        let Some(thread_id) = self.model.read(cx).thread_id.clone() else { return };
        let row_ids = drawn.iter().cloned().collect();
        self.in_view = drawn;
        self.store.update(cx, |store, _| store.send(Command::InView { thread_id, row_ids }));
    }

    /// The time and copy button of each row that is fading them in or out: whether they show,
    /// and when they set out.
    fn meta_fades(&self) -> Rc<HashMap<String, (bool, Instant)>> {
        Rc::new(
            self.meta_fades
                .iter()
                .filter(|(_, (_, at))| at.elapsed() < META_FADE)
                .map(|(id, fade)| (id.clone(), *fade))
                .collect(),
        )
    }
}

/// The words selected in a reply, which the selection bar acts on: the reply's row and item, the
/// thread they are of, and Esc, which puts the bar away.
struct Selected {
    row_id: String,
    release: Rc<Cell<Release>>,
    item_id: String,
    thread_id: Option<String>,
    /// The composer whose draft quotes them.
    scope: ComposerScope,
    words: String,
    highlight: Option<HighlightChange>,
    /// The highlight that was clicked, with nothing selected.
    clicked: Option<SharedString>,
    _escape: Subscription,
}

#[derive(Default)]
struct Drawn {
    rows: HashSet<String>,
    /// Whether the core is told after this frame.
    pending: bool,
}

impl Render for TranscriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        // What the last frame found without colours is asked for now.
        if !self.needs_highlight.borrow().is_empty() {
            self.request_highlights(cx);
        }
        if let Some(Revealing { row_id, range, lit, media }) = self.model.update(cx, |model, _| model.revealing.take())
        {
            // The turns loaded for the row come after; they aren't trimmed away as the end is followed.
            self.hold_still(cx);
            // A ring an earlier reveal still waits to light doesn't, once another reveal comes.
            self.lit_media = self.lit_media.take().filter(|lit| lit.at.is_some());
            self.revealing = Some(Reveal { row_id, range, lit, media, placed: false, frames: 0 });
            crate::ui::rich_text::forget_current_match();
            cx.on_next_frame(window, |this, window, cx| this.advance_reveal(window, cx));
        }
        if std::mem::take(&mut self.measures_after_layout) {
            cx.on_next_frame(window, |this, _, cx| {
                this.load_earlier_if_near(cx);
                this.trim_earlier_if_far(cx);
            });
        }
        // The rows paint their text again, which finding starts from.
        crate::ui::rich_text::forget_painted_text();
        self.selection_bar_placed.set(None);
        let selection_bar = self.follow_selection_bar(window, cx);
        let clicked = self.selection_bar.as_ref().and_then(|selected| selected.clicked.clone());
        let viewport = self.viewport_height(cx);
        let show_jump = !self.pinned(cx)
            && !self.model.read(cx).rows.is_empty()
            && self.distance_to_end(cx) >= (viewport / 4.).max(100.);
        let show_top = self.shows_top_button(cx);
        let started_by = match self.agent || self.side_chat {
            true => None,
            false => self.store.read(cx).parent_thread().map(|thread| thread.id.clone()),
        };
        let goal = match self.agent {
            true => None,
            false => self.shown_goal(cx),
        };
        self.model.update(cx, |model, _| {
            model.set_started_by(started_by);
            model.set_goal(goal);
        });
        self.show_bottom_inset(cx);
        self.show_find_cover(cx);
        let column = theme::CONTENT_WIDTH;
        let model = self.model.read(cx);
        let list_state = model.list.clone();
        let items = model.items.clone();
        // The way back at the end only shows while the one at the top is out of sight; its room
        // stays, so that nothing moves when it does.
        let top_in_sight =
            items.get(1) == Some(&Item::StartedBy(false)) && list_state.logical_scroll_top().item_ix <= 1;
        let rows = model.rows.clone();
        let pending = model.pending.clone();
        let activity = model.activity.clone();
        let started_by = model.started_by.clone();
        let goal = model.goal.clone();
        let goal_open = model.goal_open;
        let above_goal = model.above_goal(
            model.items.iter().rposition(|item| *item == Item::Goal).and_then(|at| model.items.get(at - 1)),
        );
        let fresh = Rc::new(model.fresh_rows());
        let grown = Rc::new(model.grown_rows());
        let removed = self.store.read(cx).open_thread_removed();
        self.lit_media = self.lit_media.take().filter(|lit| match lit.at {
            Some(at) => at.elapsed() < RING_GROW + LIGHT_HOLD + LIGHT_FADE,
            None => lit.since.elapsed() < Finding::GIVE_UP_AFTER,
        });
        self.outlined = self.outlined.take().filter(|(_, at)| at.elapsed() < LIGHT_HOLD + LIGHT_FADE);
        let ctx = RowContext {
            view: cx.entity().downgrade(),
            store: self.store.clone(),
            expanded: Rc::new(self.model.read(cx).expanded.clone()),
            copied: self.copied.clone(),
            meta_row: self.meta_row(cx),
            meta_fades: self.meta_fades(),
            grown,
            rows: rows.clone(),
            width: (f32::from(list_state.viewport_bounds().size.width) - self.side_padding() * 2.)
                .clamp(0., theme::CONTENT_WIDTH),
            agent: self.agent,
            removed,
            thread_id: model.thread_id.clone(),
            side_chat: model.thread_id.clone().filter(|_| self.side_chat),
            found: model.marks(),
            in_bubble: false,
            lit_media: self.lit_media.clone(),
            lit_bubble: self.outlined.as_ref().and_then(|(row_id, at)| {
                let model = &rows[model.row_index(row_id)?];
                rows::is_bubble(model).then(|| (model.row.item.clone(), *at))
            }),
        };
        let outline = self.outlined.as_ref().filter(|_| ctx.lit_bubble.is_none()).and_then(|(row_id, at)| {
            let (first, last) = model.reply_items(row_id)?;
            Some((first, last, row_id.clone(), *at))
        });
        let faces = (rows::chat_face_room(&ctx, cx) > 0.).then(|| {
            chat_faces(list_state.clone(), items.clone(), rows.clone(), ctx.width, self.model.read(cx).bottom_inset)
        });
        let needs_highlight = self.needs_highlight.clone();
        let drawn = self.drawn.clone();
        let requested = self.requested_highlight.clone();
        let entity = cx.entity().downgrade();
        let bottom = self.model.read(cx).bottom_inset;
        let top = self.top_padding() + self.find_cover;
        let padding = self.side_padding();
        let held = {
            let (items, rows, pending) = (items.clone(), rows.clone(), pending.clone());
            keep_held_row_in_sight(list_state.clone(), top, bottom, move |held| {
                items.iter().position(|item| {
                    let model = match item {
                        Item::Row(index) => rows.get(*index),
                        Item::Pending(index) => pending.get(*index),
                        _ => None,
                    };
                    model.is_some_and(|model| rows::row_key(&model.row.id) == held)
                })
            })
        };
        let shown_area: Rc<dyn Fn(Bounds<Pixels>) -> Bounds<Pixels>> = {
            let cover = px(self.find_cover);
            Rc::new(move |viewport| {
                let bottom = (viewport.bottom() - px(bottom)).max(viewport.top() + cover);
                Bounds::from_corners(point(viewport.left(), viewport.top() + cover), point(viewport.right(), bottom))
            })
        };
        let placed = self.selection_bar_placed.clone();
        let view = cx.entity().downgrade().into();
        let lets_revealed_go = cx.listener(|this, _, _, cx| this.let_revealed_go(cx));
        let watch = self.quotes_in(cx).map(|_| self.watch_around_selection_bar(cx));

        let list = list(list_state.clone(), move |index, window, cx| {
            let Some(item) = items.get(index).cloned() else { return div().into_any_element() };
            let mut fades_in = None;
            let mut light = None;
            // A press in a row keeps a selection to it, as the Mac's text view of a row does.
            let key = |model: &RowModel| Some(rows::row_key(&model.row.id));
            let (element, pressed) = match &item {
                Item::Top => return div().h(px(top)).into_any_element(),
                Item::Bottom => {
                    let last = match index.checked_sub(1).and_then(|above| items.get(above)) {
                        Some(Item::Row(row)) => rows.get(*row),
                        _ => None,
                    };
                    let room = bottom - rows::gap_below(last.map(|model| &model.row));
                    return div().h(px(room.max(0.))).into_any_element();
                }
                Item::Row(row) => match rows.get(*row) {
                    Some(model) => {
                        let mut shown = drawn.borrow_mut();
                        shown.rows.insert(model.row.id.clone());
                        if !std::mem::replace(&mut shown.pending, true) {
                            let entity = entity.clone();
                            cx.defer(move |cx| {
                                let _ = entity.update(cx, |view, cx| view.tell_in_view(cx));
                            });
                        }
                        drop(shown);
                        if model.needs_highlight() && !requested.contains(&model.row.id) {
                            needs_highlight.borrow_mut().push(model.row.id.clone());
                            let entity = entity.clone();
                            cx.defer(move |cx| {
                                let _ = entity.update(cx, |_, cx| cx.notify());
                            });
                        }
                        fades_in = fresh.get(&model.row.id).map(|at| (model.row.id.clone(), *at));
                        light = outline.as_ref().filter(|(first, last, ..)| (*first..=*last).contains(&index)).map(
                            |(first, last, id, at)| {
                                let (above, below) = rows::content_insets(model, &ctx, cx);
                                let top = (index == *first).then_some(above);
                                let bottom = (index == *last).then_some(below);
                                reply_outline(top, bottom, id, *at, cx)
                            },
                        );
                        let beside_name = match (&model.row.kind, items.get(index + 1)) {
                            (RowKind::Member { working: true, .. }, Some(Item::Working)) => {
                                Some(rows::working_beside_name(&activity, cx))
                            }
                            (RowKind::Member { .. }, Some(Item::Row(next))) if model.row.at_name.is_some() => {
                                rows.get(*next).map(|fold| rows::fold_beside_name(fold, &ctx, window, cx))
                            }
                            _ => None,
                        };
                        let row = if beside_name.is_some() {
                            let fold = items.get(index + 1).and_then(|next| match next {
                                Item::Row(next) => rows.get(*next),
                                _ => None,
                            });
                            let open =
                                fold.is_some_and(|fold| matches!(fold.row.kind, RowKind::Fold { open: true, .. }));
                            super::bot_rows::member_row(model, beside_name, open, cx)
                        } else {
                            rows::render_row(model, &ctx, window, cx)
                        };
                        let row = match &selection_bar {
                            Some((row_id, bar, release)) if *row_id == model.row.id => WithSelectionBar::new(
                                row,
                                bar.clone(),
                                clicked.clone(),
                                release.clone(),
                                shown_area.clone(),
                                placed.clone(),
                            )
                            .into_any_element(),
                            _ => row,
                        };
                        (row, key(model))
                    }
                    None => (div().into_any_element(), None),
                },
                // In a chat it starts where a bubble's text does, as a finished turn's fold, or
                // beside the name of the member at work, which its line then draws.
                Item::Working => {
                    let chat = rows::is_chat(&ctx, cx);
                    let model_at = |at: usize| match items.get(at) {
                        Some(Item::Row(row)) => rows.get(*row),
                        Some(Item::Pending(row)) => pending.get(*row),
                        _ => None,
                    };
                    let under = index.checked_sub(1).and_then(model_at).map(|model| &model.row);
                    let queued = model_at(index + 1).filter(|model| model.is_queued()).map(|model| &model.row);
                    let beside_name =
                        chat && under.is_some_and(|row| matches!(row.kind, RowKind::Member { working: true, .. }));
                    // In a group chat it waits for the line of the member who answers, to stand beside its name.
                    let waits = rows::chat_face_room(&ctx, cx) > 0.
                        && under.is_some_and(|row| matches!(row.kind, RowKind::User { .. }));
                    let line = if waits {
                        div().into_any_element()
                    } else if beside_name {
                        let room = queued.map(|queued| rows::chat_working_beside_name_over_queued(under, queued, cx));
                        div().h(px(room.unwrap_or(0.))).into_any_element()
                    } else {
                        div()
                            .pl(px(rows::chat_face_room(&ctx, cx) + if chat { rows::BUBBLE_PADDING } else { 0. }))
                            .when(chat, |line| {
                                let closer = rows::chat_working_closer(under);
                                let line = line.pt(px(rows::chat_working_top(under, cx) - closer)).pb(px(closer));
                                match queued {
                                    Some(queued) => line.h(px(rows::chat_working_over_queued(under, queued, cx))),
                                    None => line,
                                }
                            })
                            .child(rows::working_line(&activity, cx))
                            .into_any_element()
                    };
                    (line, None)
                }
                Item::StartedBy(true) if top_in_sight => {
                    (div().h(px(ControlSize::Large.height())).into_any_element(), None)
                }
                Item::StartedBy(end) => match &started_by {
                    Some(parent) => (rows::started_by(*end, parent, &ctx, cx), None),
                    None => (div().into_any_element(), None),
                },
                Item::Goal => match &goal {
                    Some(goal) => (rows::goal_line(goal, goal_open, above_goal, &ctx, cx), None),
                    None => (div().into_any_element(), None),
                },
                Item::Pending(index) => match pending.get(*index) {
                    Some(model) => (rows::render_row(model, &ctx, window, cx), key(model)),
                    None => (div().into_any_element(), None),
                },
            };
            let entity = entity.clone();
            let row = div().w_full().px(px(padding)).flex().justify_center().child(
                div()
                    .id(match pressed {
                        Some(key) => ElementId::NamedInteger("transcript-row".into(), key),
                        None => ElementId::NamedInteger("transcript-item".into(), index as u64),
                    })
                    .w_full()
                    .max_w(px(column))
                    .when_some(pressed, |row, pressed| {
                        row.capture_any_mouse_down(move |event, _, cx| {
                            if event.button == MouseButton::Left {
                                crate::ui::rich_text::press_row(Some(pressed), cx);
                            }
                        })
                    })
                    .on_hover(move |hovered, _, cx| {
                        let (item, hovered) = (item.clone(), *hovered);
                        let _ = entity.update(cx, |view, cx| view.set_hovered(item, hovered, cx));
                    })
                    .relative()
                    .children(light)
                    .child(element),
            );
            match fades_in {
                Some((id, at)) => {
                    fade_in(row, SharedString::from(format!("fresh-{id}-{:?}", at)), at).into_any_element()
                }
                None => row.into_any_element(),
            }
        })
        .size_full();
        // A trackpad stretches the rows past either end, as the Mac's scroll view does.
        let list = ScrollBounce::new("transcript-bounce", &Bounded(list_state.clone()), list).enabled(true);
        let scroller = div()
            .absolute()
            .inset_0()
            .child(Scrollbar::vertical(&list_state).id("transcript-scroller").viewport_from_layout());

        let fade_top = div().absolute().top_0().left_0().right_0().h(px(self.top_padding())).bg(linear_gradient(
            180.,
            linear_color_stop(c.background, 0.),
            linear_color_stop(c.background.opacity(0.), 1.),
        ));
        // The rows fade out from the middle of the composer's box down to the view's bottom.
        let fade_bottom = fade_behind_composer(bottom, self.side_chat || self.in_panel, c.background);
        // Above the composer, which starts `COMPOSER_GAP` into the inset.
        let jump_bottom = bottom - crate::thread::COMPOSER_GAP + JUMP_BUTTON_GAP;

        div()
            .size_full()
            .relative()
            .capture_any_mouse_down(lets_revealed_go)
            .child(held)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(padding))
                    .flex()
                    .justify_center()
                    .child(div().relative().w_full().max_w(px(column)).child(super::column::tracks_column(view))),
            )
            .child(list)
            .children(faces)
            .child(fade_top)
            .when(bottom > 0., |transcript| transcript.child(fade_bottom))
            .child(scroller)
            .children(watch)
            .when(show_top, |transcript| {
                transcript.child(
                    div().absolute().left_0().right_0().top(px(JUMP_BUTTON_GAP)).flex().justify_center().child(
                        jump_button("jump-to-top", "arrow-up", "Scroll to top", self.loading_start, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.scroll_to_start(cx))),
                    ),
                )
            })
            .when(show_jump, |transcript| {
                transcript.child(
                    div().absolute().left_0().right_0().bottom(px(jump_bottom)).flex().justify_center().child(
                        jump_button("jump-to-end", "arrow-down", "Scroll to end", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.scroll_to_end(cx))),
                    ),
                )
            })
    }
}

/// How much of the row a selection is dragged in stays in sight.
const HELD_ROW_IN_SIGHT: Pixels = px(24.);

/// While a selection is dragged in a row, the rows scroll only as far as keeps that row in sight:
/// the selection keeps to its row, which the list lays out only while it is on screen.
pub(crate) fn keep_held_row_in_sight(
    list: ListState,
    top: f32,
    bottom: f32,
    index_of: impl Fn(u64) -> Option<usize> + 'static,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let Some(held) = crate::ui::rich_text::held_row(cx) else { return };
                let viewport = list.viewport_bounds();
                if !viewport.contains(&event.position) {
                    return;
                }
                let Some(row) = index_of(held).and_then(|index| list.bounds_for_item(index)) else { return };
                let moved = event.delta.pixel_delta(px(20.)).y;
                let room = if moved < px(0.) {
                    row.bottom() - (viewport.top() + px(top) + HELD_ROW_IN_SIGHT)
                } else {
                    viewport.bottom() - px(bottom) - HELD_ROW_IN_SIGHT - row.top()
                };
                let room = room.max(px(0.));
                if moved.abs() <= room {
                    return;
                }
                cx.stop_propagation();
                list.scroll_by(if moved < px(0.) { room } else { -room });
                window.refresh();
            });
        },
    )
    .absolute()
    .size_0()
}

/// A member's face where `chat_faces` stands it: the circle, the pointer's room over it, and what
/// its card is opened from.
struct PlacedFace {
    member: ChipMember,
    circle: Bounds<Pixels>,
    hitbox: Hitbox,
    owner: ElementId,
}

/// Fades what is behind the composer out from the middle of its box down to the area's bottom.
/// `room` is the composer's, with the gaps around it.
pub fn fade_behind_composer(room: f32, in_panel: bool, background: Hsla) -> Div {
    let gap = crate::thread::composer_bottom_gap(in_panel);
    let composer_box = (room - crate::thread::COMPOSER_GAP - gap).max(0.);
    div().absolute().left_0().right_0().bottom_0().h(px(gap + composer_box / 2.)).bg(linear_gradient(
        0.,
        linear_color_stop(background, 0.),
        linear_color_stop(background.opacity(0.), 1.),
    ))
}

/// The faces of a group chat's members over the rows, each in a circle outlined as its bubbles are,
/// beside the last bubble of its run, in the column `width` wide. As Telegram's avatars, a face
/// rides the composer's top, as far over it as the jump to the end, held beside its run's bubbles.
/// The composer starts `COMPOSER_GAP` into `bottom`. A face is a button that drops its bot's card,
/// filled in its outline's colour under the pointer or while the card is open.
fn chat_faces(
    list: ListState,
    items: Rc<Vec<Item>>,
    rows: Rc<Vec<Arc<RowModel>>>,
    width: f32,
    bottom: f32,
) -> Canvas<Vec<PlacedFace>> {
    let side = px(rows::CHAT_FACE);
    canvas(
        move |bounds, window, _| {
            let over_composer = if bottom > 0. { crate::thread::COMPOSER_GAP - JUMP_BUTTON_GAP } else { 0. };
            let line = f32::from(bounds.bottom()) - bottom + over_composer;
            let left = bounds.center().x - px(width / 2.);
            let scale = window.scale_factor();
            placed_faces(&list, &items, &rows, line)
                .into_iter()
                .map(|(member, row_id, top)| {
                    let top = ((top + 0.001) * scale).floor() / scale;
                    let circle = Bounds::new(point(left, px(top)), size(side, side));
                    let hitbox = window.insert_hitbox(circle.intersect(&bounds), HitboxBehavior::Normal);
                    let owner = ElementId::Name(format!("chat-face-{row_id}").into());
                    PlacedFace { member: member.clone(), circle, hitbox, owner }
                })
                .collect()
        },
        move |bounds, faces: Vec<PlacedFace>, window, cx| {
            let border = colors(cx).border;
            let inset = px((rows::CHAT_FACE - AVATAR_FACE.side()) / 2.);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for face in &faces {
                    let url = super::mention_cards::member_url(&face.member.bot_id);
                    let lit = face.hitbox.is_hovered(window) || super::mention_cards::holds(&face.owner, &url, cx);
                    let fill = if lit { border } else { transparent_black() };
                    window.paint_quad(quad(face.circle, side / 2., fill, px(1.), border, BorderStyle::Solid));
                    let drawn = Bounds::new(
                        face.circle.origin + point(inset, inset),
                        size(px(AVATAR_FACE.side()), px(AVATAR_FACE.side())),
                    );
                    let color = crate::ui::bot_face::face_color(&face.member.color, cx);
                    crate::ui::bot_face::paint_face_in(&face.member.drawing, color, drawn, window);
                }
            });
            for face in faces {
                let (hover, hovered) = (face.hitbox.clone(), face.hitbox.is_hovered(window));
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                    if phase == DispatchPhase::Bubble && hover.is_hovered(window) != hovered {
                        window.refresh();
                    }
                });
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !face.hitbox.is_hovered(window)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    let url = super::mention_cards::member_url(&face.member.bot_id);
                    super::mention_cards::toggle_at(face.owner.clone(), face.circle, &url, window, cx);
                });
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Each face to show beside the last bubble of a run whose rows reach above `line`, with the id of
/// that bubble's row and its top in the window, held between the top of the run's first bubble and
/// the bottom of its last. The parts of a run the list hasn't laid out are above or below the
/// viewport.
fn placed_faces<'a>(
    list: &ListState,
    items: &[Item],
    rows: &'a [Arc<RowModel>],
    line: f32,
) -> Vec<(&'a ChipMember, &'a str, f32)> {
    let part = |index: usize| match items.get(index) {
        Some(Item::Row(row)) => rows.get(*row).and_then(|model| Some((model.as_ref(), model.row.bubble.as_ref()?))),
        _ => None,
    };
    let mut faces = Vec::new();
    let mut index = list.logical_scroll_top().item_ix;
    while let Some(bounds) = list.bounds_for_item(index)
        && f32::from(bounds.top()) < line
    {
        let Some((model, bubble)) = part(index) else {
            index += 1;
            continue;
        };
        let top = match bubble.first {
            true => f32::from(bounds.top()) + rows::bubble_above(bubble, model.row.under_line),
            false => f32::NEG_INFINITY,
        };
        let mut last = index;
        while last + 1 < items.len() && !part(last).is_some_and(|(_, bubble)| bubble.last) {
            last += 1;
        }
        index = last + 1;
        let Some((model, member)) =
            part(last).and_then(|(model, bubble)| Some((model, bubble.member.as_ref().filter(|_| bubble.last)?)))
        else {
            continue;
        };
        let bottom = list.bounds_for_item(last).map_or(f32::INFINITY, |bounds| f32::from(bounds.bottom()));
        faces.push((member, model.row.id.as_str(), rows::chat_face_top(top, bottom, line)));
    }
    faces
}

/// How many frames a reveal waits for its row to arrive and its match to be painted.
const REVEAL_FRAMES: u32 = 30;
/// A match this near the end of a cut message is under its fade, so the message opens.
const CUT_ROOM: f32 = 60.;

/// The match of finding in the thread being scrolled to: its row, where it is in the row's text
/// and what is lit there, the image or the video it lights, whether the row was brought into the
/// viewport yet, and for how many frames it waited.
struct Reveal {
    row_id: String,
    range: Option<[u32; 2]>,
    lit: Option<Lit>,
    media: Option<String>,
    placed: bool,
    frames: u32,
}

/// How long what a reveal lights holds, the outline of a reply its chip brought into sight or the
/// ring around a picture Show in Chat did, then how long it fades.
pub const LIGHT_HOLD: Duration = LIT_FOR.saturating_sub(LIGHT_FADE);
pub const LIGHT_FADE: Duration = Duration::from_millis(800);
/// How long the ring around a picture Show in Chat lit takes to grow before it holds.
pub const RING_GROW: Duration = Duration::from_millis(200);
/// How far the outline is from what a reply without a bubble shows, above and below it, then at its
/// sides, where it stays off the edge of the composer's box.
const OUTLINE_REACH: f32 = 8.;
const OUTLINE_SIDE_REACH: f32 = 12.;
const OUTLINE_WIDTH: f32 = 1.;

/// A row's part of the outline around a reply its chip brought into sight, from when it was lit:
/// the sides, with the top on the reply's first row and the bottom on its last, off
/// the row's content, which `top` and `bottom` are inset by. It holds, then fades.
fn reply_outline(top: Option<f32>, bottom: Option<f32>, row_id: &str, at: Instant, cx: &App) -> AnyElement {
    let place = div()
        .top(px(top.map_or(0., |inset| inset - OUTLINE_REACH)))
        .bottom(px(bottom.map_or(0., |inset| inset - OUTLINE_REACH)))
        .left(px(-OUTLINE_SIDE_REACH))
        .right(px(-OUTLINE_SIDE_REACH));
    outline_part(place, px(Radius::LG), top.is_some(), bottom.is_some(), row_id, at, cx)
}

/// A row's part of the outline on the edge of the bubble of a message its chip brought into sight,
/// open where the bubble goes on in the rows above or below it.
pub(super) fn bubble_outline(
    radius: Pixels,
    top: bool,
    bottom: bool,
    row_id: &str,
    at: Instant,
    cx: &App,
) -> AnyElement {
    outline_part(div().inset_0(), radius, top, bottom, row_id, at, cx)
}

fn outline_part(
    place: Div,
    radius: Pixels,
    top: bool,
    bottom: bool,
    row_id: &str,
    at: Instant,
    cx: &App,
) -> AnyElement {
    let whole = LIGHT_HOLD + LIGHT_FADE;
    let left = whole.saturating_sub(at.elapsed());
    let start = 1. - left.as_secs_f32() / whole.as_secs_f32();
    let held = LIGHT_HOLD.as_secs_f32() / whole.as_secs_f32();
    let edge = px(OUTLINE_WIDTH);
    place
        .absolute()
        .border_color(colors(cx).find_current)
        .border_l(edge)
        .border_r(edge)
        .when(top, |outline| outline.border_t(edge).rounded_t(radius))
        .when(bottom, |outline| outline.border_b(edge).rounded_b(radius))
        .with_animation(
            SharedString::from(format!("outline-{row_id}-{at:?}")),
            Animation::new(left.max(Duration::from_millis(1))),
            move |outline, delta| {
                let progress = start + (1. - start) * delta;
                outline.opacity(if progress < held { 1. } else { (1. - progress) / (1. - held) })
            },
        )
        .into_any_element()
}

/// The image or the video Show in Chat lit in a row, and since when: not yet while its picture is
/// still coming.
#[derive(Clone)]
pub struct LitMedia {
    pub row_id: String,
    pub media: String,
    /// When its ring started, once the picture was there.
    pub at: Option<Instant>,
    /// When the reveal landed: a picture that doesn't come by the time Show in Chat gives up never rings.
    pub since: Instant,
}

/// The list as its bounce sees it: at its top only once its first item is. The list counts the
/// rows above that it hasn't measured yet as no height, which would look like the top while a
/// fast scroll outruns its measuring.
#[derive(Clone)]
struct Bounded(ListState);

impl ScrollbarHandle for Bounded {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        let offset = self.0.scroll_px_offset_for_scrollbar();
        if offset.y == px(0.) && self.0.logical_scroll_top().item_ix > 0 {
            return point(px(0.), px(-1.));
        }
        offset
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set_offset_from_scrollbar(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        ScrollbarHandle::content_size(&self.0)
    }
}

/// The element fading in from when its row streamed in.
pub fn fade_in(element: impl IntoElement, id: SharedString, at: Instant) -> impl IntoElement {
    let left = FADE.saturating_sub(at.elapsed());
    let start = 1. - left.as_secs_f32() / FADE.as_secs_f32();
    div().child(element).with_animation(
        id,
        Animation::new(left.max(Duration::from_millis(1))),
        move |element, delta| element.opacity(start + (1. - start) * delta),
    )
}
