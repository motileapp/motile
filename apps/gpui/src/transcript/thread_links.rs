//! The chips of the threads a message links to: a click opens the thread, and resting the pointer
//! on one shows a card of how the thread is now. A link to a bot or a group chat opens its chat.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use motile_protocol::thread_links::{self, BOT_SCHEME, GROUP_SCHEME, SCHEME};

use crate::models::{Project, ThreadInfo, agent_name};
use crate::store::Store;
use crate::theme::{ControlSize, IconSize, Radius, Surface, TextSize, colors};
use crate::ui::skill_chip::Lead;
use crate::ui::{icons, logos};
use motile_core::render::rows::ChipMember;

/// What a thread's chip shows when the thread isn't on any of the account's servers.
const UNKNOWN: &str = "message-square";

/// How long the pointer rests on a chip before its card shows, as long as a tooltip waits.
const CARD_DELAY: Duration = Duration::from_millis(600);
const CARD_GAP: f32 = 6.;
const CARD_WIDTH: f32 = 280.;
const MEMBER_CARD_WIDTH: f32 = 300.;
pub const MEMBER: &str = "motile-member:";
const MEMBER_EDGE: f32 = 14.;
const MEMBER_FACT_GAP: f32 = 8.;
const MEMBER_DESCRIPTION_LINES: usize = 3;
const MEMBER_FACE: IconSize = IconSize::Xxl;
const SETTINGS_SIZE: ControlSize = ControlSize::Regular;

#[derive(Default)]
struct ThreadLinks {
    store: Option<WeakEntity<Store>>,
    hovered: Option<Hovered>,
    hovers: u64,
    /// The @mention whose card a click opened.
    member: Option<Opened>,
}

struct Opened {
    owner: ElementId,
    url: String,
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
}

impl Global for ThreadLinks {}

struct Hovered {
    owner: ElementId,
    url: String,
    bounds: Bounds<Pixels>,
    shown: bool,
}

pub fn install(store: &Entity<Store>, cx: &mut App) {
    cx.default_global::<ThreadLinks>().store = Some(store.downgrade());
}

/// The store the chips open threads and files in.
pub fn store(cx: &App) -> Option<Entity<Store>> {
    cx.try_global::<ThreadLinks>()?.store.as_ref()?.upgrade()
}

/// Whether the address opens a thread, a bot or a group chat.
pub fn is_link(url: &str) -> bool {
    [SCHEME, BOT_SCHEME, GROUP_SCHEME].iter().any(|scheme| url.starts_with(scheme))
}

/// The id of the thread an address opens: a bot's or a group chat's is its chat's, once known.
fn thread_id_of(url: &str, store: &Store) -> Option<String> {
    if let Some((_, thread_id)) = thread_links::parse(url) {
        return Some(thread_id.to_string());
    }
    if let Some((_, bot_id)) = thread_links::parse_bot(url) {
        return store.bot(bot_id).map(|bot| bot.bot.chat_id.clone());
    }
    let (_, group_id) = thread_links::parse_group(url)?;
    store.group(group_id).map(|group| group.group.chat_id.clone())
}

/// The project of the thread a chip links to.
fn project_of(url: &str, cx: &App) -> Option<Project> {
    let store = store(cx)?;
    let store = store.read(cx);
    let thread = store.threads.get(&thread_id_of(url, store)?)?;
    store.project(Some(&thread.project_id)).cloned()
}

/// The symbol of a chip that links to a bot's or a group chat's chat.
fn chat_symbol(url: &str, cx: &App) -> Option<&'static str> {
    let store = store(cx)?;
    let store = store.read(cx);
    let chat = store.threads.get(&thread_id_of(url, store)?)?;
    if chat.bot_id().is_some() {
        return Some("bot");
    }
    chat.group_id().map(|_| "users")
}

/// The face an @mention's chip leads with, from the chip itself.
pub fn member_face(member: &ChipMember, cx: &App) -> Lead {
    Lead::Face((*member.drawing).clone(), crate::ui::bot_face::face_color(&member.color, cx))
}

/// The face of the bot `bot_id`, as its chip in the composer leads with it.
pub fn bot_lead(bot_id: &str, cx: &App) -> Lead {
    let face = store(cx).and_then(|store| {
        let bot = store.read(cx).bot(bot_id)?;
        Some(Lead::Face(bot.drawing.clone(), crate::ui::bot_face::face_color(bot.color, cx)))
    });
    face.unwrap_or(Lead::Symbol(crate::ui::skill_chip::Kind::Member.symbol()))
}

/// What an @mention's chip stands for, which a click opens a card of.
pub fn member_url(bot_id: &str) -> String {
    format!("{MEMBER}{bot_id}")
}

pub fn is_member(url: &str) -> bool {
    url.starts_with(MEMBER)
}

/// The icon of a thread's project, as its chip in the composer and its row in the menu show it:
/// its file in its own colours, or else its symbol in `color`. A bot's chip shows its face.
pub fn icon(url: &str, size: IconSize, color: Hsla, cx: &App) -> AnyElement {
    if let Some(face) = bot_face_of(url, size, cx) {
        return face;
    }
    if let Some(symbol) = chat_symbol(url, cx) {
        return icons::symbol(symbol, size).text_color(color).into_any_element();
    }
    let Some(project) = project_of(url, cx) else {
        return icons::symbol(UNKNOWN, size).text_color(color).into_any_element();
    };
    match project.icon_path.clone() {
        Some(path) => logos::icon_file(path, size, project.symbol(), cx),
        None => icons::symbol(project.symbol(), size).text_color(color).into_any_element(),
    }
}

/// The face of the bot whose chat the address opens.
fn bot_face_of(url: &str, size: IconSize, cx: &App) -> Option<AnyElement> {
    let store = store(cx)?;
    let store = store.read(cx);
    let bot = store.bot_of_chat(&thread_id_of(url, store)?)?;
    let color = crate::ui::bot_face::face_color(bot.color, cx);
    Some(crate::ui::bot_face::bot_face(&bot.drawing, color, size.side()).into_any_element())
}

/// What leads a thread's chip in a message: its project's icon once it is read, or else its symbol.
pub fn lead(url: &str, window: &mut Window, cx: &mut App) -> Lead {
    if let Some(symbol) = chat_symbol(url, cx) {
        return Lead::Symbol(symbol);
    }
    let Some(project) = project_of(url, cx) else { return Lead::Symbol(UNKNOWN) };
    let image = project.icon_path.as_ref().and_then(|path| logos::icon_image(std::path::Path::new(path), window, cx));
    image.map_or(Lead::Symbol(project.symbol()), Lead::Image)
}

/// Whether the pointer is on the chip of `url` in the text `owner`.
pub fn lit(owner: &ElementId, url: &str, cx: &App) -> bool {
    let Some(links) = cx.try_global::<ThreadLinks>() else { return false };
    let hovered = links.hovered.as_ref().is_some_and(|hovered| &hovered.owner == owner && hovered.url == url);
    hovered || links.member.as_ref().is_some_and(|opened| &opened.owner == owner && opened.url == url)
}

/// Opens the thread the chip links to, or says it isn't on any of the account's servers.
pub fn open(url: &str, _window: &mut Window, cx: &mut App) {
    leave(cx);
    let Some(store) = cx.default_global::<ThreadLinks>().store.clone() else { return };
    let url = url.to_string();
    let _ = store.update(cx, |store, cx| {
        store.open_link(&url, cx);
        cx.notify();
    });
}

impl Store {
    /// Opens the thread, the bot or the group chat an address names, or says it isn't on any of
    /// the account's servers.
    pub fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
        if url.starts_with(SCHEME) {
            return self.open_thread_link(url, cx);
        }
        let server = thread_links::parse_bot(url).or_else(|| thread_links::parse_group(url)).map(|(server, _)| server);
        let Some((server, chat_id)) = server.zip(thread_id_of(url, self)) else {
            let what = if url.starts_with(BOT_SCHEME) { "bot" } else { "group chat" };
            return self.fail(format!("That {what} isn't on any of your servers."));
        };
        self.open_thread_link(&thread_links::url(Some(server), &chat_id), cx);
    }
}

/// The chip the pointer is on in the text `owner`, if any, with where it is in the window.
pub fn hover(owner: &ElementId, under: Option<(String, Bounds<Pixels>)>, cx: &mut App) {
    let links = cx.default_global::<ThreadLinks>();
    let Some((url, bounds)) = under else {
        if links.hovered.as_ref().is_some_and(|hovered| &hovered.owner == owner) {
            leave(cx);
        }
        return;
    };
    if links.hovered.as_ref().is_some_and(|hovered| &hovered.owner == owner && hovered.url == url) {
        return;
    }
    links.hovers += 1;
    let hovers = links.hovers;
    links.hovered = Some(Hovered { owner: owner.clone(), url, bounds, shown: false });
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(CARD_DELAY).await;
        cx.update(|cx| {
            let links = cx.default_global::<ThreadLinks>();
            let Some(hovered) = links.hovered.as_mut().filter(|_| links.hovers == hovers) else { return };
            hovered.shown = true;
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The pointer left the chips, or what they were in moved or was pressed.
pub fn leave(cx: &mut App) {
    let links = cx.default_global::<ThreadLinks>();
    if links.hovered.take().is_none() {
        return;
    }
    links.hovers += 1;
    cx.refresh_windows();
}

/// The card of the thread under the pointer, under its chip, once the pointer has rested on it.
pub fn card(store: &Store, cx: &App) -> Option<AnyElement> {
    let hovered = cx.try_global::<ThreadLinks>()?.hovered.as_ref().filter(|hovered| hovered.shown)?;
    let thread = store.threads.get(&thread_id_of(&hovered.url, store)?)?;
    let origin = point(hovered.bounds.left(), hovered.bounds.bottom() + px(CARD_GAP));
    let details = match (store.bot_of_chat(&thread.id), store.group_of_chat(&thread.id)) {
        (Some(bot), _) => chat_details(bot.bot.name.clone(), store.bot_subtitle(bot), cx),
        (_, Some(group)) => chat_details(group.group.title.clone(), group.subtitle.clone(), cx),
        _ => details(store, thread, cx),
    };
    let card = crate::ui::parts::popover_card(details, Radius::MD, cx);
    let placed = anchored().position(origin).snap_to_window_with_margin(px(8.)).child(card);
    Some(deferred(placed).with_priority(3).into_any_element())
}

/// A bot's or a group chat's card: its name, and what it is for or who is in it.
fn chat_details(name: String, subtitle: String, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .w(px(CARD_WIDTH))
        .p(px(10.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child(name),
        )
        .when(!subtitle.is_empty(), |card| {
            card.child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).truncate().child(subtitle))
        })
}

fn details(store: &Store, thread: &ThreadInfo, cx: &App) -> Div {
    let c = colors(cx);
    let (status, color) = status(thread, cx);
    let project = store.project(Some(&thread.project_id)).map(|project| project.name.clone());
    let server = store.server(Some(&thread.server_id)).map(|server| server.name.clone());
    let place = [project, server].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let model = store.model_label(thread);
    let agent = agent_name(thread.agent);
    let runs = if model == agent { model } else { format!("{agent} · {model}") };
    let line = |text: String| div().text_size(TextSize::Xs).text_color(c.muted_foreground).truncate().child(text);
    div()
        .w(px(CARD_WIDTH))
        .p(px(10.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child(thread.title.clone()),
        )
        .when(!place.is_empty(), |card| card.child(line(place)))
        .child(line(runs))
        .child(div().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).text_color(color).child(status))
}

/// Whether the thread waits for the user, works or is done.
fn status(thread: &ThreadInfo, cx: &App) -> (&'static str, Hsla) {
    let c = colors(cx);
    if thread.waits_for().is_some() {
        return ("Waiting", c.warning);
    }
    if thread.working() || thread.busy() {
        return ("Working", c.process);
    }
    ("Done", c.success)
}

/// Opens the card of the bot an @mention's chip in the text `owner` stands for, under the piece
/// of the chip at `bounds`.
pub fn open_member(owner: &ElementId, url: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    leave(cx);
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    cx.default_global::<ThreadLinks>().member =
        Some(Opened { owner: owner.clone(), url: url.to_string(), bounds, focus });
    crate::ui::overlay_opened(cx);
    cx.refresh_windows();
}

pub fn close_member(cx: &mut App) {
    if cx.default_global::<ThreadLinks>().member.take().is_some() {
        cx.refresh_windows();
    }
}

/// The open @mention's card, hung from its chip. Esc or a press elsewhere closes it.
pub fn member_card(window: &Window, cx: &App) -> Option<Deferred> {
    let opened = cx.try_global::<ThreadLinks>()?.member.as_ref()?;
    let store = store(cx)?;
    let bot = store.read(cx).bot(opened.url.strip_prefix(MEMBER)?)?;
    let card = member_details(store.read(cx), bot, cx)
        .id("member-card")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let layer = crate::ui::dropdown::backdrop("member-card-layer", |_, cx| close_member(cx), window)
        .track_focus(&opened.focus)
        .on_key_down(|event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                close_member(cx);
            }
        })
        .child(crate::ui::dropdown::drop_from(opened.bounds, false, window).child(card));
    Some(crate::ui::dropdown::over_content(layer, window))
}

/// A bot's card, as the Mac's `BotChipCard`: its face, name and what it is for, a line, how it
/// is, its model and its next routine, and the ways to its settings and its chat.
fn member_details(store: &Store, bot: &motile_core::bots::BotView, cx: &App) -> Div {
    use crate::ui::bot_face::{Mood, face_color, moving_face};
    let c = colors(cx);
    let tint = face_color(bot.color, cx);
    let (state, state_color) = member_state(bot, cx);
    let model = store.label_of_model(bot.bot.model.as_deref(), &bot.bot.agent_account, bot.bot.agent, &bot.server_id);
    let next = bot
        .routines
        .iter()
        .filter(|routine| routine.next_text.is_some() && routine.routine.next_run_at.is_some())
        .min_by(|a, b| a.routine.next_run_at.unwrap_or(f64::MAX).total_cmp(&b.routine.next_run_at.unwrap_or(f64::MAX)))
        .map(|routine| {
            let when = routine.next_text.as_deref().unwrap_or_default();
            format!("{} · {}", routine.routine.name, when.strip_prefix("Next: ").unwrap_or(when))
        });
    let fact =
        |label: &'static str, value: String, tone: Hsla| {
            div()
                .flex()
                .gap(px(MEMBER_FACT_GAP))
                .text_size(TextSize::Sm)
                .whitespace_nowrap()
                .child(div().flex_none().text_color(c.muted_foreground).child(label))
                .child(
                    div().flex_1().min_w_0().flex().justify_end().child(
                        div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(tone).child(value),
                    ),
                )
        };
    let description = if bot.bot.description.is_empty() { "Bot".to_string() } else { bot.bot.description.clone() };
    let header = div()
        .p(px(MEMBER_EDGE))
        // The settings button lies in its corner.
        .pr(px(settings_inset() + SETTINGS_SIZE.height() + 8.))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(moving_face(&bot.drawing, tint, MEMBER_FACE.side(), Mood::of(bot)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tint)
                        .truncate()
                        .child(bot.bot.name.clone()),
                )
                .child(
                    div()
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_stronger_foreground)
                        .line_clamp(MEMBER_DESCRIPTION_LINES)
                        .child(description),
                ),
        );
    let facts = div()
        .p(px(MEMBER_EDGE))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(fact("State", state, state_color))
        .child(fact("Model", model, c.foreground))
        .when_some(next, |facts, next| facts.child(fact("Next", next, c.foreground)));
    let (bot_id, url) = (bot.bot.id.clone(), thread_links::bot_url(&bot.server_id, &bot.bot.id));
    let help = format!("{}'s settings", bot.bot.name);
    let settings = crate::ui::ActionButton::icon("member-card-settings", "sliders-horizontal", help)
        .size(SETTINGS_SIZE)
        .surface(Surface::Popover)
        .on_click(card_action(move |store, _| store.open_bot_settings(&bot_id)));
    let open = crate::ui::ActionButton::new("member-card-open", "Open Chat")
        .symbol("message-square")
        .primary()
        .size(ControlSize::Regular)
        .fills(true)
        .on_click(card_action(move |store, cx| store.open_link(&url, cx)));
    crate::ui::dropdown_card(div(), cx)
        .relative()
        .w(px(MEMBER_CARD_WIDTH))
        .flex()
        .flex_col()
        .child(header)
        .child(crate::ui::divider_on(Surface::Popover, cx))
        .child(facts)
        .child(div().px(px(MEMBER_EDGE)).pb(px(MEMBER_EDGE)).child(open))
        .child(div().absolute().top(px(settings_inset())).right(px(settings_inset())).child(settings))
}

/// How far the settings button stands from the card's top and right, concentric with its corner.
fn settings_inset() -> f32 {
    crate::ui::dropdown_list::RADIUS - SETTINGS_SIZE.radius()
}

/// A button of the card: it closes the card and does `action` to the store.
fn card_action(
    action: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        close_member(cx);
        let Some(entity) = self::store(cx) else { return };
        entity.update(cx, |store, cx| {
            action(store, cx);
            cx.notify();
        });
    }
}

/// What the bot does now, in the colour the Mac's card says it in.
fn member_state(bot: &motile_core::bots::BotView, cx: &App) -> (String, Hsla) {
    let c = colors(cx);
    if bot.bot.asleep_at.is_some() {
        return ("Asleep".to_string(), c.muted_foreground);
    }
    if bot.needs_you {
        return ("Needs you".to_string(), c.warning);
    }
    if !bot.bot.running {
        return ("Idle".to_string(), c.foreground);
    }
    (bot.working.as_ref().map_or("Working".to_string(), |routine| format!("Running {routine}")), c.process)
}
