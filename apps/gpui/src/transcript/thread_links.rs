//! The chips of the threads a message links to: a click opens the thread, and resting the pointer
//! on one shows a card of how the thread is now.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::models::{Project, ThreadInfo, agent_name};
use crate::store::Store;
use crate::theme::{IconSize, Radius, TextSize, colors};
use crate::ui::skill_chip::Lead;
use crate::ui::{icons, logos};

/// What a thread's chip shows when the thread isn't on any of the account's servers.
const UNKNOWN: &str = "message-square";

/// How long the pointer rests on a chip before its card shows, as long as a tooltip waits.
const CARD_DELAY: Duration = Duration::from_millis(600);
const CARD_GAP: f32 = 6.;
const CARD_WIDTH: f32 = 280.;

#[derive(Default)]
struct ThreadLinks {
    store: Option<WeakEntity<Store>>,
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

pub fn install(store: &Entity<Store>, cx: &mut App) {
    cx.default_global::<ThreadLinks>().store = Some(store.downgrade());
}

/// The store the chips open threads and files in.
pub fn store(cx: &App) -> Option<Entity<Store>> {
    cx.try_global::<ThreadLinks>()?.store.as_ref()?.upgrade()
}

/// The project of the thread a chip links to.
fn project_of(url: &str, cx: &App) -> Option<Project> {
    let (_, thread_id) = motile_protocol::thread_links::parse(url)?;
    let store = store(cx)?;
    let store = store.read(cx);
    let thread = store.threads.get(thread_id)?;
    store.project(Some(&thread.project_id)).cloned()
}

/// The icon of a thread's project, as its chip in the composer and its row in the menu show it:
/// its file in its own colours, or else its symbol in `color`.
pub fn icon(url: &str, size: IconSize, color: Hsla, cx: &App) -> AnyElement {
    let Some(project) = project_of(url, cx) else {
        return icons::symbol(UNKNOWN, size).text_color(color).into_any_element();
    };
    match project.icon_path.clone() {
        Some(path) => logos::icon_file(path, size, project.symbol(), cx),
        None => icons::symbol(project.symbol(), size).text_color(color).into_any_element(),
    }
}

/// What leads a thread's chip in a message: its project's icon once it is read, or else its symbol.
pub fn lead(url: &str, window: &mut Window, cx: &mut App) -> Lead {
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
pub fn open(url: &str, _window: &mut Window, cx: &mut App) {
    leave(cx);
    let Some(store) = cx.default_global::<ThreadLinks>().store.clone() else { return };
    let url = url.to_string();
    let _ = store.update(cx, |store, cx| {
        store.open_thread_link(&url, cx);
        cx.notify();
    });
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
pub fn card(store: &Store, cx: &App) -> Option<AnyElement> {
    let hovered = cx.try_global::<ThreadLinks>()?.hovered.as_ref().filter(|hovered| hovered.shown)?;
    let (_, thread_id) = motile_protocol::thread_links::parse(&hovered.url)?;
    let thread = store.threads.get(thread_id)?;
    let origin = point(hovered.bounds.left(), hovered.bounds.bottom() + px(CARD_GAP));
    let card = crate::ui::parts::popover_card(details(store, thread, cx), Radius::MD, cx);
    let placed = anchored().position(origin).snap_to_window_with_margin(px(8.)).child(card);
    Some(deferred(placed).with_priority(3).into_any_element())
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
