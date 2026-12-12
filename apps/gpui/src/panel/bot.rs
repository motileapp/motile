//! A bot's tabs in the right panel, its pages, its routines and its memory, and a group chat's
//! members.

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::bots::groups::{GroupView, MemberView};
use motile_core::bots::{BotView, PageView, RoutineView};
use motile_protocol::wire::{BotFile, Trigger};

use super::ROW_MARGIN;
use super::state::Loaded;
use super::view::{BAR_GAP, RightPanelView};
use crate::store::pull_requests::{Text, read_blocks};
use crate::store::{Selection, Store};
use crate::theme::{IconSize, Radius, Surface, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::menu::Menu;
use crate::ui::{ActionButton, Spinner, Switch, TextArea, beside, edges, highlight, icons};

/// How tall the first line of a row is, which its symbol and its switch centre on.
const LINE: f32 = 20.;

fn counted(count: usize, one: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") }
}

fn bar_title(text: String, cx: &App) -> Div {
    div().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).text_color(colors(cx).muted_foreground).child(text)
}

fn list(id: &'static str, rows: impl IntoIterator<Item = impl IntoElement>, inset: f32) -> AnyElement {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .child(div().px(px(inset)).py(px(6.)).pb(px(super::END_ROOM)).flex().flex_col().children(rows))
        .into_any_element()
}

/// Runs something on the store.
fn act(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, cx| {
        store.update(cx, |store, cx| {
            run(store, cx);
            cx.notify();
        })
    }
}

// Pages

/// The bot's pages, the latest changed first; a click opens one.
pub fn pages_surface(bot: &BotView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let bar = RightPanelView::bar(bar_title(counted(bot.pages.len(), "page"), cx), cx);
    if bot.pages.is_empty() {
        let text = format!("No pages yet. Ask {} to make one, like a dashboard it keeps current.", bot.bot.name);
        return RightPanelView::surface(bar, RightPanelView::message(text, false, cx));
    }
    let rows = bot.pages.iter().map(|page| page_row(&bot.bot.id, page, store, cx));
    RightPanelView::surface(bar, list("bot-pages", rows, 6.))
}

fn page_row(bot_id: &str, page: &PageView, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("page-{}", page.page.slug).into();
    let open = act(store, {
        let (bot_id, slug) = (bot_id.to_string(), page.page.slug.clone());
        move |store, cx| store.open_page(&bot_id, &slug, cx)
    });
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(8. + ROW_MARGIN))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
        .child(
            div()
                .relative()
                .h(px(LINE))
                .flex()
                .items_center()
                .child(icons::symbol("layout-dashboard", IconSize::Md).text_color(c.foreground)),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .min_h(px(LINE))
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(page.page.title.clone()),
                )
                .when(!page.page.description.is_empty(), |text| {
                    text.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(page.page.description.clone()),
                    )
                })
                .child(
                    div()
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_stronger_foreground)
                        .truncate()
                        .child(page.updated_text.clone()),
                ),
        )
        .on_click(move |_, window, cx| open(window, cx))
}

// Routines

/// The bot's routines: what each does by itself and when, switched on or off, and the way to a
/// new one.
pub fn routines_surface(bot: &BotView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let bot_id = bot.bot.id.clone();
    let new = ActionButton::new("new-routine", "New")
        .symbol("plus")
        .ghost()
        .help("New routine")
        .disabled(bot.deleting || bot.out_of_reach)
        .on_click({
            let store = store.clone();
            move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.bots.new_routine = Some(bot_id.clone());
                    cx.notify();
                })
            }
        });
    let bar = RightPanelView::bar(
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(bar_title(counted(bot.routines.len(), "routine"), cx))
            .child(div().flex_1())
            .child(new),
        cx,
    );
    if bot.routines.is_empty() {
        let text = format!("No routines yet. Ask {} to do something on a schedule, or make one here.", bot.bot.name);
        return RightPanelView::surface(bar, RightPanelView::message(text, false, cx));
    }
    let rows = bot.routines.iter().map(|routine| routine_row(&bot.bot.id, routine, store, cx));
    RightPanelView::surface(bar, list("bot-routines", rows, 0.))
}

fn routine_symbol(trigger: &Trigger) -> &'static str {
    match trigger {
        Trigger::Watch { .. } => "eye",
        Trigger::Every { .. } => "repeat",
        _ => "clock",
    }
}

fn routine_row(bot_id: &str, view: &RoutineView, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let routine = &view.routine;
    let enabled = routine.enabled;
    let status = [Some(view.status_text.clone()), view.next_text.clone()].into_iter().flatten().collect::<Vec<_>>();
    let status_color = if view.paused {
        c.warning
    } else if view.running {
        c.process
    } else {
        c.muted_stronger_foreground
    };
    let (ids, menu_store) = ((bot_id.to_string(), routine.id.clone()), store.clone());
    let (running, built_in) = (view.running, routine.built_in);
    let switch = {
        let (store, (bot_id, routine_id)) = (store.clone(), ids.clone());
        Switch::new(SharedString::from(format!("routine-switch-{routine_id}")), enabled).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                store.enable_routine(&bot_id, &routine_id, on);
                cx.notify();
            })
        })
    };
    let symbol: AnyElement = if view.running {
        Spinner::new(IconSize::Md).render(cx).into_any_element()
    } else {
        icons::symbol(routine_symbol(&routine.trigger), IconSize::Md)
            .text_color(if enabled { c.foreground } else { c.muted_stronger_foreground })
            .into_any_element()
    };
    div()
        .id(SharedString::from(format!("routine-{}", routine.id)))
        .px(px(14.))
        .py(px(8.))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().h(px(LINE)).flex().items_center().text_color(c.process).child(symbol))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .min_h(px(LINE))
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if enabled { c.foreground } else { c.muted_foreground })
                        .truncate()
                        .child(routine.name.clone()),
                )
                .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(view.trigger_text.clone()))
                .child(div().text_size(TextSize::Xs).text_color(status_color).child(status.join(" · "))),
        )
        .child(div().h(px(LINE)).flex().items_center().child(switch))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let (bot_id, routine_id) = ids.clone();
            let (run_bot, run_routine) = (bot_id.clone(), routine_id.clone());
            Menu::new()
                .item_if(
                    !running,
                    "Run Now",
                    act(&menu_store, move |store, _| store.run_routine(&run_bot, &run_routine)),
                )
                .when(!built_in, |menu| {
                    menu.danger_item(
                        "Delete",
                        act(&menu_store, move |store, _| store.delete_routine(&bot_id, &routine_id)),
                    )
                })
                .show(event.position, window, cx);
        })
}

// Memory

/// The bot's `MEMORY.md`, shown as it reads, and edited in place.
pub struct MemoryView {
    store: Entity<Store>,
    bot_id: String,
    memory: Loaded<String>,
    blocks: Vec<Text>,
    draft: Option<Entity<TextareaState>>,
    saving: bool,
}

impl MemoryView {
    pub fn new(store: Entity<Store>, bot_id: String, cx: &mut Context<Self>) -> Self {
        let mut view = Self { store, bot_id, memory: Loaded::Loading, blocks: Vec::new(), draft: None, saving: false };
        view.load(cx);
        view
    }

    pub fn bot_id(&self) -> &str {
        &self.bot_id
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let bot_id = self.bot_id.clone();
        self.store.update(cx, |store, _| {
            store.read_bot_file(&bot_id, BotFile::Memory, move |store, read, cx| {
                let _ = this.update(cx, |view, cx| match read {
                    Ok(text) => view.show(text, store, cx),
                    Err(message) => {
                        view.memory = Loaded::Failed(message);
                        cx.notify();
                    }
                });
            });
        });
    }

    /// Shows the text once the core has made its Markdown ready to draw.
    fn show(&mut self, text: String, store: &mut Store, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        store.ask(Command::Markdown { text: text.clone() }, move |_, reply, cx| {
            let _ = this.update(cx, |view, cx| {
                view.blocks = reply.map(|answer| read_blocks(&answer["blocks"])).unwrap_or_default();
                view.memory = Loaded::Ready(text);
                cx.notify();
            });
        });
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.memory.value().cloned() else { return };
        let draft =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("What the bot remembers").default_value(text));
        cx.subscribe(&draft, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        draft.update(cx, |draft, cx| draft.focus(window, cx));
        self.draft = Some(draft);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let text = draft.read(cx).value().to_string();
        self.saving = true;
        let (this, bot_id) = (cx.entity().downgrade(), self.bot_id.clone());
        self.store.update(cx, |store, _| {
            store.write_bot_file(&bot_id, BotFile::Memory, text.clone(), move |store, written, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.saving = false;
                    cx.notify();
                    if !written {
                        return;
                    }
                    view.draft = None;
                    view.show(text, store, cx);
                });
            });
        });
        cx.notify();
    }

    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let buttons = match &self.draft {
            Some(draft) => {
                let unchanged = self.memory.value().is_some_and(|text| *text == draft.read(cx).value().as_ref());
                let (cancel, save) = (this.clone(), this);
                div()
                    .flex()
                    .items_center()
                    .child(ActionButton::new("memory-cancel", "Cancel").ghost().margin(beside(0., BAR_GAP)).on_click(
                        move |_, _, cx| {
                            let _ = cancel.update(cx, |view, cx| {
                                view.draft = None;
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        ActionButton::new("memory-save", "Save")
                            .primary()
                            .pending(self.saving)
                            .disabled(unchanged)
                            .on_click(move |_, _, cx| {
                                let _ = save.update(cx, |view, cx| view.save(cx));
                            }),
                    )
            }
            None => {
                let (reload, edit) = (this.clone(), this);
                div()
                    .flex()
                    .items_center()
                    .child(
                        ActionButton::icon("memory-reload", "rotate-cw", "Read the memory again")
                            .margin(beside(0., BAR_GAP))
                            .on_click(move |_, _, cx| {
                                let _ = reload.update(cx, |view, cx| view.load(cx));
                            }),
                    )
                    .child(
                        ActionButton::icon("memory-edit", "pencil", "Edit the memory")
                            .disabled(self.memory.value().is_none())
                            .on_click(move |_, window, cx| {
                                let _ = edit.update(cx, |view, cx| view.edit(window, cx));
                            }),
                    )
            }
        };
        RightPanelView::bar(
            div()
                .flex_1()
                .flex()
                .items_center()
                .child(bar_title("MEMORY.md".into(), cx))
                .child(div().flex_1())
                .child(buttons),
            cx,
        )
    }
}

impl Render for MemoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.bar(cx);
        let name = self.store.read(cx).bot(&self.bot_id).map(|bot| bot.bot.name.clone()).unwrap_or_default();
        let body = match (&self.draft, &self.memory) {
            (Some(draft), _) => div().size_full().p(px(12.)).child(TextArea::new(draft).fills(true)).into_any_element(),
            (None, Loaded::Loading) => RightPanelView::loading(cx),
            (None, Loaded::Failed(message)) => RightPanelView::message(message.clone(), true, cx),
            (None, Loaded::Ready(text)) if text.trim().is_empty() => RightPanelView::message(
                format!("{name} remembers nothing yet. Tell it to remember something, or edit its memory."),
                false,
                cx,
            ),
            (None, Loaded::Ready(_)) => div()
                .id("bot-memory")
                .size_full()
                .overflow_y_scroll()
                .child(div().p(px(14.)).pb(px(super::END_ROOM)).child(super::pull_request::text_blocks(
                    "bot-memory",
                    &self.blocks,
                    Surface::Background,
                    cx,
                )))
                .into_any_element(),
        };
        RightPanelView::surface(bar, body)
    }
}

// Members

/// A group chat's bots, in the order they answer; a click opens one's own chat.
pub fn members_surface(group: &GroupView, store: &Entity<Store>, cx: &App) -> AnyElement {
    let group_id = group.group.id.clone();
    let change = ActionButton::icon("change-members", "pencil", "Change the members").on_click({
        let store = store.clone();
        move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_group_settings(&group_id);
                cx.notify();
            })
        }
    });
    let bar = RightPanelView::bar(
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(bar_title(counted(group.faces.len(), "member"), cx))
            .child(div().flex_1())
            .child(change),
        cx,
    );
    if group.faces.is_empty() {
        return RightPanelView::surface(
            bar,
            RightPanelView::message("No bots are left in this group chat.", false, cx),
        );
    }
    let rows = group.faces.iter().map(|face| {
        let speaking = group.speaking_name.as_deref() == Some(face.name.as_str());
        member_row(face, speaking, store, cx)
    });
    RightPanelView::surface(bar, list("group-members", rows, 6.))
}

fn member_row(face: &MemberView, speaking: bool, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("member-{}", face.bot_id).into();
    let description = store.read(cx).bot(&face.bot_id).map(|bot| bot.bot.description.clone()).unwrap_or_default();
    let detail =
        if speaking { Some("Answering".to_string()) } else { Some(description).filter(|text| !text.is_empty()) };
    let open = act(store, {
        let bot_id = face.bot_id.clone();
        move |store, cx| {
            let Some(chat_id) = store.bot(&bot_id).map(|bot| bot.bot.chat_id.clone()) else { return };
            store.select(Selection::Thread(chat_id), cx);
        }
    });
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(8. + ROW_MARGIN))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
        .child(div().relative().child(bot_face(&face.drawing, face_color(face.color, cx), IconSize::Xl.side())))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(face.name.clone()),
                )
                .when_some(detail, |text, detail| {
                    text.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(if speaking { c.process } else { c.muted_foreground })
                            .truncate()
                            .child(detail),
                    )
                }),
        )
        .on_click(move |_, window, cx| open(window, cx))
}
