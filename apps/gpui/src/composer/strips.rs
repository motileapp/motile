//! The strips against the composer's top and bottom, on the composer's surface: rounded on their
//! outer corners and open where they meet the composer. They stand in from the composer's sides
//! by its corner radius, so they meet its straight edge.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Children;
use motile_core::bots::groups::MemberView;
use motile_core::render::rows::{AskCard, Waiting};
use motile_core::server_groups;
use motile_protocol::auth_api::DEFAULT_SERVER_ICON;
use motile_protocol::link::BOTH_WAYS;
use motile_protocol::wire::{Branch, Interruption};

use crate::composer::questions::questions;
use crate::composer::{RADIUS, composer_divider};
use crate::models::{
    Project, Server, ThreadInfo, elapsed, interruption_detail, interruption_label, interruption_title, now,
};
use crate::panel::state::PanelTab;
use crate::store::skills::GroupAnswering;
use crate::store::usage::Resets;
use crate::store::{ComposerScope, Store};
use crate::theme::{self, ControlSize, IconSize, Radius, Surface, TextSize, colors};
use crate::ui::bot_face::{face_color, group_faces};
use crate::ui::control::{ControlIcon, ControlLabel};
use crate::ui::dropdown::{backdrop, drop_from, light, over_content};
use crate::ui::dropdown_list as list;
use crate::ui::menu::Anchor;
use crate::ui::motion::pulsing;
use crate::ui::navigator::{NavKey, NavMode, NavOutcome, Navigator, nav_items};
use crate::ui::parts::{hidden_edges, with_edge_fades};
use crate::ui::rich_text::RichText;
use crate::ui::{
    ActionButton, ChoiceDropdown, DropdownChoice, FadingScroll, Spinner, Variant, edges, even, icons, logos, sharing,
    tabular_numbers, tabular_text_width, text_width,
};

pub const STRIP_RADIUS: f32 = Radius::LG;
/// The room between a control and the strip's visible edges.
const INSET: f32 = 3.;
/// A regular control and the room around it.
pub const HEIGHT: f32 = ControlSize::Regular.height() + INSET * 2.;
/// The lines of an interruption strip's words, the first of which sits in the middle of its buttons.
const INTERRUPTION_LINE: f32 = 16.;
const INTERRUPTION_ICON_GAP: f32 = 7.;
/// Between an interruption's title and what happens next, side by side and one under the other.
const DETAIL_GAP: f32 = 10.;
const STACKED_DETAIL_GAP: f32 = 4.;
/// The room before a strip's words.
const WORDS_START: f32 = 14.;
/// What is drawn between two controls side by side. Each takes its half to click.
pub const GAP: f32 = 8.;
/// How far the top strip's open edge goes under the composer, which is drawn after it and
/// covers its outline there. The bottom strip starts under the composer's outline instead.
const OVERLAP: f32 = 1.;
/// The room around a control in a strip, which is the control's to click. One that ends the
/// strip stands as far from its side as from its top and bottom.
pub fn margin() -> Edges<f32> {
    edges(INSET, GAP / 2., INSET, INSET)
}

/// The same for a control between two others.
fn middle_margin() -> Edges<f32> {
    edges(INSET, GAP / 2., INSET, GAP / 2.)
}

/// Ghost buttons side by side stand nearer: they only show where they are under the pointer.
const GHOST_GAP: f32 = 4.;

/// The room around a ghost button that ends the strip.
fn ghost_margin() -> Edges<f32> {
    edges(INSET, GHOST_GAP / 2., INSET, INSET)
}

/// The same for a ghost button between two others.
fn ghost_middle_margin() -> Edges<f32> {
    edges(INSET, GHOST_GAP / 2., INSET, GHOST_GAP / 2.)
}

/// A strip of `height`, or as tall as what is in it with none. Its outline is inside it, so it is
/// a line taller.
pub(super) fn strip(top: bool, height: Option<f32>, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .mx(px(RADIUS))
        .when_some(height, |strip, height| strip.h(px(height + 1. + if top { OVERLAP } else { 0. })))
        .flex()
        .items_center()
        .bg(c.composer)
        .border_color(c.border_composer)
        .border_l_1()
        .border_r_1()
        .when(top, |strip| strip.border_t_1().rounded_t(px(STRIP_RADIUS)).pb(px(OVERLAP)).mb(px(-OVERLAP)))
        .when(!top, |strip| strip.border_b_1().rounded_b(px(STRIP_RADIUS)))
}

/// The agent is watching something it left running: the strip says for how long, which agents
/// it started work meanwhile, and has the button that stops it.
pub fn monitoring_strip(
    store: &Entity<Store>,
    scope: &ComposerScope,
    thread: &ThreadInfo,
    width: f32,
    window: &mut Window,
    cx: &App,
) -> Div {
    let c = colors(cx);
    // The Agents tab lists the open thread's agents, not a side chat's.
    let children = thread.children.as_ref().filter(|_| scope == &ComposerScope::Main);
    let children = children.filter(|children| children.running_text.is_some());
    let help = if children.is_some() { "Stop monitoring and its agents" } else { "Stop monitoring" };
    let stop = stop_button(store, scope, "stop-monitoring", help, cx);
    let label = format!("Monitoring: {}", elapsed(thread.monitoring_since()));
    let size = ControlSize::Regular;
    let room = width
        - strip_sides()
        - monitoring_eye_room()
        - tabular_text_width(&label, size.text_size(), FontWeight::MEDIUM, window)
        - AGENTS_DOT
        - agents_button_lead()
        - SPACER
        - stop.natural_width(window, cx);
    let agents = children.map(|children| agents_button(store, children, room, window, cx));
    strip(true, Some(HEIGHT), cx)
        .child(
            div()
                .ml(px(INSET + agents_button_lead()))
                .mr(px(SYMBOL_GAP))
                .flex_shrink_0()
                .child(icons::symbol("eye", ControlSize::Small.symbol()).text_color(c.foreground)),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(size.text_size())
                .font_weight(FontWeight::MEDIUM)
                .font_features(tabular_numbers())
                .text_color(c.foreground)
                .child(label),
        )
        .when_some(agents, |strip, agents| {
            // The button's own room before its symbol is the dot's on its other side.
            strip
                .child(
                    div()
                        .ml(px(agents_button_lead()))
                        .size(px(AGENTS_DOT))
                        .rounded_full()
                        .bg(c.muted_stronger_foreground)
                        .flex_shrink_0(),
                )
                .child(agents)
        })
        .child(div().flex_1().min_w(px(SPACER)))
        .child(stop)
}

/// The agents the thread's agent started work: the strip says which, and once its turn is over
/// has the button that stops them. During the turn the composer's own Stop does.
pub fn agents_strip(
    store: &Entity<Store>,
    children: &Children,
    stops: bool,
    width: f32,
    window: &mut Window,
    cx: &App,
) -> Div {
    let stop = stops.then(|| stop_button(store, &ComposerScope::Main, "stop-agents", "Stop its agents", cx));
    let room = width - strip_sides() - INSET - SPACER - stop.as_ref().map_or(0., |stop| stop.natural_width(window, cx));
    strip(true, Some(HEIGHT), cx)
        .child(div().pl(px(INSET)).flex_shrink_0().child(agents_button(store, children, room, window, cx)))
        .child(div().flex_1().min_w(px(SPACER)))
        .children(stop)
}

const SPACER: f32 = 8.;
const AGENTS_DOT: f32 = 3.;

/// The room between the agents button's side and its bot.
fn agents_button_lead() -> f32 {
    ControlSize::Regular.padding() - ControlSize::Regular.symbol_outset()
}

/// The room between the monitoring strip's eye and bot and their words.
const SYMBOL_GAP: f32 = 4.;

/// The eye before "Monitoring:" and the room either side of it.
fn monitoring_eye_room() -> f32 {
    INSET + agents_button_lead() + ControlSize::Small.symbol().side() + SYMBOL_GAP
}

/// What a strip's sides take from the composer's width: its distance from the composer's
/// sides and its outline.
fn strip_sides() -> f32 {
    RADIUS * 2. + 2.
}

fn stop_button(store: &Entity<Store>, scope: &ComposerScope, id: &'static str, help: &str, cx: &App) -> ActionButton {
    // The shortcut stops the open thread, not a side chat.
    let help = match scope {
        ComposerScope::Main => store.read(cx).shortcuts.help(help, "thread.stop"),
        ComposerScope::SideChat(_) => help.to_string(),
    };
    let (store, scope) = (store.clone(), scope.clone());
    ActionButton::new(id, "Stop").help(help).ghost().surface(Surface::Composer).margin(margin()).on_click(
        move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.stop_turn(&scope, cx);
                cx.notify();
            })
        },
    )
}

/// The agents that work, as the way to the Agents tab. Where its words don't fit in `room` it
/// only counts them.
fn agents_button(store: &Entity<Store>, children: &Children, room: f32, window: &mut Window, cx: &App) -> ActionButton {
    let text = children.running_text.clone().unwrap_or_default();
    let button = |words: String| {
        let store = store.clone();
        ActionButton::new("composer-agents", words)
            .symbol("bot")
            .gap(SYMBOL_GAP)
            .help(text.clone())
            .ghost()
            .tint(Some(colors(cx).process))
            .surface(Surface::Composer)
            .margin(edges(INSET, 0., INSET, 0.))
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.open_tab(PanelTab::Agents);
                    cx.notify();
                })
            })
    };
    let full = button(format!("{} working", children.running));
    if full.natural_width(window, cx) <= room {
        return full;
    }
    button(children.running.to_string())
}

/// Why the agent stopped before it finished: the usage limit, with when the thread goes on by
/// itself and the account's resets to go on now, or a restart of the server. The agent is
/// continued from here. Where its words don't fit on one line beside its buttons, the buttons go
/// under them.
pub fn interruption_strip(
    store: &Entity<Store>,
    interruption: Interruption,
    width: f32,
    window: &mut Window,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let at = now();
    let title = interruption_title(interruption);
    let detail = interruption_detail(interruption, at);
    let symbol = interruption_label(interruption).1;
    let resets = limit_resets(store, interruption, cx);
    let action_margin = if resets.is_some() { ghost_middle_margin() } else { ghost_margin() };
    let button = |id: &'static str, title: &'static str, help: &'static str, run: fn(&mut Store)| {
        let store = store.clone();
        ActionButton::new(id, title).help(help).ghost().surface(Surface::Composer).margin(action_margin).on_click(
            move |_, _, cx| {
                store.update(cx, |store, cx| {
                    run(store);
                    cx.notify();
                })
            },
        )
    };
    let action = match interruption {
        Interruption::Limit { resets_at: Some(resets_at), continues } if resets_at > at => Some(if continues {
            button("interruption-cancel", "Cancel", "Don't continue when the limit resets", |store| {
                store.set_continues(false)
            })
        } else {
            button("interruption-later", "Continue at Reset", "Continue the agent once the limit resets", |store| {
                store.set_continues(true)
            })
        }),
        Interruption::Limit { .. } => None,
        Interruption::Restart => {
            Some(button("interruption-continue", "Continue", "Have the agent go on where it left off", |store| {
                store.continue_thread()
            }))
        }
    };
    let reset = resets.map(|(thread_id, resets)| {
        let menu = crate::usage::limits::reset_menu(0, &resets, store, Variant::Ghost, Some(thread_id), |_| {}, cx);
        menu.button(|button| button.surface(Surface::Composer)).margin(ghost_margin()).up()
    });
    let title_width = text_width(title, TextSize::Xs, FontWeight::MEDIUM, window);
    let detail_width = text_width(&detail, TextSize::Xs, FontWeight::NORMAL, window);
    let lead = WORDS_START + IconSize::Sm.side() + INTERRUPTION_ICON_GAP;
    let controls_width = action.as_ref().map_or(0., |action| action.natural_width(window, cx))
        + reset.as_ref().map_or(0., |reset| reset.natural_width(window, cx));
    let room = width - strip_sides() - SPACER - controls_width;
    // The title and what happens next side by side; where they don't fit, one under the other; where
    // even the title doesn't fit beside the buttons, the buttons under them.
    let side_by_side = lead + title_width + DETAIL_GAP + detail_width <= room;
    let buttons_beside = lead + title_width <= room;
    let inset = (HEIGHT - INTERRUPTION_LINE) / 2.;
    let title = div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .font_weight(FontWeight::MEDIUM)
        .text_color(c.warning)
        .child(title.to_string());
    let detail = div().min_w_0().text_color(c.muted_foreground).child(detail);
    let words = div()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(INTERRUPTION_ICON_GAP))
        .ml(px(WORDS_START))
        .pt(px(inset))
        .text_size(TextSize::Xs)
        .line_height(px(INTERRUPTION_LINE))
        .child(
            div()
                .h(px(INTERRUPTION_LINE))
                .flex()
                .items_center()
                .flex_shrink_0()
                .child(icons::symbol(symbol, IconSize::Sm).text_color(c.warning)),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .when(side_by_side, |words| words.gap(px(DETAIL_GAP)).whitespace_nowrap())
                .when(!side_by_side, |words| words.flex_col().gap(px(STACKED_DETAIL_GAP)))
                .child(title)
                .child(detail),
        );
    if buttons_beside {
        return strip(true, None, cx)
            .child(words.flex_1().mr(px(SPACER)).pb(px(inset)))
            .children(action)
            .children(reset);
    }
    strip(true, None, cx)
        .flex_col()
        .items_start()
        .child(words.w_full().pr(px(WORDS_START)))
        .child(div().w_full().flex().justify_end().children(action).children(reset))
}

/// A system dialog open on the thread's server's screen, until it closes or the user says it isn't
/// the thread's: it may hold up a command of the agent's, and only someone at the screen can answer it.
pub fn dialog_strip(store: &Entity<Store>, thread: &ThreadInfo, cx: &App) -> Option<Div> {
    let c = colors(cx);
    let dialog = thread.dialogs.first()?;
    let words = match thread.dialogs.len() {
        1 => "A dialog is open".to_string(),
        count => format!("{count} dialogs are open"),
    };
    let text = dialog.text.clone().unwrap_or_default();
    let dismiss = {
        let (store, thread_id) = (store.clone(), thread.id.clone());
        ActionButton::new("dialog-dismiss", "Ignore")
            .help("It isn't this thread's")
            .ghost()
            .surface(Surface::Composer)
            .margin(ghost_middle_margin())
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.dismiss_dialogs(&thread_id);
                    cx.notify();
                })
            })
    };
    let store = store.clone();
    let show = ActionButton::new("dialog-show", "Show")
        .help("Show it on the server's screen")
        .ghost()
        .tint(Some(c.warning))
        .surface(Surface::Composer)
        .margin(ghost_margin())
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_tab(PanelTab::Screen);
                cx.notify();
            })
        });
    let strip = strip(true, Some(HEIGHT), cx)
        .child(
            div()
                .ml(px(14.))
                .mr(px(7.))
                .flex_shrink_0()
                .child(icons::symbol("app-window", IconSize::Sm).text_color(c.warning)),
        )
        .child(
            div()
                .id("dialog")
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(TextSize::Xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.warning)
                .when(!text.is_empty(), |words| words.tooltip(crate::ui::tooltip(text.clone())))
                .child(words),
        )
        .child(div().flex_1().min_w(px(8.)))
        .child(dismiss)
        .child(show);
    Some(strip)
}

/// Where the thread is about to go on, from when the user lets it move until it is there: it waits for
/// the turn to end, which the user needn't wait for, then it is on its way.
pub fn moving_strip(
    store: &Entity<Store>,
    thread: &ThreadInfo,
    width: f32,
    window: &mut Window,
    cx: &App,
) -> Option<Div> {
    let c = colors(cx);
    let moving = thread.moving_to.as_ref()?;
    let icon = match moving.under_way {
        true => Spinner::new(IconSize::Sm).render(cx).into_any_element(),
        false => icons::symbol("arrow-right-left", IconSize::Sm).into_any_element(),
    };
    let words = div()
        .h(px(HEIGHT))
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(INTERRUPTION_ICON_GAP))
        .ml(px(WORDS_START))
        .text_size(TextSize::Xs)
        .font_weight(FontWeight::MEDIUM)
        .text_color(c.process)
        .child(div().flex_shrink_0().child(icon))
        .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(moving.label.clone()));
    if moving.under_way {
        return Some(strip(true, None, cx).child(words));
    }
    let button =
        |id: &'static str, title: &'static str| ActionButton::new(id, title).ghost().surface(Surface::Composer);
    let stay = {
        let (store, thread_id) = (store.clone(), thread.id.clone());
        button("move-keep", "Keep Here").help("Don't move the thread").margin(ghost_middle_margin()).on_click(
            move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.keep_here(&thread_id);
                    cx.notify();
                })
            },
        )
    };
    let (store, thread_id) = (store.clone(), thread.id.clone());
    let go = button("move-now", "Move Now")
        .help("Stop the turn and move")
        .tint(Some(c.process))
        .margin(ghost_margin())
        .on_click(move |_, _, cx| store.update(cx, |store, cx| store.stop_thread_id(&thread_id, cx)));
    let lead = WORDS_START + IconSize::Sm.side() + INTERRUPTION_ICON_GAP;
    let words_width = lead + text_width(&moving.label, TextSize::Xs, FontWeight::MEDIUM, window);
    let buttons_width = stay.natural_width(window, cx) + go.natural_width(window, cx);
    // Where the words don't fit beside the buttons, the buttons go under them.
    if words_width + SPACER + buttons_width <= width - strip_sides() {
        return Some(strip(true, None, cx).child(words.flex_1().mr(px(SPACER))).child(stay).child(go));
    }
    let buttons = div().w_full().flex().justify_end().child(stay).child(go);
    Some(strip(true, None, cx).flex_col().items_start().child(words.w_full().pr(px(WORDS_START))).child(buttons))
}

/// Above a group chat's composer, who answers what it holds when a skill it names changes that: the
/// `faces` of the members that have the skill, or why not every skill it names runs.
pub fn answering_strip(answering: &GroupAnswering, faces: &[MemberView], cx: &App) -> Div {
    let c = colors(cx);
    let color = if answering.warning { c.warning } else { c.muted_foreground };
    let lead = if answering.warning || faces.is_empty() {
        icons::symbol("triangle-alert", IconSize::Sm).text_color(color).into_any_element()
    } else {
        let faces: Vec<_> = faces.iter().map(|face| (face.drawing.clone(), face_color(face.color, cx))).collect();
        group_faces(&faces, IconSize::Sm.side(), c.composer).into_any_element()
    };
    strip(true, Some(HEIGHT), cx)
        .child(div().ml(px(WORDS_START)).mr(px(7.)).flex_shrink_0().child(lead))
        .child(
            div()
                .id("answering")
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(TextSize::Xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .tooltip(crate::ui::tooltip(answering.text.clone()))
                .child(answering.text.clone()),
        )
        .child(div().flex_1().min_w(px(8.)))
}

/// Above the composer of a thread whose server is off: what the transcript shows is how the thread
/// last was, not what it does now.
pub fn offline_strip(server: Option<&Server>, cx: &App) -> Div {
    let c = colors(cx);
    let title = format!("{} is off", server.map_or("Its server", |server| server.short_name.as_str()));
    let detail = match server.and_then(|server| server.offline_since) {
        Some(since) => format!("This is the last known state, as of {}.", crate::format::stamp(since)),
        None => crate::models::OFFLINE_DETAIL.to_string(),
    };
    let help = format!("{title}. {detail}");
    use crate::ui::pick::{DETAIL_LINE, DETAIL_SIZE};
    strip(true, None, cx).child(
        div()
            .id("offline")
            .flex()
            .items_start()
            .gap(px(8.))
            .min_w_0()
            .px(px(14.))
            .py(px(10.))
            .tooltip(crate::ui::tooltip(help))
            .child(
                div()
                    .h(px(DETAIL_LINE))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(icons::symbol("power", IconSize::Sm).text_color(c.muted_foreground)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .text_size(DETAIL_SIZE)
                    .line_height(px(DETAIL_LINE))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(c.foreground).child(title))
                    .child(div().text_color(c.muted_foreground).child(detail)),
            ),
    )
}

/// The open thread, and the resets of its account that can refill the limit that stopped its agent.
fn limit_resets(store: &Entity<Store>, interruption: Interruption, cx: &App) -> Option<(String, Resets)> {
    if !matches!(interruption, Interruption::Limit { .. }) {
        return None;
    }
    let store = store.read(cx);
    let thread = store.selected_thread()?;
    let resets = store.thread_resets(&thread.server_id, thread.thread.agent, &thread.thread.agent_account)?;
    resets.options.iter().any(|option| option.usable || option.at_limit).then(|| (thread.thread.id.clone(), resets))
}

/// What a waiting strip is about, and which of several it is.
pub fn waiting_title(title: String, symbol: &'static str, place: Option<String>, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(icons::symbol(symbol, IconSize::Sm))
        .child(div().min_w_0().text_size(TextSize::Xs).font_weight(FontWeight::SEMIBOLD).truncate().child(title))
        .when_some(place, |title, place| {
            title.child(
                div()
                    .flex_shrink_0()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .font_features(crate::ui::tabular_numbers())
                    .child(place),
            )
        })
}

const PADDING: f32 = 12.;
const TARGET_INSET: f32 = 10.;
const TARGET_INSET_VERTICAL: f32 = 8.;
/// Eight lines of a command, after which it scrolls inside its box.
const TARGET_HEIGHT: f32 = theme::CODE_LINE_HEIGHT * 8. + TARGET_INSET_VERTICAL * 2.;

/// The tool call the agent waits with, above the composer: it is allowed or refused, and one
/// that asks questions is answered. The calls behind it wait their turn.
pub fn waiting_strip(store: &Entity<Store>, approval: &Waiting, count: usize, room: StripRoom, cx: &App) -> Div {
    let content = match &approval.card {
        Some(card) => ask_card(store, approval, card, count, cx),
        None if approval.questions.is_empty() => waiting_call(store, approval, count, room, cx),
        None => div().p(px(PADDING)).child(questions(store, approval, room, cx)),
    };
    strip(true, None, cx).child(div().w_full().min_w_0().text_size(TextSize::Xs).child(content))
}

/// How tall what scrolls in the waiting strip may be, so the composer under it stays in the
/// window, and where it says how tall it was drawn.
pub struct StripRoom {
    pub max_height: f32,
    pub drawn: Rc<Cell<f32>>,
}

impl StripRoom {
    /// Lies over what scrolls and says how tall it was drawn.
    pub fn measure(&self) -> impl IntoElement {
        let drawn = self.drawn.clone();
        canvas(
            move |bounds, window, _| {
                let height = f32::from(bounds.size.height);
                if (drawn.get() - height).abs() > 0.5 {
                    drawn.set(height);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

fn waiting_call(store: &Entity<Store>, approval: &Waiting, count: usize, room: StripRoom, cx: &App) -> Div {
    let c = colors(cx);
    let (refuse, allow) = (store.clone(), store.clone());
    let (refuse_id, allow_id) = (approval.id.clone(), approval.id.clone());
    let place = (count > 1).then(|| format!("1 of {count}"));
    div()
        .p(px(PADDING))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            waiting_title(approval.title.clone(), icons::tool_symbol(approval.icon), place, cx).text_color(c.warning),
        )
        .when(!approval.target.is_empty(), |call| {
            call.child(
                div()
                    .relative()
                    .rounded(px(Radius::MD))
                    .bg(c.border_composer)
                    .overflow_hidden()
                    .child(room.measure())
                    .child(
                        FadingScroll::new(
                            SharedString::from(format!("target-{}", approval.id)),
                            TARGET_HEIGHT.min(room.max_height),
                        )
                        .fill(c.border_composer)
                        .child(
                            div()
                                .px(px(TARGET_INSET))
                                .py(px(TARGET_INSET_VERTICAL))
                                .font_family(theme::mono_font())
                                .text_size(theme::CODE_SIZE)
                                .line_height(px(theme::CODE_LINE_HEIGHT))
                                .child(command(&approval.id, &approval.target, &approval.spans, cx)),
                        ),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .justify_end()
                .items_center()
                .child(
                    ActionButton::new("refuse", approval.refuse)
                        .surface(Surface::Composer)
                        .margin(sharing(GAP, 0, 2))
                        .on_click(move |_, _, cx| {
                            refuse.update(cx, |store, cx| {
                                store.answer(&refuse_id, false, Default::default());
                                cx.notify();
                            })
                        }),
                )
                .child(
                    ActionButton::new("allow", approval.allow)
                        .variant(Variant::Warning)
                        .surface(Surface::Composer)
                        .margin(sharing(GAP, 1, 2))
                        .on_click(move |_, _, cx| {
                            allow.update(cx, |store, cx| {
                                store.answer(&allow_id, true, Default::default());
                                cx.notify();
                            })
                        }),
                ),
        )
}

/// The agent asks to link its server to another, or to move its thread there: what it is for, and
/// the ways to answer. A link is made both ways or one; a move links the servers first when it must.
fn ask_card(store: &Entity<Store>, approval: &Waiting, card: &AskCard, count: usize, cx: &App) -> Div {
    let c = colors(cx);
    let place = (count > 1).then(|| format!("1 of {count}"));
    let symbol = match card {
        AskCard::Link { .. } => "link",
        AskCard::Move { .. } => "arrow-right-left",
    };
    let (reason, note) = match card {
        AskCard::Link { reason, .. } => (reason.clone(), None),
        AskCard::Move { reason, links_first, .. } => (reason.clone(), links_first.clone()),
    };
    let id = approval.id.clone();
    let refuse = {
        let (store, id) = (store.clone(), id.clone());
        let link = matches!(card, AskCard::Link { .. });
        ActionButton::new("refuse", approval.refuse).surface(Surface::Composer).on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                match link {
                    true => store.answer_link(&id, None),
                    false => store.answer_move(&id, false),
                }
                cx.notify();
            })
        })
    };
    let mut buttons = vec![refuse];
    match card {
        AskCard::Link { choices, .. } => {
            for (index, choice) in choices.iter().enumerate().rev() {
                let (store, id, direction) = (store.clone(), id.clone(), choice.direction);
                let symbol = if direction == BOTH_WAYS { "arrow-right-left" } else { "arrow-right" };
                let button = ActionButton::new(SharedString::from(format!("link-{direction}")), choice.label.clone())
                    .symbol(symbol)
                    .help(choice.detail.clone())
                    .surface(Surface::Composer)
                    .when(index == 0, |button| button.variant(Variant::Warning))
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.answer_link(&id, Some(direction));
                            cx.notify();
                        })
                    });
                buttons.push(button);
            }
        }
        AskCard::Move { .. } => {
            let store = store.clone();
            buttons.push(
                ActionButton::new("allow", approval.allow)
                    .variant(Variant::Warning)
                    .surface(Surface::Composer)
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.answer_move(&id, true);
                            cx.notify();
                        })
                    }),
            );
        }
    }
    let count = buttons.len();
    let buttons = buttons.into_iter().enumerate().map(|(index, button)| button.margin(sharing(GAP, index, count)));
    let line = |text: String, color: Hsla| div().text_size(TextSize::Xs).text_color(color).child(text);
    div()
        .p(px(PADDING))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(waiting_title(approval.title.clone(), symbol, place, cx).text_color(c.warning))
        .when_some(reason, |card, reason| card.child(line(reason, c.foreground)))
        .when_some(note, |card, note| card.child(line(note, c.muted_foreground)))
        .child(div().flex().flex_wrap().justify_end().items_center().children(buttons))
}

/// The command in the colours the core gave its stretches: their start, their length and the
/// colour, in threes, counted in UTF-16. It can be selected and copied.
fn command(id: &str, text: &str, spans: &[u32], cx: &App) -> RichText {
    let c = colors(cx);
    let mut bytes = Vec::with_capacity(text.len() + 1);
    for (index, character) in text.char_indices() {
        bytes.extend(std::iter::repeat_n(index, character.len_utf16()));
    }
    bytes.push(text.len());
    let byte = |unit: u32| bytes.get(unit as usize).copied().unwrap_or(text.len());
    let font = crate::transcript::rows::font(theme::mono_font(), FontWeight::NORMAL, false);
    let run = |len: usize, color: Hsla| TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut runs = Vec::new();
    let mut at = 0;
    for span in spans.as_chunks::<3>().0 {
        let (start, end) = (byte(span[0]), byte(span[0] + span[1]));
        let Some(color) = c.syntax.get(span[2] as usize).copied() else { continue };
        if start < at || end <= start {
            continue;
        }
        if start > at {
            runs.push(run(start - at, c.foreground));
        }
        runs.push(run(end - start, color));
        at = end;
    }
    if at < text.len() {
        runs.push(run(text.len() - at, c.foreground));
    }
    RichText::with_runs(SharedString::from(format!("command-{id}")), text.to_string(), runs)
}

fn part(title: String, icon: AnyElement, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_color(colors(cx).muted_foreground)
        .child(div().flex_shrink_0().child(icon))
        .when(!title.is_empty(), |part| {
            let words = div().whitespace_nowrap().text_size(ControlSize::Regular.text_size());
            part.child(words.font_weight(FontWeight::MEDIUM).child(title))
        })
}

/// The label of a branch that can't be switched from here.
fn branch_control(branch: String) -> ControlLabel {
    let mut label = ControlLabel::new(ControlSize::Regular);
    label.title = Some(branch.into());
    label.icon = Some(ControlIcon::Symbol("git-branch".into()));
    label
}

/// A branch that can't be switched from here, set as the button that switches one is.
fn branch_label(label: ControlLabel, cx: &App) -> Div {
    let m = margin();
    div()
        .pt(px(m.top))
        .pl(px(m.left))
        .pb(px(m.bottom))
        .pr(px(m.right))
        .text_color(colors(cx).muted_foreground)
        .child(label.render(cx))
}

/// The room a strip's part takes: its least, where its words are gone, and what it would like,
/// where they are whole. A spacer would like all there is.
#[derive(Clone, Copy)]
struct Room {
    least: f32,
    ideal: f32,
}

impl Room {
    const SPACER: Room = Room { least: 8., ideal: f32::INFINITY };

    fn spacer(&self) -> bool {
        self.ideal.is_infinite()
    }
}

/// How SwiftUI's `HStack` shares `room` between parts: a part of a higher priority first, after
/// the least of the others. Within a priority the spacers are kept to their least, and the other
/// parts, the least flexible first, are each offered an even share of what is left and take what
/// they would like within their least. The spacers take what is left over.
fn share(room: f32, parts: &[(Room, u8)]) -> Vec<f32> {
    let mut widths = vec![0.; parts.len()];
    let mut left = room;
    let mut priorities: Vec<u8> = parts.iter().map(|(_, priority)| *priority).collect();
    priorities.sort_unstable_by(|a, b| b.cmp(a));
    priorities.dedup();
    for priority in priorities {
        let lower: f32 = parts.iter().filter(|(_, other)| *other < priority).map(|(room, _)| room.least).sum();
        let group: Vec<usize> = (0..parts.len()).filter(|index| parts[*index].1 == priority).collect();
        let (spacers, mut sized): (Vec<usize>, Vec<usize>) =
            group.into_iter().partition(|index| parts[*index].0.spacer());
        sized.sort_by(|a, b| {
            let flexibility = |index: usize| parts[index].0.ideal - parts[index].0.least;
            flexibility(*a).total_cmp(&flexibility(*b))
        });
        let kept: f32 = spacers.iter().map(|index| parts[*index].0.least).sum();
        let mut available = left - lower - kept;
        for (taken, index) in sized.iter().enumerate() {
            let Room { least, ideal } = parts[*index].0;
            let width = (available / (sized.len() - taken) as f32).clamp(least, ideal.max(least));
            widths[*index] = width;
            available -= width;
            left -= width;
        }
        for (taken, index) in spacers.iter().enumerate() {
            let width = ((left - lower) / (spacers.len() - taken) as f32).max(parts[*index].0.least);
            widths[*index] = width;
            left -= width;
        }
    }
    widths
}

/// What a part of the strip says, in 12 points of `weight`, and the room around it.
struct Words {
    title: String,
    weight: FontWeight,
    around: f32,
    /// It never gives up its words, as a menu's button doesn't.
    fixed: bool,
}

impl Words {
    fn new(title: impl Into<String>, weight: FontWeight, around: f32) -> Self {
        Self { title: title.into(), weight, around, fixed: false }
    }

    fn fixed(self) -> Self {
        Self { fixed: true, ..self }
    }

    /// The words of a control, around which is the rest of its natural width.
    fn of_control(title: impl Into<String>, natural: f32, window: &mut Window) -> Self {
        let title = title.into();
        let around = natural - text_width(&title, ControlSize::Regular.text_size(), FontWeight::MEDIUM, window);
        Self::new(title, FontWeight::MEDIUM, around)
    }

    fn room(&self, window: &mut Window) -> Room {
        let ideal = self.around + text_width(&self.title, TextSize::Xs, self.weight, window);
        Room { least: if self.fixed { ideal } else { self.around }, ideal }
    }

    /// The words cut in their middle to fit `width` with the room around them, as a Text that is
    /// given less than it would like is: only as wide as what is left of them.
    fn fitted(&self, width: f32, window: &mut Window, cx: &mut App) -> String {
        if width >= self.room(window).ideal - 0.5 {
            return self.title.clone();
        }
        let room = (width - self.around).max(0.);
        let font = crate::transcript::rows::font(theme::UI_FONT, self.weight, false);
        crate::ui::elide_middle(&self.title.clone().into(), &font, TextSize::Xs.into(), px(room), cx).to_string()
    }
}

/// Where the composer's thread works: the server, the folder or a worktree of its own, and the
/// branch checked out there, which opens the picker to switch. A thread that starts in a new
/// worktree picks the branch it starts from there instead. Where it is too narrow for all of
/// them, the workspace is only its icon, as the Mac's `ViewThatFits` picks, and the room is shared
/// as its `HStack` shares it: the menu of the workspace keeps its words, and the others are cut in
/// their middles to an even share.
#[allow(clippy::too_many_arguments)]
pub fn context_strip(
    store: &Entity<Store>,
    project: &Project,
    server: Option<&Server>,
    anchor: &Anchor,
    picker: Option<Entity<BranchPicker>>,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let c = *colors(cx);
    let state = store.read(cx);
    let starts_in_worktree = state.draft_uses_worktree();
    let branch = if starts_in_worktree { state.draft_base() } else { project.branch.clone() };
    let has_thread = state.selected_thread().is_some();
    let can_switch = state.can_switch_branches(project);
    let can_use_worktrees = state.can_use_worktrees(project);
    let no_commit = project.git.as_ref().is_some_and(|git| git.no_commit);
    let has_workspace = project.worktree.is_some()
        || (has_thread && project.branch.is_some())
        || (!has_thread && can_use_worktrees)
        || (!has_thread && no_commit);
    let in_worktree = starts_in_worktree;
    let workspace_help = state.shortcuts.help(
        if in_worktree {
            "The thread works in a folder and on a branch of its own"
        } else {
            "The thread works in the project's folder"
        },
        "composer.workspace",
    );
    let start = branch.as_ref().map(|branch| state.draft_start().unwrap_or(branch.clone()));
    let branch_help = branch.as_ref().zip(start.as_ref()).map(|(branch, start)| {
        let help = if !starts_in_worktree {
            format!("Switch the branch of {}", project.name)
        } else if start != branch {
            format!("The worktree starts from {start}, which has commits {branch} doesn't have here yet")
        } else {
            "The branch the worktree's branch starts from".to_string()
        };
        state.shortcuts.help(&help, "composer.branch")
    });
    // The icons of the parts that only say where the thread works.
    let mark = ControlSize::Regular.symbol();
    let copies: Vec<ServerCopy> = state
        .draft_project_copies()
        .into_iter()
        .map(|copy| {
            let server = state.server(Some(&copy.server_id));
            ServerCopy {
                id: copy.id.clone(),
                name: server.map(|server| server.short_name.clone()).unwrap_or_default(),
                tint: server.and_then(|server| server.down_tint(&c)),
                icon: server.map_or(DEFAULT_SERVER_ICON, |server| server.icon),
                current: copy.id == project.id,
            }
        })
        .collect();
    let picked_group = state.draft_server_group().map(|group| group.id.clone());
    let groups: Vec<(String, String, String)> = state
        .draft_server_groups()
        .into_iter()
        .map(|group| (group.id.clone(), state.group_label(group), server_groups::icon(group).to_owned()))
        .collect();
    let draft_group =
        state.draft_server_group().map(|group| (state.group_label(group), server_groups::icon(group).to_owned()));
    let server_help = match &draft_group {
        Some((label, _)) => format!("Starts on the server in {label} running the fewest threads"),
        None => "The server the thread starts on".to_string(),
    };
    let server_help = state.shortcuts.help(&server_help, "composer.server");

    /// The draft's project on one of the servers it is on.
    struct ServerCopy {
        id: String,
        name: String,
        tint: Option<Hsla>,
        icon: &'static str,
        current: bool,
    }
    /// Where the thread works, which is told and can't be changed here.
    struct Working {
        id: &'static str,
        title: &'static str,
        symbol: &'static str,
        help: String,
    }
    enum Workspace {
        Told(Working),
        Chosen,
    }
    let workspace = if let Some(worktree) = &project.worktree {
        Some(Workspace::Told(Working {
            id: "worktree",
            title: "Worktree",
            symbol: "folder-git-2",
            help: worktree.path.clone(),
        }))
    } else if has_thread && project.branch.is_some() {
        Some(Workspace::Told(Working {
            id: "checkout",
            title: "Local Checkout",
            symbol: "folder",
            help: "The thread works in the project's folder".into(),
        }))
    } else if !has_thread && can_use_worktrees {
        Some(Workspace::Chosen)
    } else if !has_thread && no_commit {
        let branch = project.branch.clone().unwrap_or_default();
        Some(Workspace::Told(Working {
            id: "checkout",
            title: "Current Checkout",
            symbol: "folder",
            help: format!("A worktree can start once {branch} has a commit"),
        }))
    } else {
        None
    };
    let workspace_menu = |title: String| {
        let (current, new) = (store.clone(), store.clone());
        let symbol = if in_worktree { "folder-git-2" } else { "folder" };
        let help = workspace_help.clone();
        let choices = vec![
            DropdownChoice::new("Current Checkout", !in_worktree, move |_, cx| {
                current.update(cx, |store, cx| {
                    store.set_draft_worktree(false, cx);
                    cx.notify();
                })
            })
            .detail("In the project's folder")
            .symbol("folder"),
            DropdownChoice::new("New Worktree", in_worktree, move |_, cx| {
                new.update(cx, |store, cx| {
                    store.set_draft_worktree(true, cx);
                    cx.notify();
                })
            })
            .detail("In a folder and on a branch of its own")
            .symbol("folder-git-2"),
        ];
        ChoiceDropdown::new("workspace", title, "Workspace", choices)
            .button(|button| button.symbol(symbol).help(help).surface(Surface::Composer).margin(middle_margin()))
            .trailing()
            .shortcut("composer.workspace")
            .on_close(focus_composer(store))
    };
    // A draft whose project is on more than one server moves to another from here, or starts from
    // a group of them.
    let server_menu = |server: &Server, title: String| {
        let help = server_help.clone();
        let tint = server.down_tint(&c);
        let symbol = icons::symbol(server.icon, mark).when_some(tint, |symbol, tint| symbol.text_color(tint));
        let servers = copies
            .iter()
            .map(|copy| {
                let (choose, id) = (store.clone(), copy.id.clone());
                let symbol =
                    icons::symbol(copy.icon, mark).when_some(copy.tint, |symbol, tint| symbol.text_color(tint));
                DropdownChoice::new(copy.name.clone(), picked_group.is_none() && copy.current, move |_, cx| {
                    choose.update(cx, |store, cx| {
                        store.set_new_thread_server(id.clone(), cx);
                        cx.notify();
                    })
                })
                .picture(symbol)
            })
            .collect();
        let server_groups = groups
            .iter()
            .map(|(id, label, icon)| {
                let (choose, id) = (store.clone(), id.clone());
                let chosen = picked_group.as_ref() == Some(&id);
                DropdownChoice::new(label.clone(), chosen, move |_, cx| {
                    choose.update(cx, |store, cx| {
                        store.set_new_thread_group(&id, cx);
                        cx.notify();
                    })
                })
                .picture(icons::symbol(icon, mark))
            })
            .collect();
        let sections = if groups.is_empty() {
            vec![(None, servers)]
        } else {
            vec![(Some("Server".into()), servers), (Some("Server Group".into()), server_groups)]
        };
        let group_icon = draft_group.as_ref().map(|(_, icon)| icon.clone());
        ChoiceDropdown::sections("strip-server", title, sections)
            .button(|button| {
                let button = match group_icon {
                    Some(icon) => button.picture(icons::symbol(icon, mark)),
                    None => button.picture(symbol),
                };
                button.help(help).surface(Surface::Composer).margin(middle_margin())
            })
            .shortcut("composer.server")
            .on_close(focus_composer(store))
    };
    let shows_branches = state.shows_branches;
    let branch_button = |title: String| {
        let (open, project) = (store.clone(), project.clone());
        ActionButton::new("branch", title)
            .symbol("git-branch")
            .help(branch_help.clone().unwrap_or_default())
            .ghost()
            .opens(true)
            .open(shows_branches)
            .surface(Surface::Composer)
            .margin(margin())
            .on_click(move |_, _, cx| {
                open.update(cx, |store, cx| {
                    if store.shows_branches {
                        store.shows_branches = false;
                    } else {
                        store.show_branches(&project);
                    }
                    cx.notify();
                })
            })
    };

    let server_words = server.map(|server| {
        if copies.is_empty() {
            return Words::new(&server.short_name, FontWeight::MEDIUM, 14. + mark.side() + 5.);
        }
        let shown = draft_group.as_ref().map_or(&server.short_name, |(label, _)| label);
        let natural = SERVER_MENU_LEAD + server_menu(server, shown.clone()).natural_width(window, cx);
        Words::of_control(shown, natural, window).fixed()
    });
    let project_words =
        Words::new(&project.name, FontWeight::MEDIUM, if server.is_none() { 14. } else { 0. } + mark.side() + 5.);
    let words_of_workspace = |labeled: bool, window: &mut Window, cx: &mut App| {
        workspace.as_ref().map(|workspace| match workspace {
            Workspace::Told(working) if labeled => {
                Words::new(working.title, FontWeight::MEDIUM, 26. + mark.side() + 5.)
            }
            Workspace::Told(_) => Words::new("", FontWeight::MEDIUM, 26. + mark.side()),
            Workspace::Chosen => {
                let title = match (labeled, in_worktree) {
                    (false, _) => "",
                    (true, true) => "New Worktree",
                    (true, false) => "Current Checkout",
                };
                Words::of_control(title, workspace_menu(title.into()).natural_width(window, cx), window).fixed()
            }
        })
    };
    let switches = branch.is_some() && project.worktree.is_none() && can_switch;
    let branch_words = branch.as_ref().map(|branch| {
        if switches {
            let title =
                if starts_in_worktree { format!("From {}", start.clone().unwrap_or_default()) } else { branch.clone() };
            let natural = branch_button(title.clone()).natural_width(window, cx);
            return Words::of_control(title, natural, window);
        }
        let natural = margin().left + margin().right + branch_control(branch.clone()).natural_width(window);
        Words::of_control(branch.clone(), natural, window)
    });

    // The strip's sides and the divider after the server take no part.
    let fixed = 2. + if server.is_some() { 20. } else { 0. };
    let room = width - 2. * RADIUS - fixed;
    let labeled = words_of_workspace(true, window, cx);
    let ideal: f32 = server_words
        .iter()
        .chain([&project_words])
        .chain(labeled.iter())
        .chain(branch_words.iter())
        .map(|words| words.room(window).ideal)
        .sum();
    let workspace_words =
        if ideal + Room::SPACER.least <= room { labeled } else { words_of_workspace(false, window, cx) };

    let mut rooms = Vec::new();
    rooms.extend(server_words.as_ref().map(|words| (words.room(window), 0)));
    rooms.push((project_words.room(window), 0));
    rooms.push((Room::SPACER, 0));
    rooms.extend(workspace_words.as_ref().map(|words| (words.room(window), 0)));
    // The Mac means the branch to keep its room first, but the padding around it takes its priority.
    rooms.extend(branch_words.as_ref().map(|words| (words.room(window), 0)));
    let mut widths = share(room, &rooms).into_iter();
    let mut next = || widths.next().unwrap_or(f32::INFINITY);
    let server_title = server_words.as_ref().map(|words| words.fitted(next(), window, cx));
    let project_title = project_words.fitted(next(), window, cx);
    let _spacer = next();
    let workspace_title = workspace_words.as_ref().map(|words| words.fitted(next(), window, cx));
    let branch_title = branch_words.as_ref().map(|words| words.fitted(next(), window, cx));

    let server_part = server.zip(server_title).map(|(server, title)| {
        if !copies.is_empty() {
            return div().flex_shrink_0().pl(px(SERVER_MENU_LEAD)).child(server_menu(server, title)).into_any_element();
        }
        let tint = server.down_tint(&c).unwrap_or(c.muted_foreground);
        div()
            .id("strip-server")
            .flex_shrink_0()
            .pl(px(14.))
            .tooltip(crate::ui::tooltip(format!("On {}", server.short_name)))
            .child(part(title, icons::symbol(server.icon, mark).text_color(tint).into_any_element(), cx))
            .into_any_element()
    });
    let project_part = div()
        .id("strip-project")
        .flex_shrink_0()
        .when(server.is_none(), |part| part.pl(px(14.)))
        .tooltip(crate::ui::tooltip(project.path.clone()))
        .child(part(project_title, logos::project_icon(Some(project), mark, cx), cx));
    let workspace_part = workspace.zip(workspace_title).map(|(workspace, title)| match workspace {
        Workspace::Told(working) => div()
            .id(working.id)
            .flex_shrink_0()
            .px(px(13.))
            .tooltip(crate::ui::tooltip(working.help))
            .child(part(title, icons::symbol(working.symbol, mark).into_any_element(), cx))
            .into_any_element(),
        Workspace::Chosen => workspace_menu(title).into_any_element(),
    });
    let branch_part = branch_title.map(|title| {
        if switches {
            return div()
                .relative()
                .flex_shrink_0()
                .flex()
                .child(anchor.track())
                .child(branch_button(title))
                .when_some(picker, |button, picker| {
                    let place = drop_from(light(anchor.bounds(), margin()), true, window);
                    let around = picker.clone();
                    let close = move |_: &mut Window, cx: &mut App| around.update(cx, |picker, cx| picker.close(cx));
                    button.child(over_content(
                        backdrop("branch-picker-layer", close, window).child(place.child(picker)),
                        window,
                    ))
                })
                .into_any_element();
        }
        let help = if project.worktree.is_some() {
            "The branch of this thread's worktree".to_string()
        } else {
            match server {
                Some(server) if server.known => format!("Update {} to switch branches from here", server.short_name),
                _ => "The branch checked out there".to_string(),
            }
        };
        div()
            .id("branch")
            .flex_shrink_0()
            .tooltip(crate::ui::tooltip(help))
            .child(branch_label(branch_control(title), cx))
            .into_any_element()
    });
    let divides = has_workspace && branch_part.is_some();

    strip(false, Some(HEIGHT), cx)
        .when_some(server_part, |strip, part| {
            strip.child(part).child(div().flex_shrink_0().mx(px(10.)).child(composer_divider(&c)))
        })
        .child(project_part)
        .child(div().flex_1().min_w(px(Room::SPACER.least)))
        .children(workspace_part)
        .when(divides, |strip| strip.child(composer_divider(&c)))
        .children(branch_part.map(|part| div().flex_shrink_0().child(part)))
}

/// Gives the keys back to the composer, as a dropdown of its strip closes.
fn focus_composer(store: &Entity<Store>) -> impl Fn(&mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, cx| {
        store.update(cx, |store, cx| {
            store.composer_focus += 1;
            cx.notify();
        })
    }
}

/// The room before the server's menu, which stands nearer the strip's side than its label.
const SERVER_MENU_LEAD: f32 = 2.;
const PICKER_WIDTH: f32 = 300.;

#[derive(Clone)]
enum Choice {
    Branch(Branch),
    Create(String),
}

impl Choice {
    fn name(self) -> String {
        match self {
            Self::Branch(branch) => branch.name,
            Self::Create(name) => name,
        }
    }
}

/// The branches of the project's repository, to switch to one or make a new one. What is typed
/// narrows the list, and becomes the name of a branch to make when it matches none. When the
/// open draft starts in a new worktree it picks the branch that starts from instead, and
/// switches nothing.
pub struct BranchPicker {
    store: Entity<Store>,
    query: Entity<InputState>,
    problem: Option<String>,
    nav: Navigator,
    switching: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

const MAX_LIST_HEIGHT: f32 = 300.;
const PLACEHOLDERS: usize = 5;
const PLACEHOLDER_WIDTHS: [f32; PLACEHOLDERS] = [90., 150., 120., 170., 105.];

impl BranchPicker {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let base = store.read(cx).draft_uses_worktree();
        let prompt = if base { "Start from a branch" } else { "Switch or create a branch" };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(prompt));
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.light_first(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(index) = this.nav.highlighted() {
                        this.choose(index, cx);
                    }
                }
                _ => {}
            }),
            cx.observe(&store, |this, _, cx| {
                let labels = this.labels(cx);
                this.nav.fit(&nav_items(&labels));
                if this.nav.highlighted().is_none() {
                    this.nav.highlight_first(&nav_items(&labels));
                }
                cx.notify()
            }),
        ];
        Self {
            store,
            query,
            problem: None,
            nav: Navigator::default(),
            switching: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn base(&self, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        if store.draft_uses_worktree() { store.draft_base() } else { None }
    }

    fn project(&self, cx: &App) -> Option<Project> {
        self.store.read(cx).composer_project(&ComposerScope::Main)
    }

    fn working(&self, cx: &App) -> bool {
        self.base(cx).is_none() && self.project(cx).is_some_and(|project| self.store.read(cx).is_working_in(&project))
    }

    fn note(&self, cx: &App) -> Option<String> {
        if self.working(cx) {
            return Some("An agent is working in this project. Switch when it has finished.".into());
        }
        self.problem.clone()
    }

    /// The sides of the list on the card's line: all but its top, which the search is over, and
    /// its bottom while a note is under it.
    fn list_sides(&self, cx: &App) -> Edges<bool> {
        list::on_line(false, true, self.note(cx).is_none(), true)
    }

    /// The height of all the branches, also while fewer match: a popover that shrinks leaves the
    /// button it opened from.
    fn list_height(&self, sides: Edges<bool>, cx: &App) -> f32 {
        let rows = match &self.store.read(cx).listed_branches {
            None => PLACEHOLDERS,
            Some(Ok(branches)) => branches.len(),
            Some(Err(_)) => 0,
        };
        let line = if sides.bottom { list::LINE } else { 0. };
        MAX_LIST_HEIGHT.min(rows as f32 * list::ROW_HEIGHT + list::EDGES.top + list::EDGES.bottom - line)
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let Some(Ok(branches)) = &self.store.read(cx).listed_branches else { return Vec::new() };
        let needle = self.query.read(cx).value().trim().to_string();
        let lower = needle.to_lowercase();
        let mut choices: Vec<Choice> = branches
            .iter()
            .filter(|branch| needle.is_empty() || branch.name.to_lowercase().contains(&lower))
            .cloned()
            .map(Choice::Branch)
            .collect();
        if self.base(cx).is_none() && !needle.is_empty() && !branches.iter().any(|branch| branch.name == needle) {
            choices.push(Choice::Create(needle));
        }
        choices
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.shows_branches = false;
            store.composer_focus += 1;
            cx.notify();
        });
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let choices = self.choices(cx);
        if self.switching || self.working(cx) || index >= choices.len() {
            return;
        }
        let (name, create) = match &choices[index] {
            Choice::Branch(branch) => (branch.name.clone(), false),
            Choice::Create(name) => (name.clone(), true),
        };
        if self.base(cx).is_some() {
            self.store.update(cx, |store, _| store.set_draft_base(name));
            return self.close(cx);
        }
        let current = matches!(&choices[index], Choice::Branch(branch) if branch.current);
        if !create && current {
            return self.close(cx);
        }
        let Some(project) = self.project(cx) else { return };
        self.switching = true;
        self.problem = None;
        let this = cx.entity().downgrade();
        self.store.update(cx, |store, _| {
            store.switch_branch(&project, name, create, move |store, failure, cx| {
                let Some(failure) = failure else {
                    store.shows_branches = false;
                    store.composer_focus += 1;
                    return;
                };
                let _ = this.update(cx, |this, cx| {
                    this.switching = false;
                    this.problem = Some(failure);
                    cx.notify();
                });
            });
        });
    }

    fn labels(&self, cx: &App) -> Vec<String> {
        self.choices(cx).into_iter().map(Choice::name).collect()
    }

    /// Lights the first branch, as a search does with what it finds.
    fn light_first(&mut self, cx: &App) {
        let labels = self.labels(cx);
        self.nav.highlight_first(&nav_items(&labels));
    }

    /// The keys the search gives the list. Enter is the search's own, which picks the lit branch.
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(key) = NavKey::from_keystroke(&event.keystroke).filter(|key| *key != NavKey::Enter) else { return };
        let labels = self.labels(cx);
        let empty = self.query.read(cx).value().is_empty();
        let mode = NavMode::Search { at_start: false, at_end: false, empty };
        match self.nav.key(&key, &nav_items(&labels), mode) {
            NavOutcome::Moved => {
                if let Some(index) = self.nav.highlighted() {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            }
            NavOutcome::Close => self.close(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn row(
        &self,
        index: usize,
        choice: &Choice,
        base: Option<&String>,
        working: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = colors(cx);
        let group = SharedString::from(format!("branch-choice-{index}"));
        let row = list::row(("branch-choice", index), group.clone(), list::CARD, cx)
            .w_full()
            .child(list::light(group, self.nav.is_highlighted(index), list::CARD, cx))
            .when(working, |row| row.opacity(c.opacity(theme::Opacity::Disabled)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.nav.set(Some(index));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)));
        let mark = |symbol: &'static str| {
            div()
                .relative()
                .flex_shrink_0()
                .flex()
                .child(icons::symbol(symbol, list::SYMBOL).text_color(c.muted_stronger_foreground))
        };
        match choice {
            Choice::Branch(branch) => {
                let chosen = base.map_or(branch.current, |base| base == &branch.name);
                let tag = if base.is_some() && branch.current {
                    Some("current")
                } else if branch.default {
                    Some("default")
                } else if branch.remote {
                    Some("remote")
                } else {
                    None
                };
                row.child(mark("git-branch"))
                    .child(crate::ui::middle_truncated(branch.name.clone()).relative())
                    .child(div().flex_1().min_w(px(8.)))
                    .when_some(tag, |row, tag| {
                        row.child(
                            div().relative().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).child(tag),
                        )
                    })
                    .child(list::check(chosen))
            }
            Choice::Create(name) => row
                .child(mark("plus"))
                .child(crate::ui::middle_truncated(format!("Create Branch “{name}”")).relative())
                .child(div().flex_1().min_w(px(8.))),
        }
    }
}

/// A branch's row before the branches are listed: bars where its icon and name will be, fading
/// in and out.
fn placeholder(index: usize, cx: &App) -> impl IntoElement {
    let fill = Surface::Popover.layer(theme::Layer::Control, colors(cx));
    let row = list::row_padded(div(), list::CARD)
        .h(px(list::ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(px(list::GAP))
        .child(
            div()
                .w(px(list::SYMBOL.side()))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(div().size(px(12.)).rounded(px(Radius::XS)).bg(fill)),
        )
        .child(div().w(px(PLACEHOLDER_WIDTHS[index % PLACEHOLDERS])).h(px(8.)).rounded_full().bg(fill));
    pulsing(("branch-placeholder", index), row, cx)
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let choices = self.choices(cx);
        let base = self.base(cx);
        let working = self.working(cx);
        let listed = self.store.read(cx).listed_branches.clone();
        let sides = self.list_sides(cx);
        let list_height = self.list_height(sides, cx);
        let words = list::padded(div(), even(16.), sides);
        let note = self.note(cx);
        let list: AnyElement = match &listed {
            None => list::padded(div(), list::EDGES, sides)
                .h(px(list_height))
                .children((0..PLACEHOLDERS).map(|index| placeholder(index, cx)))
                .into_any_element(),
            Some(Err(error)) => {
                words.text_size(TextSize::Xs).text_color(c.destructive).child(error.clone()).into_any_element()
            }
            Some(Ok(_)) if choices.is_empty() => words
                .text_size(TextSize::Xs)
                .text_color(c.muted_foreground)
                .child("No branch matches.")
                .into_any_element(),
            Some(Ok(_)) => {
                let choices = Rc::new(choices);
                let rows = list::padded(
                    uniform_list(
                        "branches",
                        choices.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|index| this.row(index, &choices[index], base.as_ref(), working, cx)).collect()
                        }),
                    ),
                    list::EDGES,
                    sides,
                )
                .track_scroll(&self.scroll)
                .size_full();
                let hidden = hidden_edges(&self.scroll.0.borrow().base_handle);
                let list = div().relative().h(px(list_height)).child(rows).child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&self.scroll).id("branches-scroller").viewport_from_layout()),
                );
                with_edge_fades(list, hidden, c.popover).into_any_element()
            }
        };
        crate::ui::dropdown_card(div(), cx)
            .id("branch-picker")
            .relative()
            .w(px(PICKER_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.key(event, cx)))
            .child(list::search("branch-search", &self.query, list::on_line(true, true, false, true), cx))
            .child(crate::ui::divider_on(Surface::Popover, cx))
            .child(list)
            .when_some(note, |picker, note| {
                picker.child(crate::ui::divider_on(Surface::Popover, cx)).child(
                    list::padded(div(), edges(8., 16., 8., 16.), list::on_line(false, true, true, true))
                        .text_size(TextSize::Xs)
                        .line_height(px(16.))
                        .text_color(if working { c.muted_foreground } else { c.destructive })
                        .child(note),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Room, share};

    fn room(least: f32, ideal: f32) -> Room {
        Room { least, ideal }
    }

    /// The parts of the context strip: the server, the divider after it, the project, the
    /// spacer, the workspace and the branch, as SwiftUI shared them in an `HStack` of each width.
    fn strip(width: f32) -> Vec<f32> {
        let parts = [
            (room(32., 68.), 0),
            (room(20., 20.), 0),
            (room(18., 35.), 0),
            (Room::SPACER, 0),
            (room(44., 130.), 0),
            (room(53., 141.), 1),
        ];
        share(width, &parts)
    }

    #[test]
    fn parts_that_fit_are_whole_and_the_spacer_takes_the_rest() {
        assert_eq!(strip(500.), vec![68., 20., 35., 106., 130., 141.]);
    }

    #[test]
    fn the_branch_keeps_its_words_and_the_others_share_an_even_room() {
        assert_eq!(strip(330.), vec![63., 20., 35., 8., 63., 141.]);
        assert_eq!(strip(300.), vec![48., 20., 35., 8., 48., 141.]);
    }

    #[test]
    fn the_branch_gives_up_its_words_only_after_the_others_gave_up_theirs() {
        assert_eq!(strip(260.)[5], 138.);
    }

    #[test]
    fn a_spacer_alone_leaves_the_words_all_but_its_least() {
        assert_eq!(share(200., &[(room(0., 300.), 0), (Room::SPACER, 0)]), vec![192., 8.]);
    }
}
