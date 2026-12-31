//! The chips of the threads a message links to: a click opens the thread, and resting the pointer
//! on one shows a card of how the thread is now. A link to a bot or a group chat opens its chat.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use motile_protocol::thread_links::{self, BOT_SCHEME, GROUP_SCHEME, SCHEME};

use crate::models::{Project, ThreadInfo, agent_name};
use crate::store::Store;
use crate::theme::{IconSize, Radius, TextSize, colors};
use crate::ui::dropdown::drop_from;
use crate::ui::skill_chip::Lead;
use crate::ui::{icons, logos};
use motile_core::render::rows::ChipMember;

/// What a thread's chip shows when the thread isn't on any of the account's servers.
const UNKNOWN: &str = "message-square";

/// How long the pointer rests on a chip before its card shows, as long as a tooltip waits.
const CARD_DELAY: Duration = Duration::from_millis(600);
const CARD_WIDTH: f32 = 280.;

#[derive(Default)]
struct ThreadLinks {
    hovered: Option<Hovered>,
    hovers: u64,
    /// The text and the place of the chip the pointer was last on, which a press keeps.
    pointed: Option<(ElementId, String, Bounds<Pixels>)>,
}

impl Global for ThreadLinks {}

struct Hovered {
    owner: ElementId,
    url: String,
    bounds: Bounds<Pixels>,
    shown: bool,
}

/// The store the chips open threads and files in: the window's in front.
pub fn store(cx: &App) -> Option<Entity<Store>> {
    crate::windows::active_store(cx)
}

/// Whether the address opens a thread, a bot or a group chat.
pub fn is_link(url: &str) -> bool {
    [SCHEME, BOT_SCHEME, GROUP_SCHEME].iter().any(|scheme| url.starts_with(scheme))
}

/// Whether the address is a well formed link to a thread, a bot or a group chat.
pub fn is_well_formed(url: &str) -> bool {
    thread_links::parse(url).is_some()
        || thread_links::parse_bot(url).is_some()
        || thread_links::parse_group(url).is_some()
}

/// The id of the thread an address opens: a bot's or a group chat's is its chat's, once known.
pub fn thread_id_of(url: &str, store: &Store) -> Option<String> {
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
    let hovered = cx.try_global::<ThreadLinks>().and_then(|links| links.hovered.as_ref());
    hovered.is_some_and(|hovered| &hovered.owner == owner && hovered.url == url)
}

/// The text and the place of the chip of `url` the pointer was last on.
pub fn pointed(url: &str, cx: &App) -> Option<(ElementId, Bounds<Pixels>)> {
    let (owner, _, bounds) = cx.try_global::<ThreadLinks>()?.pointed.as_ref().filter(|(_, at, _)| at == url)?;
    Some((owner.clone(), *bounds))
}

/// Opens the thread the chip links to, or says it isn't on any of the account's servers.
pub fn open(url: &str, window: &mut Window, cx: &mut App) {
    leave(cx);
    let in_window = crate::windows::store_of(window.window_handle(), cx);
    let Some(store) = in_window.or_else(|| store(cx)) else { return };
    let url = url.to_string();
    store.update(cx, |store, cx| {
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

    /// Opens the chat of the bot an agent's row is, which answered what it was asked: on the row's
    /// server when it has one, else on the open thread's.
    pub fn open_bot_of_agent(&mut self, server_id: Option<&str>, bot_id: &str, cx: &mut Context<Self>) {
        let open = self.selected_thread().map(|thread| thread.server_id.clone());
        let Some(server) = server_id.map(str::to_string).or(open) else { return };
        self.open_link(&thread_links::bot_url(&server, bot_id), cx);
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
    links.pointed = Some((owner.clone(), url.clone(), bounds));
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
pub fn card(store: &Store, window: &Window, cx: &App) -> Option<AnyElement> {
    let hovered = cx.try_global::<ThreadLinks>()?.hovered.as_ref().filter(|hovered| hovered.shown)?;
    let thread = store.threads.get(&thread_id_of(&hovered.url, store)?)?;
    let details = match (store.bot_of_chat(&thread.id), store.group_of_chat(&thread.id)) {
        (Some(bot), _) => chat_details(bot.bot.name.clone(), store.bot_subtitle(bot), cx),
        (_, Some(group)) => chat_details(group.group.title.clone(), group.subtitle.clone(), cx),
        _ => details(store, thread, cx),
    };
    let card = crate::ui::parts::popover_card(details, Radius::MD, cx);
    let placed = drop_from(hovered.bounds, false, window).in_transcript().child(card);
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
    let agent = agent_name(thread.ran().agent);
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

/// Whether the thread waits for the user, works, monitors or is done.
fn status(thread: &ThreadInfo, cx: &App) -> (&'static str, Hsla) {
    let c = colors(cx);
    if thread.waits_for().is_some() {
        return ("Waiting", c.warning);
    }
    if thread.working() {
        return ("Working", c.process);
    }
    if thread.monitoring {
        return ("Monitoring", c.foreground);
    }
    ("Done", c.success)
}
