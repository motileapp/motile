//! Where messages are written. A strip above says what the agent waits for or that it is
//! monitoring. Under the text, attaching is on one side and on the other, by the send button,
//! the model, the reasoning effort and how much the agent may do without asking, which open the
//! picker. A strip below says where the thread works: the server, the folder and the branch.

pub mod attachments;
pub mod children;
pub mod dictation;
pub mod picker;
mod questions;
pub mod room;
mod skills;
mod strips;
mod unlinked;

use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Enter, InputEvent, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use lyon::tessellation::LineCap;
use motile_core::api::Section;
use motile_core::bots::groups::MemberView;
use motile_core::link::State;
use motile_protocol::wire::{Access, Interruption};

use self::picker::{ComposerTarget, ModelPicker, Opens};
use self::strips::{
    BranchPicker, StripRoom, agents_strip, context_strip, interruption_strip, monitoring_strip, waiting_strip,
};
use crate::models::{ComposerPickerPart, ThreadInfo, access_label, section_label};
use crate::store::dictation::{Hold, Phase, hold_zone};
use crate::store::{ComposerScope, Store};
use crate::theme::{self, ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::control::Look;
use crate::ui::menu::{Anchor, Menu};
use crate::ui::parts::TriggerBounds;
use crate::ui::{ActionButton, GatewayMark, Variant, edges, icons, logos, text_width};

pub const RADIUS: f32 = theme::Radius::XXL;
/// The text's font and line, as the Mac sets them: 14 with 3 between lines.
pub const TEXT_SIZE: TextSize = TextSize::Md;
pub const LINE_HEIGHT: f32 = 20.;
/// The room above the first line and under the last, which puts the lines where the Mac's are:
/// its lines are only spaced between each other.
const TEXT_TOP: f32 = 2.;
const TEXT_BOTTOM: f32 = 1.;
/// Two lines, so the composer only grows when a third one starts.
const MIN_TEXT_HEIGHT: f32 = LINE_HEIGHT * 2. + TEXT_TOP + TEXT_BOTTOM;
const MAX_TEXT_HEIGHT: f32 = 220.;
/// The room from the composer's sides to the text, less the text's own.
const TEXT_SIDE: f32 = 12.;
/// The room the text field keeps on its sides, which the text dictation shows in its place keeps
/// too.
const TEXTAREA_INSET: f32 = 4.;
/// The room between the model's or the access's symbol and its words.
const MENU_GAP: f32 = 5.;
/// How long the plus takes to turn into the cross and back.
const DICTATION_TURN: Duration = Duration::from_millis(250);
/// The least room between the attach button and the settings.
const SPACER: f32 = 10.;
/// How far the archived or snoozed banner's round button stands from the composer's top and side.
const BANNER_BUTTON_INSET: f32 = 5.;
/// The room on either side of a divider of the settings. The next part's symbol is already drawn
/// out to its edge, so it needs no more room than the words or symbol before the divider.
const DIVIDER_ROOM: f32 = 12.;

/// How much the settings under the text say of what they are set to, the first of these that
/// fits, as the Mac's `ComposerSettingsFit`: their words go one part at a time as room runs out.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
enum SettingsFit {
    /// The model with its account, the effort with the context window, and the access.
    #[default]
    All,
    /// The access is its symbol.
    NoAccess,
    /// The effort is its symbol, by the context window.
    NoEffort,
    /// The model is its short name, without its account.
    ShortModel,
    /// The model is its symbol too.
    Symbols,
}

/// How wide the words the settings give up are: the access's, the effort's beside the context
/// window, what the model's label has past its short name, and the short name's.
#[derive(Clone, Copy, Debug, Default)]
struct SettingsWords {
    access: f32,
    effort: f32,
    account: f32,
    model: f32,
}

impl SettingsFit {
    const ORDER: [SettingsFit; 5] =
        [SettingsFit::All, SettingsFit::NoAccess, SettingsFit::NoEffort, SettingsFit::ShortModel, SettingsFit::Symbols];

    /// The words it leaves out of all of them.
    fn hidden(self, words: SettingsWords) -> f32 {
        let parts = [words.access, words.effort, words.account, words.model];
        let count = Self::ORDER.iter().position(|fit| *fit == self).unwrap_or(0);
        parts[..count].iter().sum()
    }

    /// The first that fits in `room`, for settings that were `menus` wide when `drawn`.
    fn fitting(menus: f32, drawn: SettingsFit, words: SettingsWords, room: f32) -> Self {
        let full = menus + drawn.hidden(words);
        Self::ORDER.into_iter().find(|fit| full - fit.hidden(words) <= room).unwrap_or(SettingsFit::Symbols)
    }
}

/// How wide the parts of the row under the text were last drawn, to tell whether the settings
/// fit with their words.
#[derive(Clone, Copy, Default)]
struct RowWidths {
    /// The settings, and how much of their words they were drawn with.
    menus: f32,
    fit: SettingsFit,
    /// The attach button, and the buttons on the right.
    attach: f32,
    buttons: f32,
}

pub struct Composer {
    store: Entity<Store>,
    /// Which thread it writes in: the open thread's or draft's, or a side chat's.
    scope: ComposerScope,
    text: Entity<TextareaState>,
    /// What the text was loaded from: the draft or thread it belongs to, the counts that say it
    /// changed outside the composer or should take the keyboard, and the question it answers.
    loaded: (String, u64, u64, u64, Option<(String, usize)>),
    branch_anchor: Anchor,
    branch_picker: Option<Entity<BranchPicker>>,
    /// The settings button's background, which the picker opens over.
    settings_anchor: Anchor,
    picker: Option<Entity<ModelPicker>>,
    placeholder_shown: String,
    /// Redraws the strips' times: every second while the agent monitors, every 30 seconds while
    /// an interruption says when the thread goes on.
    ticker: Option<(u64, Task<()>)>,
    row: Rc<Cell<RowWidths>>,
    /// How tall the strips above and under the box were last drawn, for the outline that casts
    /// their shadow.
    strips: Rc<Cell<(f32, f32)>>,
    /// How tall what scrolls in the waiting strip was last drawn, which grows by the room above
    /// the composer and shrinks by what it lacks.
    strip_scroll: Rc<Cell<f32>>,
    /// The draft's worktree and its project's git state as last seen, which say when to ask what
    /// the worktree would start at.
    worktree_key: Option<String>,
    project_git: Option<motile_protocol::wire::GitStatus>,
    /// The project and the composer's thread whose skills were last listed ahead of the menu.
    skills_key: Option<((String, String), String)>,
    /// How wide the composer is, as the thread lays it out.
    pub width: f32,
    skills: skills::SkillTyping,
    /// The microphone, which what dictation needs opens over, and that popover's keys.
    mic_bounds: TriggerBounds,
    /// The box's top in the window, which a held microphone's pointer is measured from.
    box_top: Rc<Cell<f32>>,
    offer_focus: FocusHandle,
    offer_open: bool,
    /// What dictation heard after the draft, as it comes in, and where it scrolls to.
    pending: dictation::PendingSweep,
    pending_scroll: ScrollHandle,
    /// Redraws the wave and the time while dictation records.
    recording: Option<Task<()>>,
    /// Dictation was on in this composer when last seen, and when it last started or ended, which
    /// the controls turn from.
    dictating: bool,
    turned: Option<Instant>,
    _subscriptions: Vec<Subscription>,
}

impl Composer {
    pub fn new(store: Entity<Store>, scope: ComposerScope, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 11).placeholder("Ask anything"));
        let subscriptions = vec![
            cx.observe_in(&store, window, |this, _, window, cx| this.follow_store(window, cx)),
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.tighten_after_chip(window, cx);
                    let value = text.read(cx).value().to_string();
                    this.write(value, cx);
                    this.report_chips(cx);
                    this.chipify_typed(window, cx);
                }
                InputEvent::Focus => {
                    let scope = this.scope.clone();
                    this.store.update(cx, |store, _| store.typing_in = scope);
                    this.report(window, cx);
                }
                InputEvent::Blur => this.report(window, cx),
                _ => {}
            }),
            cx.observe_in(&text, window, |this, _, window, cx| this.report(window, cx)),
        ];
        let picked = store.read(cx).skills.pick.as_ref().map_or(0, |pick| pick.id);
        // A side chat's composer takes the keys when it is opened to, not whenever its tab shows.
        let loaded = match &scope {
            ComposerScope::Main => (String::new(), u64::MAX, u64::MAX, u64::MAX, None),
            ComposerScope::SideChat(thread_id) => (thread_id.clone(), u64::MAX, 0, 0, None),
        };
        let mut composer = Self {
            store,
            scope,
            text,
            loaded,
            branch_anchor: Anchor::default(),
            branch_picker: None,
            settings_anchor: Anchor::default(),
            picker: None,
            placeholder_shown: String::new(),
            ticker: None,
            row: Rc::default(),
            strips: Rc::default(),
            strip_scroll: Rc::default(),
            worktree_key: None,
            project_git: None,
            skills_key: None,
            width: theme::CONTENT_WIDTH,
            skills: skills::SkillTyping::after(picked),
            mic_bounds: cx.new(|_| None),
            box_top: Rc::default(),
            offer_focus: cx.focus_handle(),
            offer_open: false,
            pending: dictation::PendingSweep::default(),
            pending_scroll: ScrollHandle::new(),
            recording: None,
            dictating: false,
            turned: None,
            _subscriptions: subscriptions,
        };
        composer.follow_store(window, cx);
        composer
    }

    /// Keeps what is written in the store. Only whether there is anything to send is shown
    /// outside the composer, and an answer to a question, so only those changes are told.
    fn write(&self, value: String, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            let before = store.draft(&self.scope);
            if before == value {
                return;
            }
            let told = store.asking(&self.scope).is_some() || before.trim().is_empty() != value.trim().is_empty();
            store.set_draft(&self.scope, value);
            if self.scope == ComposerScope::Main {
                store.read_answering(cx);
            }
            if told {
                cx.notify();
            }
        });
    }

    /// Return sends; with Shift or Option it is a line break. While an input method is composing,
    /// Return belongs to it.
    fn on_enter(&mut self, action: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if action.shift || self.composing(window, cx) {
            return;
        }
        cx.stop_propagation();
        let scope = self.scope.clone();
        self.store.update(cx, |store, cx| {
            match store.dictation_phase(&scope) {
                Some(_) => store.stop_dictation(true, cx),
                None => store.send_message(&scope, false, cx),
            }
            cx.notify();
        });
    }

    /// Option-Return and Control-Return are line breaks too, which no key binding of the text has.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if event.keystroke.key != "enter" || !(modifiers.alt || modifiers.control) || self.composing(window, cx) {
            return;
        }
        cx.stop_propagation();
        self.text.update(cx, |text, cx| text.insert("\n", window, cx));
        let value = self.text.read(cx).value().to_string();
        self.write(value, cx);
    }

    fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.text.update(cx, |text, cx| text.marked_text_range(window, cx).is_some())
    }

    /// A click in the composer's empty room starts typing where the cursor was.
    fn press_beside_text(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.read(cx).input_bounds().contains(&position) {
            return;
        }
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// Shows the text of the draft or thread that is open, and takes the keyboard when it opens.
    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let scope = &self.scope;
        let main = *scope == ComposerScope::Main;
        let asked = store.asking(scope).map(|approval| (approval.id.clone(), store.question_index(approval)));
        let (version, focus) = store.composer_counts(scope);
        let blur = if main { store.blur_composer } else { 0 };
        let key = (store.composer_key(scope), version, focus, blur, asked);
        let placeholder = self.placeholder(cx);
        let wants_picker = main && store.shows_branches;
        let wants_settings = store.composer_picker.is_some() && store.composer_picker_scope == *scope;
        let tick = self.tick_period(cx);
        let left_dictation = key.0 != self.loaded.0 && store.dictation.scope.as_ref() == Some(scope);
        let offered = store.dictation.offered.as_ref() == Some(scope);
        let recording = store.dictation_phase(scope) == Some(Phase::Recording);
        let dictating = store.dictation_phase(scope).is_some();
        if self.loaded != key {
            let draft = store.draft(scope);
            let chipped = store.skills.chipped.clone().filter(|(text, _)| *text == draft);
            let left = key.0 != self.loaded.0;
            let (focus, blur) = (left || key.2 != self.loaded.2, key.3 != self.loaded.3);
            self.loaded = key;
            if left && main {
                self.store.update(cx, |store, _| store.skills.answering = None);
            }
            let loads = self.text.update(cx, |text, cx| {
                let loads = text.value().as_ref() != draft;
                if loads {
                    let end = draft.len();
                    text.set_value(draft, window, cx);
                    text.set_selected_range(end..end, cx);
                }
                if focus {
                    text.focus(window, cx);
                }
                loads
            });
            if let Some((text, spans)) = chipped.filter(|_| loads) {
                skills::put_chips(&self.text, &text, spans, true, window, cx);
            }
            if blur {
                window.blur(cx);
            }
            if loads || focus {
                self.loaded_text(window, cx);
            }
        }
        self.follow_skills(window, cx);
        if self.placeholder_shown != placeholder {
            self.placeholder_shown = placeholder.clone();
            self.text.update(cx, |text, cx| text.set_placeholder(placeholder, window, cx));
        }
        if wants_picker && self.branch_picker.is_none() {
            let store = self.store.clone();
            self.branch_picker = Some(cx.new(|cx| BranchPicker::new(store, window, cx)));
        } else if !wants_picker {
            self.branch_picker = None;
        }
        if main {
            crate::ui::popover_shown("branch-picker", wants_picker, cx);
        }
        if wants_settings && self.picker.is_none() {
            let (store, button, scope) = (self.store.clone(), self.settings_anchor.clone(), self.scope.clone());
            let target = std::rc::Rc::new(ComposerTarget { store: store.clone(), scope });
            self.picker = Some(cx.new(|cx| ModelPicker::new(store, button, target, Opens::Above, window, cx)));
        } else if !wants_settings {
            self.picker = None;
        }
        let picker = if main { "composer-picker" } else { "side-chat-composer-picker" };
        crate::ui::popover_shown(picker, wants_settings, cx);
        self.tick(tick, cx);
        if self.dictating != dictating && !left_dictation {
            self.turned = Some(Instant::now());
        }
        self.dictating = dictating;
        self.follow_dictation(left_dictation, offered, recording, window, cx);
        self.follow_worktree_start(cx);
        self.follow_skills_key(cx);
        cx.notify();
    }

    /// Drops the dictation of a draft or thread the composer no longer shows, gives the keys to
    /// what dictation needs once it opens, and redraws the wave while it records.
    fn follow_dictation(
        &mut self,
        left: bool,
        offered: bool,
        recording: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if left {
            let scope = self.scope.clone();
            self.store.update(cx, |store, cx| {
                store.leave_dictation(&scope, cx);
                cx.notify();
            });
        }
        if offered && !self.offer_open {
            window.focus(&self.offer_focus, cx);
        }
        self.offer_open = offered;
        let name = if self.scope == ComposerScope::Main { "dictation-offer" } else { "side-chat-dictation-offer" };
        crate::ui::popover_shown(name, offered, cx);
        if !recording {
            self.recording = None;
            return;
        }
        if self.recording.is_some() {
            return;
        }
        self.recording = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
    }

    /// Has the skills of the composer's project listed once it has one, before its menu opens, and
    /// again for each thread it writes in.
    fn follow_skills_key(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let key = store.composer_skills_key(&self.scope).map(|key| (key, store.composer_key(&self.scope)));
        if key == self.skills_key {
            return;
        }
        self.skills_key = key;
        let scope = self.scope.clone();
        self.store.update(cx, |store, _| store.prefetch_skills(&scope));
    }

    /// Asks what the draft's worktree would start at when it is another one, fetching first, and
    /// again without fetching when its project's git state changes.
    fn follow_worktree_start(&mut self, cx: &mut Context<Self>) {
        if self.scope != ComposerScope::Main {
            return;
        }
        let store = self.store.read(cx);
        let key = store.draft_worktree_key();
        let git = store.composer_project(&self.scope).and_then(|project| project.git);
        let fetch = key != self.worktree_key;
        let changed = git != self.project_git;
        self.worktree_key = key.clone();
        self.project_git = git;
        if key.is_none() || !(fetch || changed) {
            return;
        }
        self.store.update(cx, |store, _| store.read_worktree_start(fetch));
    }

    /// How often a strip's time changes, in seconds, while one shows a time.
    fn tick_period(&self, cx: &App) -> Option<u64> {
        if self.scope != ComposerScope::Main {
            return None;
        }
        let store = self.store.read(cx);
        let thread = store.selected_thread()?;
        if store.activity.monitoring {
            return Some(1);
        }
        interruption(thread, store).map(|_| 30)
    }

    fn tick(&mut self, period: Option<u64>, cx: &mut Context<Self>) {
        let Some(period) = period else {
            self.ticker = None;
            return;
        };
        if self.ticker.as_ref().is_some_and(|(running, _)| *running == period) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(period)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        self.ticker = Some((period, task));
    }

    fn placeholder(&self, cx: &App) -> String {
        let (store, scope) = (self.store.read(cx), &self.scope);
        let main = *scope == ComposerScope::Main;
        let asks = if main { "Ask anything" } else { "Ask on the side" };
        let Some(server) = store.composer_server(scope) else { return asks.into() };
        let thread = store.composer_thread(scope).filter(|_| main);
        if thread.is_some_and(ThreadInfo::is_archived) {
            return "Message to bring it back".into();
        }
        if thread.is_some_and(|thread| thread.section == Section::Snoozed) {
            return "Message to wake it".into();
        }
        if server.state == State::ClientOutdated {
            return format!("Update the app to reach {}", server.short_name);
        }
        if server.state == State::ServerOutdated {
            return format!("Update {} to continue", server.short_name);
        }
        if server.state == State::Off {
            return format!("{} is off", server.short_name);
        }
        if !server.connected() {
            return format!("Waiting for {}", server.short_name);
        }
        if server.models.is_empty() && server.known {
            return "Install Claude Code, Codex, Antigravity or OpenCode".into();
        }
        if store.asking(scope).is_some() {
            return "Type your own answer".into();
        }
        if store.composer_activity(scope).running {
            return "Send a follow-up".into();
        }
        if let Some(bot) = store.selected_bot().filter(|_| main) {
            return format!("Message {}", bot.bot.name);
        }
        if let Some(group) = store.selected_group().filter(|_| main) {
            return format!("Message {}", group.group.title);
        }
        asks.into()
    }

    /// Says the open thread is archived or snoozed, with the way back: a round button tucked into
    /// the composer's corner.
    fn put_away_banner(&self, thread: &ThreadInfo, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let c = colors(cx);
        let (store, id) = (self.store.clone(), thread.id.clone());
        let (title, action) = match (thread.section, thread.snoozed_until) {
            (Section::Archived, _) => ("Archived".to_string(), "Unarchive"),
            (Section::Snoozed, Some(until)) => (format!("Snoozed until {}", crate::format::stamp(until)), "Wake"),
            _ => return None,
        };
        let (_, symbol) = section_label(thread.section);
        let section = thread.section;
        Some(
            div()
                .pl(px(16.))
                .pr(px(BANNER_BUTTON_INSET))
                .pt(px(BANNER_BUTTON_INSET))
                .mb(px(-BANNER_BUTTON_INSET))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(TextSize::Xs)
                .text_color(c.foreground)
                .children(symbol.map(|symbol| icons::symbol(symbol, IconSize::Sm).text_color(c.foreground)))
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().flex_1())
                .child(ActionButton::new("bring-back", action).link().round(true).surface(Surface::Composer).on_click(
                    move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            if section == Section::Snoozed {
                                store.wake(std::slice::from_ref(&id));
                            } else {
                                store.set_archived(std::slice::from_ref(&id), false, false, cx);
                            }
                            cx.notify();
                        })
                    },
                )),
        )
    }

    /// How much of their words the settings under the text have room for, as the Mac's
    /// `ViewThatFits` picks: from how wide they were last drawn, and how wide their words are.
    fn settings_fit(&self, window: &mut Window, cx: &App) -> SettingsFit {
        let (store, scope) = (self.store.read(cx), &self.scope);
        let words = |text: &str, window: &mut Window| {
            text_width(text, ControlSize::Regular.text_size(), FontWeight::MEDIUM, window) + MENU_GAP
        };
        let mut widths =
            SettingsWords { access: words(access_label(store.composer_access(scope)), window), ..Default::default() };
        let effort = store.composer_effort(scope);
        let context = store.composer_context(scope).map(|context| context.label);
        if effort.is_some() {
            widths.effort = words(&effort_words(effort.as_deref(), context.as_deref()), window)
                - context.map_or(0., |context| words(&context, window));
        }
        if store.composer_model(scope).is_some() {
            let mark = crate::ui::gateway_mark_width_as(
                ControlSize::Regular.text_size(),
                ControlSize::Regular.symbol(),
                store.composer_gateway_mark(scope),
            );
            let short = words(&store.composer_model_short_name(scope).unwrap_or_default(), window) + mark;
            let label = words(&store.composer_model_label(scope).unwrap_or_default(), window) + mark;
            widths.account = (label - short).max(0.);
            widths.model = short;
        }
        let row = self.row.get();
        SettingsFit::fitting(row.menus, row.fit, widths, self.width - SPACER - row.attach - row.buttons)
    }

    /// The row under the text: attaching on one side, the settings by the send button on the
    /// other. When it is too narrow for all of it, the settings give up their words one part at a
    /// time. The space between its controls and around them is their
    /// margins, so each takes clicks up to the next one and to the composer's edges.
    fn controls(&self, fit: SettingsFit, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let phase = self.store.read(cx).dictation_phase(&self.scope);
        let dictating = phase.is_some();
        let recording = phase == Some(Phase::Recording);
        let dictates = dictating || self.store.read(cx).voice.offered();
        let turning =
            self.turned.map(|at| at.elapsed().as_secs_f32() / DICTATION_TURN.as_secs_f32()).filter(|t| *t < 1.);
        if turning.is_some() {
            window.request_animation_frame();
        }
        let shown = turning.map_or(1., crate::ui::ease_out);
        let turned = if dictating { shown } else { 1. - shown };
        let hold = self.store.read(cx).dictation.hold.filter(|_| dictating);
        let pressing = self.store.read(cx).dictation.pressing();
        let scope_index = usize::from(self.scope != ComposerScope::Main);
        let stops = crate::ui::motion::eased(
            ("dictation-mic-stops", scope_index),
            if recording && hold.is_none() && !pressing { 1. } else { 0. },
            DICTATION_TURN,
            window,
            cx,
        );
        let mut grows = |key: &'static str, shown: bool| {
            crate::ui::motion::eased((key, scope_index), if shown { 1. } else { 0. }, DICTATION_TURN, window, cx)
        };
        let shown = [
            grows("dictation-first-plus", hold.is_none()),
            grows("dictation-first-square", matches!(hold, Some(Hold::Send | Hold::Stop))),
            grows("dictation-first-cross", hold == Some(Hold::Cancel)),
        ];
        let attach = {
            let store = self.store.clone();
            let scope = self.scope.clone();
            let variant = hold.map_or(Variant::Ghost, dictation::hold_variant);
            let tint = match hold {
                None => Some(c.foreground),
                Some(Hold::Send) => Some(c.muted_foreground),
                Some(_) => None,
            };
            let mut look = Look::new(variant, ControlSize::Regular);
            look.tint = tint;
            let picture = dictation::first_glyph(turned, shown, look.foreground(false, c));
            ActionButton::new("attach", "")
                .picture(picture)
                .help(if dictating { "Cancel dictation" } else { "Attach files" })
                .variant(variant)
                .round(true)
                .tint(tint)
                .surface(Surface::Composer)
                .margin(margin(8., 1.))
                .on_click(move |_, _, cx| match dictating {
                    true => store.update(cx, |store, cx| {
                        store.cancel_dictation();
                        cx.notify();
                    }),
                    false => choose_files(store.clone(), scope.clone(), cx),
                })
        };
        let measured = |part: fn(&mut RowWidths) -> &mut f32, row: Rc<Cell<RowWidths>>, fit: Option<SettingsFit>| {
            canvas(
                move |bounds, window, _| {
                    let mut widths = row.get();
                    let width = f32::from(bounds.size.width);
                    let changed = fit.is_some_and(|fit| widths.fit != fit);
                    if (*part(&mut widths) - width).abs() > 0.5 || changed {
                        *part(&mut widths) = width;
                        if let Some(fit) = fit {
                            widths.fit = fit;
                        }
                        row.set(widths);
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        };
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .child(measured(|row| &mut row.attach, self.row.clone(), None))
                    .child(attach),
            )
            .when(dictating, |row| row.child(dictation::strip(&self.store, cx).flex_1().min_w_0()))
            .when(!dictating, |row| {
                // A bot runs the model its settings give it, and a group chat's members each their own.
                let in_chat = self.scope == ComposerScope::Main && {
                    let store = self.store.read(cx);
                    store.selected_bot().is_some() || store.selected_group().is_some()
                };
                row.child(self.typing_area("controls-room", cx).flex_1().min_w(px(SPACER)).self_stretch()).when(
                    !in_chat,
                    |row| {
                        row.child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .flex()
                                .child(measured(|row| &mut row.menus, self.row.clone(), Some(fit)))
                                .child(self.settings_button(fit, window, cx)),
                        )
                    },
                )
            })
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(measured(|row| &mut row.buttons, self.row.clone(), None))
                    .when(dictates, |buttons| {
                        buttons.child(dictation::mic_button(
                            &self.store,
                            &self.scope,
                            stops,
                            &self.mic_bounds,
                            &self.offer_focus,
                            window,
                            cx,
                        ))
                    })
                    .child(self.send_buttons(cx)),
            )
            .into_any_element()
    }

    /// The model with its account, the effort with the context window, how full the context is,
    /// and the access: one button that opens the picker which chooses all of them.
    fn settings_button(&self, fit: SettingsFit, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = ElementId::from(format!("composer-settings-{}", self.store.read(cx).composer_key(&self.scope)));
        let hovered = crate::ui::hover_state(&id, window, cx);
        let lit = *hovered.read(cx);
        let c = colors(cx);
        let store = self.store.read(cx);
        let model = store.composer_model(&self.scope);
        let effort = store.composer_effort(&self.scope);
        let context = store.composer_context(&self.scope).map(|context| context.label);
        let access = store.composer_access(&self.scope);
        let fill = store.composer_context_fill(&self.scope);
        let open = store.composer_picker.is_some() && store.composer_picker_scope == self.scope;
        let disabled = store.composer_models(&self.scope).is_empty() || crate::ui::inert(cx);
        let help = store.shortcuts.help("Model, effort and access", "modelPicker.toggle");
        let gateway_mark = store.composer_gateway_mark(&self.scope);
        let model_title = match fit {
            _ if model.is_none() => Some("No agent".to_string()),
            SettingsFit::ShortModel => store.composer_model_short_name(&self.scope),
            SettingsFit::Symbols => None,
            _ => store.composer_model_label(&self.scope),
        };
        let effort_title = match fit < SettingsFit::NoEffort {
            true => Some(effort_words(effort.as_deref(), context.as_deref())),
            false => context.clone(),
        };
        let mut look = Look::new(Variant::Ghost, ControlSize::Regular);
        look.surface = Surface::Composer;
        look.selected = open;
        let group = SharedString::from("composer-settings");
        let symbol = ControlSize::Regular.symbol();
        let logo = model.as_ref().map(|model| logos::agent_icon(model.agent, symbol, cx));
        let divider = || settings_divider(c.border_composer_stronger);
        let store = self.store.clone();
        div()
            .id(id)
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .pt(px(8.))
            .pb(px(8.))
            .pl(px(1.))
            .cursor_default()
            .when(disabled, |button| button.opacity(c.opacity(theme::Opacity::Disabled)))
            // The shortcut opens the open thread's picker, never a side chat's.
            .when(self.scope == ComposerScope::Main, |button| {
                let store = self.store.clone();
                button.child(crate::keyboard::target_pressing("modelPicker.toggle", move |_, cx| {
                    toggle_picker(&store, &ComposerScope::Main, cx)
                }))
            })
            .child(
                div()
                    .id("face")
                    .relative()
                    .h(px(ControlSize::Regular.height()))
                    .px(px(ControlSize::Regular.padding()))
                    .flex()
                    .items_center()
                    .rounded(px(look.radius()))
                    .bg(look.fill(false, c))
                    .text_color(look.foreground(lit && !disabled, c))
                    .when(!disabled, |face| {
                        let lit = look.fill(true, c);
                        face.group_hover(group.clone(), move |face| face.bg(lit))
                            .group_active(group.clone(), move |face| face.bg(lit))
                    })
                    .child(self.settings_anchor.track())
                    .child(settings_part(logo, model_title, gateway_mark, c))
                    .when(effort.is_some() || context.is_some(), |face| {
                        let mark = effort
                            .as_deref()
                            .map(|effort| icons::symbol(effort_symbol(effort), symbol).into_any_element());
                        face.child(divider())
                            .child(settings_part(mark, effort_title, GatewayMark::Hidden, c))
                            .when_some(fill.used_percent, |face, percent| {
                                face.child(div().flex_shrink_0().ml(px(RING_GAP)).child(context_ring(
                                    percent,
                                    crate::ui::tone_color(fill.tone, c),
                                    symbol,
                                    c,
                                )))
                            })
                    })
                    .child(divider())
                    .child(settings_part(
                        Some(icons::symbol(access_symbol(access), symbol).into_any_element()),
                        (fit < SettingsFit::NoAccess).then(|| access_label(access).to_string()),
                        GatewayMark::Hidden,
                        c,
                    )),
            )
            .on_hover(crate::ui::track_hover(&hovered))
            .tooltip(crate::ui::tooltip(help))
            .when(!disabled, |button| {
                let scope = self.scope.clone();
                button.on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    toggle_picker(&store, &scope, cx)
                })
            })
    }

    /// Empty room in the composer: a click there starts typing, under the cursor of text. It is
    /// never under a control, whose menu keeps the arrow.
    fn typing_area(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div().id(id).cursor_text().on_click(
            cx.listener(|this, event: &ClickEvent, window, cx| this.press_beside_text(event.position(), window, cx)),
        )
    }

    /// Stops the turn that runs, and sends what is written or queues it behind that turn; a right
    /// click sends it the other way. While the client tries to reach the server neither works, and
    /// the last of them waits for it, sending signals.
    fn send_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let dictation = store.dictation_phase(&self.scope);
        let running = store.composer_runs(&self.scope) && dictation.is_none();
        let can_send = match dictation {
            Some(phase) => phase == Phase::Recording && store.dictation.hold.is_none_or(|hold| hold == Hold::Send),
            None => store.can_send(&self.scope),
        };
        let sends = !running || store.has_message(&self.scope);
        let server = store.composer_server(&self.scope);
        let state = server.map(|server| server.state);
        let connecting = matches!(state, Some(State::Connecting | State::Disconnected));
        let off = state == Some(State::Off);
        let stop_waits = connecting && !sends;
        let send_variant = match (connecting, store.dictation.hold.filter(|_| dictation == Some(Phase::Recording))) {
            (true, _) => Variant::Waiting,
            (false, Some(Hold::Send)) => Variant::Stop,
            (false, _) => Variant::Primary,
        };
        let steers = store.steers();
        let switches_to = store.composer_thread(&self.scope).and_then(|thread| thread.switches_to().cloned());
        let steerable = running && switches_to.is_none();
        let side_chats = self.scope == ComposerScope::Main && store.starts_side_chats();
        let stop_help = store.shortcuts.help("Stop", "thread.stop");
        let help = store.attachments_hold(&self.scope).map(String::from).unwrap_or_else(|| {
            if let Some(server) = server.filter(|_| off) {
                return format!("{} is off", server.short_name);
            }
            if !running {
                return "Send".into();
            }
            if switches_to.is_some() {
                return "Queue (switches when this turn ends)".into();
            }
            let what = if steers { "Steer" } else { "Queue" };
            let context = ["composerFocus", "threadOpen", "turnRunning"];
            match store.shortcuts.label_in("composer.sendAlternate", &context) {
                Some(keys) => format!("{what} ({keys} {})", if steers { "queues" } else { "steers" }),
                None => what.into(),
            }
        });
        let (stop, send, alternate, side) =
            (self.store.clone(), self.store.clone(), self.store.clone(), self.store.clone());
        let (stop_scope, send_scope, alternate_scope) = (self.scope.clone(), self.scope.clone(), self.scope.clone());
        div()
            .flex()
            .items_center()
            .when(running, |buttons| {
                buttons.child(
                    stop_button(stop_waits, c)
                        .help(stop_help)
                        .margin(margin(4., if sends { 4. } else { 8. }))
                        .disabled(state != Some(State::Connected))
                        .on_click(move |_, _, cx| {
                            stop.update(cx, |store, cx| {
                                store.stop_turn(&stop_scope, cx);
                                cx.notify();
                            })
                        }),
                )
            })
            .when(sends, |buttons| {
                buttons.child(
                    send_button(help, send_variant, connecting)
                        .margin(margin(4., 8.))
                        .disabled(!can_send)
                        .context_menu(move |_| {
                            let (alternate, scope, side) = (alternate.clone(), alternate_scope.clone(), side.clone());
                            Menu::new()
                                .when(steerable, |menu| {
                                    let (title, symbol) = if steers { ("Queue", "clock") } else { ("Steer", "zap") };
                                    menu.symbol_item(title, symbol, move |_, cx| {
                                        alternate.update(cx, |store, cx| {
                                            store.send_message(&scope, true, cx);
                                            cx.notify();
                                        })
                                    })
                                })
                                .when(side_chats, |menu| {
                                    menu.symbol_item("Send as Side Chat", "messages-square", move |_, cx| {
                                        side.update(cx, |store, cx| {
                                            store.send_as_side_chat();
                                            cx.notify();
                                        })
                                    })
                                })
                        })
                        .on_click(move |_, _, cx| {
                            send.update(cx, |store, cx| {
                                match dictation {
                                    Some(_) => store.stop_dictation(true, cx),
                                    None => store.send_message(&send_scope, false, cx),
                                }
                                cx.notify();
                            })
                        }),
                )
            })
    }

    /// The box: the done banner, the attachments, the text and the controls under it.
    fn box_(
        &mut self,
        thread: Option<&ThreadInfo>,
        fit: SettingsFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pending = self.pending_text(window, cx);
        let c = colors(cx);
        let store = self.store.read(cx);
        let main = self.scope == ComposerScope::Main;
        let continues = main && store.selected_draft().is_some_and(|draft| draft.from.is_some());
        let has_attachments = continues || !store.attachments(&self.scope).is_empty();
        let (store_handle, scope) = (self.store.clone(), self.scope.clone());
        let pasted = self.skills.pasted.clone();
        let value = self.text.read(cx).value().clone();
        let text = Textarea::new(&self.text)
            .appearance(false)
            .xsmall()
            .text_size(TEXT_SIZE)
            .line_height(px(LINE_HEIGHT))
            .px(px(0.))
            .pt(px(TEXT_TOP))
            .pb(px(TEXT_BOTTOM))
            .max_h(px(MAX_TEXT_HEIGHT))
            .token(move |token, _, cx| {
                let kind = skills::kind_of(token.token(), cx);
                let (lead, tone) = skills::chip_lead(token.token(), kind, cx);
                let tight = value.get(token.range().end..).is_some_and(crate::ui::skill_chip::punctuated);
                crate::ui::skill_chip::chip(
                    token.token().label().clone(),
                    kind,
                    lead,
                    tone,
                    token.is_selected(),
                    tight,
                    token.line_height(),
                    TEXT_SIZE,
                    cx,
                )
            })
            .on_paste(move |clipboard, _, cx| {
                let mut files = Vec::new();
                let mut images = Vec::new();
                for entry in clipboard.entries() {
                    match entry {
                        ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().iter().cloned()),
                        ClipboardEntry::Image(image) => images.push(image.clone()),
                        _ => {}
                    }
                }
                // Files copied in Finder and copied images are attached, a PNG before a TIFF;
                // anything else is pasted as plain text.
                let image = [ImageFormat::Png, ImageFormat::Tiff]
                    .into_iter()
                    .find_map(|format| images.iter().find(|image| image.format == format).cloned());
                let has_text = clipboard.text().is_some();
                if files.is_empty() && (image.is_none() || has_text) {
                    pasted.set(true);
                    return false;
                }
                store_handle.update(cx, |store, cx| {
                    match image.filter(|_| files.is_empty()) {
                        Some(image) => store.attach_image(&scope, image, cx),
                        None => store.attach(&scope, files),
                    }
                    cx.notify();
                });
                true
            });
        let focus = self.text.clone();
        div()
            .id("composer-box")
            .key_context("Composer")
            .capture_action(cx.listener(Self::on_enter))
            .capture_key_down(cx.listener(Self::on_key_down))
            .relative()
            .flex()
            .flex_col()
            .bg(c.composer)
            .rounded(px(RADIUS))
            .border_1()
            .border_color(c.border_composer)
            .shadow(c.shadow(theme::ShadowSize::Md, theme::Opacity::Shadow))
            .on_click(move |_, window, cx| focus.update(cx, |text, cx| text.focus(window, cx)))
            .child(self.follow_held_mic(cx))
            .child(
                self.typing_area("typing-area", cx)
                    .flex()
                    .flex_col()
                    .children(thread.filter(|_| main).and_then(|thread| self.put_away_banner(thread, cx)))
                    .when(has_attachments, |composer| {
                        composer.child(attachments::attachments(&self.store, &self.scope, cx))
                    })
                    .child(
                        div()
                            .px(px(TEXT_SIDE))
                            .pt(px(12.))
                            .min_h(px(MIN_TEXT_HEIGHT + 12.))
                            .max_h(px(MAX_TEXT_HEIGHT + 12.))
                            .text_size(TEXT_SIZE)
                            .line_height(px(LINE_HEIGHT))
                            .child(match pending {
                                Some(pending) => pending.into_any_element(),
                                None => text.into_any_element(),
                            }),
                    ),
            )
            .child(self.controls(fit, window, cx))
    }

    /// Measures the box, and while its microphone is held, has the window's every move and release
    /// go to dictation, wherever the pointer is: only its height says what letting go does.
    fn follow_held_mic(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dictation = &self.store.read(cx).dictation;
        let held = dictation.mic_down.is_some() && dictation.scope.as_ref() == Some(&self.scope);
        let (measured, top, top_up) = (self.box_top.clone(), self.box_top.clone(), self.box_top.clone());
        let (store, mic, mic_up) = (self.store.clone(), self.mic_bounds.clone(), self.mic_bounds.clone());
        canvas(
            move |bounds, _, _| measured.set(f32::from(bounds.top())),
            move |_, _, window, _| {
                if !held {
                    return;
                }
                let (moved, released) = (store.clone(), store.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let Some(button) = *mic.read(cx) else { return };
                    let row_top = f32::from(button.top()) - top.get();
                    let zone = hold_zone(f32::from(event.position.y) - top.get(), row_top);
                    moved.update(cx, |store, cx| {
                        if event.pressed_button != Some(MouseButton::Left) {
                            store.release_mic(cx);
                            return cx.notify();
                        }
                        let before = store.dictation.hold;
                        store.move_mic(zone);
                        if store.dictation.hold != before {
                            cx.notify();
                        }
                    });
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    let zone = (*mic_up.read(cx)).map(|button| {
                        hold_zone(f32::from(event.position.y) - top_up.get(), f32::from(button.top()) - top_up.get())
                    });
                    released.update(cx, |store, cx| {
                        if let Some(zone) = zone {
                            store.move_mic(zone);
                        }
                        store.release_mic(cx);
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// While dictation has heard something, the draft with it after, in place of the text, which
    /// can't be changed meanwhile.
    fn pending_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let store = self.store.read(cx);
        let pending = store.dictation_pending(&self.scope);
        if pending.is_empty() {
            self.pending.clear();
            return None;
        }
        let draft = store.draft(&self.scope);
        let c = colors(cx);
        let struck = store.dictation.hold == Some(Hold::Cancel);
        let (text, coming) = self.pending.text(&draft, &pending, struck, c);
        if coming {
            window.request_animation_frame();
        }
        self.pending_scroll.scroll_to_bottom();
        Some(
            div()
                .id("dictation-pending")
                .px(px(TEXTAREA_INSET))
                .pt(px(TEXT_TOP))
                .pb(px(TEXT_BOTTOM))
                .min_h(px(MIN_TEXT_HEIGHT))
                .max_h(px(MAX_TEXT_HEIGHT))
                .overflow_y_scroll()
                .track_scroll(&self.pending_scroll)
                .text_color(c.foreground)
                .child(text),
        )
    }
}

/// The round button that stops the turn that runs: a square, which says so while the server
/// can't be told yet.
pub fn stop_button(waits: bool, c: &theme::Colors) -> ActionButton {
    let square = if waits { c.pending_foreground } else { c.destructive_foreground };
    ActionButton::new("stop", "")
        .picture(div().size(px(11.)).rounded(px(2.5)).bg(square))
        .variant(if waits { Variant::Waiting } else { Variant::Danger })
        .signals(waits)
        .round(true)
        .surface(Surface::Composer)
}

/// The round button that sends what is written, which waits while the server isn't reached, and
/// signals while it is being reached.
pub fn send_button(help: impl Into<SharedString>, variant: Variant, signals: bool) -> ActionButton {
    ActionButton::icon("send", "arrow-up", help)
        .variant(variant)
        .signals(signals)
        .symbol_size(IconSize::Md)
        .round(true)
        .surface(Surface::Composer)
}

/// The line between the parts of the composer's rows. It takes no room and no clicks, so the
/// controls on either side of it reach its middle.
pub fn composer_divider(c: &theme::Colors) -> Div {
    divider_line(c.border_composer_stronger)
}

fn divider_line(color: Hsla) -> Div {
    div()
        .relative()
        .w(px(0.))
        .h(px(14.))
        .flex_shrink_0()
        .child(div().absolute().top_0().bottom_0().left(px(-0.5)).w(px(1.)).bg(color))
}

/// The line between two parts of the settings button, in `color`.
fn settings_divider(color: Hsla) -> Div {
    div().flex_shrink_0().px(px(DIVIDER_ROOM)).child(divider_line(color))
}

/// Why the open thread's agent stopped before it finished, when its strip shows: the thread is
/// at rest.
fn interruption(thread: &ThreadInfo, store: &Store) -> Option<Interruption> {
    if thread.busy() || store.activity.busy() {
        return None;
    }
    thread.interruption
}

/// Opens the model picker, or closes it and gives the keys back to the composer.
fn toggle_picker(store: &Entity<Store>, scope: &ComposerScope, cx: &mut App) {
    store.update(cx, |store, cx| {
        let open = store.composer_picker.is_some() && store.composer_picker_scope == *scope;
        store.composer_picker = (!open).then_some(ComposerPickerPart::Model);
        store.composer_picker_scope = scope.clone();
        store.composer_access_open = false;
        if open {
            store.focus_composer(scope);
        }
        cx.notify();
    })
}

/// A part of the settings button: its symbol or picture, and its words when it has room for
/// them, the symbol standing closer to the edge than words do, with words or without.
fn settings_part(mark: Option<AnyElement>, title: Option<String>, gateway_mark: GatewayMark, c: &theme::Colors) -> Div {
    settings_part_sized(ControlSize::Regular, mark, title, gateway_mark, c)
}

/// The same in a button of `size`.
fn settings_part_sized(
    size: ControlSize,
    mark: Option<AnyElement>,
    title: Option<String>,
    gateway_mark: GatewayMark,
    c: &theme::Colors,
) -> Div {
    let square = |mark: AnyElement| {
        div().size(px(size.symbol().side())).flex_shrink_0().flex().items_center().justify_center().child(mark)
    };
    let outset = if mark.is_some() { size.symbol_outset() } else { 0. };
    let Some(title) = title else {
        return div().h(px(size.height())).ml(px(-outset)).flex().items_center().children(mark.map(square));
    };
    div().h(px(size.height())).ml(px(-outset)).flex().items_center().gap(px(MENU_GAP)).children(mark.map(square)).child(
        div()
            .text_size(size.text_size())
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(crate::ui::proxied_dotted(title, gateway_mark, size.text_size(), size.symbol(), c)),
    )
}

/// Between the effort's words and the context's ring, as between a symbol and its words.
const RING_GAP: f32 = 5.;

/// Between the context ring's two arcs, from one round end to the other.
const RING_SPLIT: f32 = 1.;

/// How full the context window is, or how far a download has come: a ring drawn as a Lucide
/// circle, 22 wide with its stroke in a square of 24. An arc in `fill` runs from the top round
/// clockwise, and the rest of the ring is an arc a step quieter than the dots beside it, apart
/// from it by `RING_SPLIT` at both ends.
fn context_ring(used_percent: f64, fill: Hsla, size: IconSize, c: &theme::Colors) -> Div {
    let track = c.muted_strongest_plus_foreground;
    let used = (used_percent / 100.).clamp(0., 1.) as f32;
    let side = size.side();
    let line = side / 12.;
    let radius = side / 2. - side / 24. - line / 2.;
    let half = (RING_SPLIT + line) / 2. / (TAU * radius);
    let arcs = if used <= 0. {
        vec![(0., 1., track)]
    } else if used >= 1. {
        vec![(0., 1., fill)]
    } else {
        vec![(half, used - half, fill), (used + half, 1. - half, track)]
    };
    let ring = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for &(start, end, color) in &arcs {
                paint_ring_arc(window, bounds.center(), radius, line, start, end, color);
            }
        },
    );
    div().size(px(side)).flex_shrink_0().child(ring.size_full())
}

/// The ring from `start` to `end`, as fractions round from the top; a dot where it is too short to
/// reach past its own gaps.
fn paint_ring_arc(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    line: f32,
    start: f32,
    end: f32,
    color: Hsla,
) {
    let start = if end > start { start } else { (start + end) / 2. };
    let end = end.max(start + 0.001);
    let at = |fraction: f32| {
        let angle = -PI / 2. + TAU * fraction;
        point(center.x + px(radius * angle.cos()), center.y + px(radius * angle.sin()))
    };
    let radii = point(px(radius), px(radius));
    let round = StrokeOptions::default().with_line_width(line).with_line_cap(LineCap::Round);
    let mut arc = PathBuilder::stroke(px(line)).with_style(PathStyle::Stroke(round));
    arc.move_to(at(start));
    if end - start >= 1. {
        arc.arc_to(radii, px(0.), false, true, at(start + 0.5));
        arc.arc_to(radii, px(0.), false, true, at(start));
    } else {
        arc.arc_to(radii, px(0.), end - start > 0.5, true, at(end));
    }
    if let Ok(path) = arc.build() {
        window.paint_path(path, color);
    }
}

/// "Medium · 1M": the effort, and the context window where the model offers more than one.
fn effort_words(effort: Option<&str>, context: Option<&str>) -> String {
    let effort = effort.map(effort_label);
    [effort.as_deref(), context].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The room around a control of the row under the text.
fn margin(leading: f32, trailing: f32) -> Edges<f32> {
    edges(8., leading, 8., trailing)
}

pub fn effort_label(effort: &str) -> String {
    match effort {
        "xhigh" => "Extra".into(),
        "" => "Default".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

pub fn effort_symbol(effort: &str) -> &'static str {
    match effort {
        "none" | "minimal" | "low" => "effort-low",
        "medium" => "effort-medium",
        "high" => "effort-high",
        "xhigh" => "zap",
        "max" => "rocket",
        "persistent" => "infinity",
        "ultracode" => "bot-message-square",
        _ => "gauge",
    }
}

pub fn access_symbol(access: Access) -> &'static str {
    match access {
        Access::Supervised => "lock",
        Access::AcceptEdits => "pen-line",
        Access::Auto => "sparkles",
        Access::Full => "shield-off",
    }
}

/// Asks for files to attach, in the system's file dialog.
pub fn choose_files(store: Entity<Store>, scope: ComposerScope, cx: &mut App) {
    let chosen =
        cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else { return };
        store.update(cx, |store, cx| {
            store.attach(&scope, paths);
            cx.notify();
        });
    })
    .detach();
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let fit = self.settings_fit(window, cx);
        let store = self.store.read(cx);
        let main = self.scope == ComposerScope::Main;
        let thread = store.composer_thread(&self.scope).cloned();
        let activity = store.composer_activity(&self.scope);
        let approval = thread.as_ref().and_then(|_| activity.approvals.first().cloned());
        let count = activity.approvals.len();
        // The strips of what the thread's agents and side chats do are the open thread's own.
        let parent = thread.as_ref().filter(|_| main);
        let waiting_children = parent.and_then(|thread| {
            let children = thread.children.as_ref()?;
            let first = children.waiting.first()?;
            if store.threads.get(&first.thread_id).is_some_and(|child| child.side_chat_of().is_some()) {
                return None;
            }
            Some((children.waiting_text.clone()?, first.clone(), children.waiting.len()))
        });
        let side_chat = store.side_chat_to_show().cloned().filter(|_| main);
        let (side_chat_waits, side_chat_works) = match side_chat {
            Some(side_chat) if side_chat.needs_approval => (Some(side_chat), None),
            side_chat => (None, side_chat),
        };
        let monitoring = parent.is_some() && store.activity.monitoring;
        let working_children = parent.and_then(|thread| {
            let children = thread.children.clone().filter(|children| children.running_text.is_some())?;
            Some((children, thread.waits_on_agents() && !store.activity.running))
        });
        let interrupted = parent.and_then(|thread| interruption(thread, store));
        let project = store.composer_project(&self.scope).filter(|_| main);
        let server = project.as_ref().and_then(|project| store.server(Some(&project.server_id)).cloned());
        let skill_menu_open = store.skills.scope == self.scope && (store.skills.menu.is_some() || store.skills.loading);
        let unlinked = store.open_thread_removed_server().cloned().filter(|_| main);
        let moved = thread.as_ref().filter(|thread| main && thread.read_only).and_then(|thread| thread.moved.clone());
        let offline = parent.filter(|thread| thread.out_of_reach);
        let answering = store.skills.answering.clone().filter(|_| main).and_then(|answering| {
            let faces = store.selected_group()?.faces.iter().filter(|face| answering.bots.contains(&face.bot_id));
            let faces: Vec<MemberView> = faces.cloned().collect();
            Some((answering, faces))
        });
        let top_strip: Option<Div> = if unlinked.is_some() || moved.is_some() {
            None
        } else if let Some(thread) = offline {
            Some(strips::offline_strip(store.server(Some(&thread.server_id)), cx))
        } else if let Some(approval) = &approval {
            let room = self.skills.room() - crate::thread::OVERLAY_GAP;
            let room = StripRoom {
                max_height: (self.strip_scroll.get() + room).clamp(0., f32::from(window.viewport_size().height)),
                drawn: self.strip_scroll.clone(),
            };
            Some(waiting_strip(&self.store, approval, count, room, cx))
        } else if let Some(strip) = answering.map(|(answering, faces)| strips::answering_strip(&answering, &faces, cx))
        {
            Some(strip)
        } else if let Some(strip) = parent.and_then(|thread| strips::dialog_strip(&self.store, thread, cx)) {
            Some(strip)
        } else if let Some(side_chat) = &side_chat_waits {
            Some(children::side_chat_strip(&self.store, side_chat, cx))
        } else if let Some((text, first, count)) = waiting_children {
            Some(children::children_strip(&self.store, text, &first, count, cx))
        } else if let Some(interruption) = interrupted {
            Some(interruption_strip(&self.store, interruption, self.width, window, cx))
        } else if let Some(thread) = parent.filter(|_| monitoring) {
            Some(monitoring_strip(&self.store, thread, self.width, window, cx))
        } else {
            working_children
                .map(|(children, stops)| agents_strip(&self.store, &children, stops, self.width, window, cx))
                .or_else(|| side_chat_works.map(|side_chat| children::side_chat_strip(&self.store, &side_chat, cx)))
        };
        // Under the skill menu, whose corners are the rounded ones, the strip is square.
        let top_radius = if skill_menu_open { 0. } else { strips::STRIP_RADIUS };
        let top_strip = top_strip.map(|strip| strip.rounded_t(px(top_radius)));
        let widest = theme::COMPOSER_WIDTH;
        let closed_group = store.selected_group().filter(|group| main && group.group.members.len() < 2).cloned();
        // A bot's or a group's chat has no strip: where it runs is its settings'.
        let bottom_strip = match store.chat_open() && main {
            true => None,
            false => project.map(|project| {
                let picker = self.branch_picker.clone();
                context_strip(
                    &self.store,
                    &project,
                    server.as_ref(),
                    &self.branch_anchor,
                    picker,
                    self.width,
                    window,
                    cx,
                )
                .into_any_element()
            }),
        };

        let (top_height, bottom_height) = self.strips.get();
        let measure = |top: bool, strips: Rc<Cell<(f32, f32)>>| {
            canvas(
                move |bounds, window, _| {
                    let (mut above, mut below) = strips.get();
                    let height = f32::from(bounds.size.height);
                    let kept = if top { &mut above } else { &mut below };
                    if (*kept - height).abs() > 0.5 {
                        *kept = height;
                        strips.set((above, below));
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        };
        let shown_top = top_strip.is_some();
        let shown_bottom = bottom_strip.is_some();
        if !shown_top || !shown_bottom {
            let (above, below) = self.strips.get();
            self.strips.set((if shown_top { above } else { 0. }, if shown_bottom { below } else { 0. }));
        }
        let shadow = c.shadow(theme::ShadowSize::Lg, theme::Opacity::Shadow);
        div()
            .w_full()
            .max_w(px(widest))
            .relative()
            .flex()
            .flex_col()
            // The wide shadow the box and its strips cast together, from their outlines behind them all.
            // The outlines keep the transcript under them from taking the pointer.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .when(shown_top, |outline| {
                        outline.child(
                            div()
                                .flex_none()
                                .h(px(top_height))
                                .mx(px(RADIUS))
                                .rounded_t(px(top_radius))
                                .bg(c.composer)
                                .shadow(shadow.clone())
                                .block_mouse_except_scroll(),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .rounded(px(RADIUS))
                            .bg(c.composer)
                            .shadow(shadow.clone())
                            .block_mouse_except_scroll(),
                    )
                    .when(shown_bottom, |outline| {
                        outline.child(
                            div()
                                .flex_none()
                                .h(px(bottom_height))
                                .mx(px(RADIUS))
                                .rounded_b(px(strips::STRIP_RADIUS))
                                .bg(c.composer)
                                .shadow(shadow)
                                .block_mouse_except_scroll(),
                        )
                    }),
            )
            .child(self.skill_menu(cx))
            .children(self.picker.clone().map(|picker| picker::placed(picker, &self.settings_anchor, window)))
            .children(top_strip.map(|strip| div().relative().child(measure(true, self.strips.clone())).child(strip)))
            .child(match (&unlinked, &moved, &closed_group) {
                (Some(server), _, _) => unlinked::unlinked_box(&self.store, server, cx).into_any_element(),
                (None, Some(moved), _) => unlinked::moved_box(&self.store, moved, cx).into_any_element(),
                (None, None, Some(group)) => unlinked::closed_group_box(&self.store, group, cx).into_any_element(),
                (None, None, None) => self.box_(thread.as_ref(), fit, window, cx).into_any_element(),
            })
            .children(
                bottom_strip.map(|strip| div().relative().child(measure(false, self.strips.clone())).child(strip)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{SettingsFit, SettingsWords};

    #[test]
    fn the_settings_give_up_the_access_then_the_effort_then_the_account_then_the_model() {
        // All in words, the settings take 300: 50 of it the access's, 40 the effort's, 30 the
        // account's and 60 the model's short name.
        let words = SettingsWords { access: 50., effort: 40., account: 30., model: 60. };
        let fit = |room: f32| SettingsFit::fitting(300., SettingsFit::All, words, room);
        assert_eq!(fit(300.), SettingsFit::All);
        assert_eq!(fit(299.), SettingsFit::NoAccess);
        assert_eq!(fit(250.), SettingsFit::NoAccess);
        assert_eq!(fit(249.), SettingsFit::NoEffort);
        assert_eq!(fit(210.), SettingsFit::NoEffort);
        assert_eq!(fit(209.), SettingsFit::ShortModel);
        assert_eq!(fit(180.), SettingsFit::ShortModel);
        assert_eq!(fit(179.), SettingsFit::Symbols);
        assert_eq!(fit(10.), SettingsFit::Symbols);
        // Drawn with fewer words, they are measured as they would be with all of them.
        assert_eq!(SettingsFit::fitting(120., SettingsFit::Symbols, words, 300.), SettingsFit::All);
        assert_eq!(SettingsFit::fitting(210., SettingsFit::NoEffort, words, 240.), SettingsFit::NoEffort);
    }
}
