//! What a thread is, beside its row in the sidebar: where it works, the model and the account as
//! the composer shows them, and its pull request. A bot's row has its card too, and a group chat's
//! (`BotCards.swift`). It comes up once the pointer rests on a row, then goes at once to every row
//! the pointer moves to, and shortly after it went away: `ThreadCard.swift`.

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;

use motile_core::bots::BotView;
use motile_core::bots::groups::GroupView;

use super::{ROW_INSET, Sidebar, row_margin};
use crate::composer::{access_symbol, effort_label, effort_symbol};
use crate::models::{ModelInfoExt, Server, ThreadInfo, access_label, last_component, shortened};
use crate::theme::{Colors, IconSize, Surface, TextSize, colors};
use crate::ui::bot_face::{Mood, bot_face, face_color, moving_face};
use crate::ui::control::dotted;
use crate::ui::logos;
use crate::ui::{GatewayMark, divider_on, dropdown_card, icons, proxied_dotted};

const MAX_WIDTH: f32 = 320.;
/// Every line's icon, beside its 12-point text.
const ICON: IconSize = IconSize::Sm;
/// How long the pointer rests on a row before the first card comes up.
const REST: Duration = Duration::from_millis(300);
/// How soon after a card went the next one comes up at once.
const LINGER: Duration = Duration::from_millis(400);
const FADE: Duration = Duration::from_millis(100);
/// Between the row's light and the card.
const GAP: f32 = 4.;
/// What the card keeps from the window's edges, with its shadow.
const MARGIN: f32 = 16.;
/// Above the rows, under the menus and the modals.
const PRIORITY: usize = 10;
/// The most bots a group chat's card lists by name.
const MEMBERS_SHOWN: usize = 5;
/// A bot's face, beside its name and what it is for.
const BOT_FACE: IconSize = IconSize::Xxl;

/// A line of a card: its icon, and its words cut at their end or in their `middle`, with the
/// gateway's mark after them where it has one.
fn card_line(text: String, middle: bool, mark: GatewayMark, icon: AnyElement, c: &Colors) -> AnyElement {
    let shown = div().min_w_0().text_size(TextSize::Xs).whitespace_nowrap().overflow_hidden();
    let shown = if middle { shown.text_ellipsis_middle() } else { shown.text_ellipsis() };
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(c.muted_foreground)
        .child(icon)
        .child(match mark {
            GatewayMark::Hidden => shown.child(dotted(text, c)),
            mark => proxied_dotted(text, mark, TextSize::Xs, ICON, c).text_size(TextSize::Xs),
        })
        .into_any_element()
}

fn line(text: String, icon: AnyElement, c: &Colors) -> AnyElement {
    card_line(text, false, GatewayMark::Hidden, icon, c)
}

/// The card around what it shows, under its title on one line.
fn framed(title: String, cx: &App) -> Div {
    let c = colors(cx);
    dropdown_card(div(), cx).max_w(px(MAX_WIDTH)).p(px(12.)).flex().flex_col().child(
        div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).text_color(c.foreground).truncate().child(title),
    )
}

/// The server's line: its symbol and its short name.
fn server_line(store: &crate::store::Store, server_id: &str, cx: &App) -> Option<AnyElement> {
    let server = store.server(Some(server_id))?;
    Some(line(server.short_name.clone(), icons::symbol(server.icon, ICON).into_any_element(), colors(cx)))
}

/// The card shown, beside the row it is for.
struct Shown {
    thread_id: String,
    row: Bounds<Pixels>,
    fading: bool,
    serial: usize,
}

#[derive(Default)]
pub struct Peek {
    /// The thread whose row the pointer is on.
    pointed: Option<String>,
    shown: Option<Shown>,
    hidden_at: Option<Instant>,
    waiting: Option<Task<()>>,
    serial: usize,
}

impl Peek {
    fn show(&mut self, thread_id: String, row: Bounds<Pixels>, fading: bool) {
        self.waiting = None;
        self.serial += 1;
        self.shown = Some(Shown { thread_id, row, fading, serial: self.serial });
    }

    pub fn points_at(&self, thread_id: &str) -> bool {
        self.pointed.as_deref() == Some(thread_id)
    }

    pub fn hide(&mut self) {
        self.pointed = None;
        self.waiting = None;
        if self.shown.take().is_some() {
            self.hidden_at = Some(Instant::now());
        }
    }
}

impl Sidebar {
    /// The pointer is on the thread's row, at `row` in the window, or on no thread's.
    pub(super) fn point(&mut self, target: Option<(String, Bounds<Pixels>)>, cx: &mut Context<Self>) {
        self.peek.waiting = None;
        let behind_modal = crate::ui::modal::is_open(cx);
        let Some((thread_id, row)) = target.filter(|_| !behind_modal && !self.reorder.is_pressed()) else {
            self.peek.hide();
            return;
        };
        self.peek.pointed = Some(thread_id.clone());
        let lingers = self.peek.hidden_at.is_some_and(|at| at.elapsed() < LINGER);
        if self.peek.shown.is_some() || lingers {
            self.peek.show(thread_id, row, false);
            return;
        }
        self.peek.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                this.peek.show(thread_id, row, true);
                cx.notify();
            });
        }));
    }

    /// The card over the window, beside its row.
    pub(super) fn card_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.peek.shown.as_ref()?;
        let store = self.store.read(cx);
        if !store.app_active || crate::ui::modal::is_open(cx) || crate::ui::menu::is_open(cx) {
            return None;
        }
        let thread = store.threads.get(&shown.thread_id)?;
        // A bot's or a group chat's row is of its chat, whose card says what the bot or the group
        // chat is.
        let card = match (thread.bot_id(), thread.group_id()) {
            (Some(bot_id), _) => bot_card(store.bot(bot_id)?, store, cx),
            (_, Some(group_id)) => group_card(store.group(group_id)?, store, cx),
            _ => {
                let thread = thread.clone();
                self.card(&thread, cx)
            }
        };
        let card = if shown.fading {
            card.with_animation(("thread-card", shown.serial), Animation::new(FADE), |card, delta| card.opacity(delta))
                .into_any_element()
        } else {
            card.into_any_element()
        };
        let origin = point(shown.row.right() - px(ROW_INSET) + px(GAP), shown.row.top() + px(row_margin().top));
        Some(
            deferred(anchored().position(origin).snap_to_window_with_margin(px(MARGIN)).child(card))
                .with_priority(PRIORITY)
                .into_any_element(),
        )
    }

    fn card(&self, thread: &ThreadInfo, cx: &App) -> Div {
        let c = colors(cx);
        let store = self.store.read(cx);
        let project = store.project(Some(&thread.project_id)).map(|project| project.seen(thread));
        let server = store.server(Some(&thread.server_id));
        let card_line =
            |text: String, middle: bool, mark: GatewayMark, icon: AnyElement| card_line(text, middle, mark, icon, c);
        let line = |text: String, middle: bool, icon: AnyElement| card_line(text, middle, GatewayMark::Hidden, icon);
        let name = project.as_ref().map(|project| project.name.clone()).unwrap_or_else(|| last_component(&thread.cwd));
        let checkout = match project.as_ref().and_then(|project| project.branch.clone().map(|branch| (project, branch)))
        {
            Some((project, branch)) => {
                line(branch, true, icons::symbol(project.checkout_symbol(), ICON).into_any_element())
            }
            None => {
                let home = server.map(|server| server.home.as_str()).unwrap_or_default();
                line(shortened(&thread.cwd, home), true, icons::symbol("folder", ICON).into_any_element())
            }
        };
        let pull_request = project.as_ref().and_then(|project| project.pull_request(thread));
        framed(thread.title.clone(), cx)
            .child(
                div()
                    .pt(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(line(name, false, logos::project_icon(project.as_ref(), ICON, cx)))
                    .child(checkout)
                    .child(card_line(
                        store.model_label(thread),
                        false,
                        store.model_gateway_mark(thread),
                        logos::agent_icon(thread.agent, ICON, cx),
                    ))
                    .when_some(server, |lines, server| {
                        lines.child(line(
                            server.short_name.clone(),
                            false,
                            icons::symbol(server.icon, ICON).into_any_element(),
                        ))
                    }),
            )
            .when_some(pull_request, |card, pull_request| {
                card.child(div().py(px(10.)).child(divider_on(Surface::Popover, cx))).child(logos::pull_request_line(
                    &pull_request,
                    ICON,
                    false,
                    cx,
                ))
            })
    }
}

/// What a bot is: its face beside its name and what it is for, the model, effort and access it runs
/// with, its server, and the routine it runs or runs next. Its home folder is a name only Motile
/// uses.
fn bot_card(bot: &BotView, store: &crate::store::Store, cx: &App) -> Div {
    let c = colors(cx);
    let (agent, account) = (bot.bot.agent, &bot.bot.agent_account);
    let model = store.label_of_model(bot.bot.model.as_deref(), account, agent, &bot.server_id);
    let mark = store.gateway_mark_of(account, agent, &bot.server_id);
    let effort = bot_effort(bot, store);
    let access = bot.bot.access;
    let routine = match (&bot.working, bot.bot.running) {
        (Some(working), true) => Some(format!("Running {working}")),
        _ => crate::transcript::mention_cards::next_routine(bot),
    };
    let described = !bot.bot.description.is_empty();
    let names = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child(bot.bot.name.clone()),
        )
        .when(described, |names| {
            names.child(
                div()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .line_clamp(2)
                    .child(bot.bot.description.clone()),
            )
        });
    let header = div()
        .flex()
        .gap(px(10.))
        .map(|header| if described { header.items_start() } else { header.items_center() })
        .child(moving_face(&bot.drawing, face_color(bot.color, cx), BOT_FACE.side(), Mood::of(bot)))
        .child(names);
    dropdown_card(div(), cx)
        .max_w(px(MAX_WIDTH))
        .p(px(12.))
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .pt(px(10.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(card_line(model, false, mark, logos::agent_icon(agent, ICON, cx), c))
                .when_some(effort, |lines, effort| {
                    lines.child(line(
                        effort_label(&effort),
                        icons::symbol(effort_symbol(&effort), ICON).into_any_element(),
                        c,
                    ))
                })
                .child(line(
                    access_label(access).to_string(),
                    icons::symbol(access_symbol(access), ICON).into_any_element(),
                    c,
                ))
                .children(server_line(store, &bot.server_id, cx)),
        )
        .when_some(routine, |card, routine| {
            card.child(div().py(px(10.)).child(divider_on(Surface::Popover, cx))).child(line(
                routine,
                icons::symbol("repeat", ICON).into_any_element(),
                c,
            ))
        })
}

/// The effort a bot runs at, the model's own when it has none, where the model its label names
/// takes one; the one it was given while its server's models are not known.
fn bot_effort(bot: &BotView, store: &crate::store::Store) -> Option<String> {
    let given = bot.bot.effort.clone().filter(|effort| !effort.is_empty());
    let offered: Vec<_> = store
        .server(Some(&bot.server_id))
        .map(|server| server.models.iter().filter(|model| model.agent == bot.bot.agent).cloned().collect())
        .unwrap_or_default();
    let Some(model) = Server::model(bot.bot.model.as_deref(), Some(&bot.bot.agent_account), &offered) else {
        return given;
    };
    if model.efforts.is_empty() {
        return None;
    }
    match given {
        Some(effort) if model.effort_choices().contains(&effort) => Some(effort),
        _ => Some(model.default_effort.clone().unwrap_or_default()),
    }
}

/// What a group chat is: its bots in the order they answer, whether it is closed, and its server.
fn group_card(group: &GroupView, store: &crate::store::Store, cx: &App) -> Div {
    let c = colors(cx);
    let members = group.faces.iter().take(MEMBERS_SHOWN).map(|face| {
        let face_icon = bot_face(&face.drawing, face_color(face.color, cx), ICON.side()).into_any_element();
        line(face.name.clone(), face_icon, c)
    });
    let more = group.faces.len().saturating_sub(MEMBERS_SHOWN);
    let closed = group.group.closed.then(|| {
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .child(div().flex_shrink_0().child(icons::symbol("lock", ICON)))
            .child(div().min_w_0().child("Fewer than two bots are left, so it can only be read."))
    });
    framed(group.group.title.clone(), cx).child(
        div()
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(members)
            .when(more > 0, |lines| {
                lines.child(line(format!("{more} more"), icons::symbol("users", ICON).into_any_element(), c))
            })
            .children(closed)
            .children(server_line(store, &group.server_id, cx)),
    )
}
