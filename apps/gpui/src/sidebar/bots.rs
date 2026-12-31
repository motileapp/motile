//! The bots' and the group chats' rows: an awake one among the active threads with its face beside
//! its name and what it said last, a working or sleeping one on one quiet line, what each is up to,
//! and their menus: `BotRows.swift`, `GroupRows.swift`.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::FaceDrawing;

use super::rows::{first_line_jump_hint, slim_jump_hint, thread_status};
use super::{
    BOTTOM_PADDING, FIRST_LINE_HEIGHT, ROW_PADDING, Sidebar, TOP_PADDING, first_line_button, row_layer, stop_press,
};
use crate::models::{ThreadInfo, ago};
use crate::store::Store;
use crate::theme::{ControlSize, IconSize, Layer, Surface, TextSize, colors};
use crate::ui::bot_face::{Mood, face_color, group_faces, moving_face};
use crate::ui::dropdown::{ChoiceDropdown, DropdownChoice};
use crate::ui::menu::Menu;
use crate::ui::{ActionButton, dropdown_list, icons, tooltip};

/// The room between a face and the lines beside it.
const FACE_GAP: f32 = 10.;
/// The second line of an awake chat's row.
const PREVIEW_HEIGHT: f32 = 18.;
/// How far each of an awake chat's lines moves toward the other, from where a thread's row has them.
const LINE_TUCK: f32 = 1.;

/// Whose face a chat's row shows.
enum Faces {
    Bot(FaceDrawing, &'static str, Mood),
    Group(Vec<(FaceDrawing, &'static str)>),
}

/// What a bot's or a group chat's row shows.
struct ChatLook {
    bot_id: Option<String>,
    group_id: Option<String>,
    name: String,
    faces: Faces,
    preview: String,
    /// What it does while it works: the routine a bot runs, or who in a group answers.
    doing: Option<String>,
    needs_you: bool,
    deleting: bool,
    muted: bool,
    unread: bool,
    last_at: Option<f64>,
    out_of_reach: bool,
}

impl ChatLook {
    fn of(store: &Store, chat: &ThreadInfo) -> Option<Self> {
        if let Some(bot) = store.bot_of_chat(&chat.id) {
            let preview = if bot.preview.is_empty() { "Bot".to_string() } else { bot.preview.clone() };
            return Some(Self {
                bot_id: Some(bot.bot.id.clone()),
                group_id: None,
                name: bot.bot.name.clone(),
                faces: Faces::Bot(bot.drawing.clone(), bot.color, Mood::of(bot)),
                preview,
                doing: bot.working.clone(),
                needs_you: bot.needs_you,
                deleting: bot.deleting,
                muted: bot.bot.muted,
                unread: bot.unread,
                last_at: bot.last_at,
                out_of_reach: bot.out_of_reach,
            });
        }
        let group = store.group_of_chat(&chat.id)?;
        let preview = match &group.speaking_name {
            Some(name) => format!("{name} is answering"),
            None if group.preview.is_empty() => "Group chat".to_string(),
            None => group.preview.clone(),
        };
        Some(Self {
            bot_id: None,
            group_id: Some(group.group.id.clone()),
            name: group.group.title.clone(),
            faces: Faces::Group(group.faces.iter().map(|face| (face.drawing.clone(), face.color)).collect()),
            preview,
            doing: group.speaking_name.clone(),
            needs_you: group.needs_you,
            deleting: false,
            muted: group.group.muted,
            unread: group.unread,
            last_at: group.last_at,
            out_of_reach: group.out_of_reach,
        })
    }

    /// The faces `side` points square, the group's overlapped on `backdrop`.
    fn face(&self, side: f32, backdrop: Hsla, cx: &App) -> Div {
        match &self.faces {
            Faces::Bot(drawing, color, mood) => moving_face(drawing, face_color(color, cx), side, *mood),
            Faces::Group(faces) => {
                let faces: Vec<(FaceDrawing, Hsla)> =
                    faces.iter().map(|(drawing, color)| (drawing.clone(), face_color(color, cx))).collect();
                group_faces(&faces, side, backdrop)
            }
        }
    }

    /// Sleeps it, from its row.
    fn sleep(&self, store: &mut Store, cx: &mut Context<Store>) {
        if let Some(id) = &self.bot_id {
            store.sleep_bot(id, true, cx);
        } else if let Some(id) = &self.group_id {
            store.sleep_group(id, true, cx);
        }
    }

    fn wake(&self, store: &mut Store) {
        if let Some(id) = &self.bot_id {
            store.wake_bot(id, false);
        } else if let Some(id) = &self.group_id {
            store.wake_group(id, false);
        }
    }
}

/// The colour a row's light leaves under a group's faces, which hide the faces behind them.
fn backdrop(selected: bool, hovering: bool, cx: &App) -> Hsla {
    let c = colors(cx);
    match (selected, hovering) {
        (true, _) => Surface::Background.layer(Layer::RowSelected, c),
        (false, true) => Surface::Background.layer(Layer::Row, c),
        _ => c.background,
    }
}

/// What a bot or a group chat is up to: it needs the user, works, was stopped, or else how long ago
/// it last said something, with a dot while that is unread.
fn chat_status(look: &ChatLook, chat: &ThreadInfo, cx: &App) -> AnyElement {
    let c = colors(cx);
    if look.needs_you && !look.deleting {
        return div()
            .flex()
            .items_center()
            .gap(px(3.))
            .text_color(c.warning)
            .child(icons::symbol("hand", IconSize::Sm))
            .child(div().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).whitespace_nowrap().child("Needs you"))
            .into_any_element();
    }
    if look.deleting || chat.working() || chat.monitoring || chat.interruption.is_some() {
        return thread_status(chat, false, cx);
    }
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_color(c.muted_stronger_foreground)
        .when(look.muted, |status| {
            status.child(
                div()
                    .id(SharedString::from(format!("muted-{}", chat.id)))
                    .child(icons::symbol("bell-off", IconSize::Sm))
                    .tooltip(tooltip("Muted")),
            )
        })
        .when(look.unread, |status| status.child(div().size(px(6.)).rounded_full().bg(c.success)))
        .when_some(look.last_at, |status, at| {
            status.child(div().text_size(TextSize::Xs).whitespace_nowrap().child(ago(at)))
        })
        .into_any_element()
}

/// A menu item's action on the bot or the group chat `id`.
fn act(
    store: &Entity<Store>,
    id: &str,
    action: impl Fn(&mut Store, &str, &mut Context<Store>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let (store, id) = (store.clone(), id.to_string());
    move |_, cx| {
        store.update(cx, |store, cx| {
            action(store, &id, cx);
            cx.notify();
        })
    }
}

/// What a bot's or a group chat's menu offers: resting or waking it, muting it and its settings,
/// starting a group chat with a bot whose server has another, then deleting it. A bot being
/// deleted has none.
pub fn chat_menu(store: &Entity<Store>, chat_id: &str, cx: &App) -> Option<Menu> {
    let state = store.read(cx);
    let asleep = state.threads.get(chat_id).is_some_and(|chat| chat.asleep.is_some());
    let sleep = if asleep { "Wake" } else { "Rest" };
    if let Some(bot) = state.bot_of_chat(chat_id) {
        if bot.deleting {
            return None;
        }
        let (id, muted) = (bot.bot.id.as_str(), bot.bot.muted);
        let groupable = state.bots_of_server(&bot.server_id).len() >= 2;
        let menu = Menu::new()
            .item(
                sleep,
                act(store, id, move |store, id, cx| match asleep {
                    true => store.wake_bot(id, false),
                    false => store.sleep_bot(id, true, cx),
                }),
            )
            .item(
                if muted { "Unmute" } else { "Mute" },
                act(store, id, move |store, id, _| store.set_bot_muted(id, !muted)),
            )
            .item("Settings", act(store, id, |store, id, _| store.open_bot_settings(id)))
            .when(groupable, |menu| {
                let group = act(store, id, |store, id, _| store.open_new_group(vec![id.to_string()]));
                menu.separator().item("New Group Chat", group)
            })
            .separator()
            .item("Delete", act(store, id, |store, id, _| store.bots.deleting = Some(id.to_string())));
        return Some(menu);
    }
    let group = state.group_of_chat(chat_id)?;
    let (id, muted) = (group.group.id.as_str(), group.group.muted);
    let menu = Menu::new()
        .item(
            sleep,
            act(store, id, move |store, id, cx| match asleep {
                true => store.wake_group(id, false),
                false => store.sleep_group(id, true, cx),
            }),
        )
        .item(
            if muted { "Unmute" } else { "Mute" },
            act(store, id, move |store, id, _| store.set_group_muted(id, !muted)),
        )
        .item("Settings", act(store, id, |store, id, _| store.open_group_settings(id)))
        .separator()
        .item("Delete", act(store, id, |store, id, _| store.bots.deleting_group = Some(id.to_string())));
    Some(menu)
}

/// What the header's "+" offers, each with its symbol, as the Mac app's: a thread, a project, a
/// bot or a group chat. A group chat can be begun on any server a bot can be made on: its picker
/// says when the server needs another bot first.
pub fn new_dropdown(store: &Entity<Store>, cx: &App) -> ChoiceDropdown {
    let bots = !store.read(cx).bot_servers().is_empty();
    let muted = colors(cx).muted_foreground;
    let action = |title: &'static str, symbol: &'static str, run: fn(&mut Store, &mut Context<Store>)| {
        let store = store.clone();
        DropdownChoice::action(title, move |_, cx| {
            store.update(cx, |store, cx| {
                run(store, cx);
                cx.notify();
            })
        })
        .picture(icons::symbol(symbol, dropdown_list::SYMBOL).text_color(muted))
    };
    ChoiceDropdown::actions(
        "new-menu",
        "plus",
        "New thread, project, bot or group chat",
        vec![
            action("New Thread", "square-pen", Store::new_thread),
            action("Add Project", "folder-plus", |store, _| store.add_project()),
            action("Create Bot", "bot-face", |store, _| store.open_new_bot(String::new())).enabled(bots),
            action("Create Group Chat", "bot-group", |store, _| store.open_new_group(Vec::new())).enabled(bots),
        ],
    )
}

impl Sidebar {
    /// An awake bot's or group chat's row, inside its light: its face beside its name and what it
    /// is up to, then what it said last. Under the pointer its status gives way to Sleep.
    pub(super) fn chat_row_content(
        &self,
        chat: &ThreadInfo,
        selected: bool,
        hovering: bool,
        jump: Option<String>,
        cx: &App,
    ) -> Option<Div> {
        let c = colors(cx);
        let look = ChatLook::of(self.store.read(cx), chat)?;
        let trailing = if let Some(jump) = jump {
            first_line_jump_hint(jump, cx)
        } else if hovering && !look.deleting && !look.out_of_reach {
            let store = self.store.clone();
            let id = chat.id.clone();
            // It rests as a thread is archived, with the same check.
            let button = ActionButton::new(SharedString::from(format!("sleep-{id}")), "Rest")
                .symbol("check")
                .symbol_size(ControlSize::Small.small_symbol())
                .ghost()
                .small()
                .row(row_layer(selected))
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        let Some(chat) = store.threads.get(&id).cloned() else { return };
                        let Some(look) = ChatLook::of(store, &chat) else { return };
                        look.sleep(store, cx);
                        cx.notify();
                    })
                });
            first_line_button(stop_press(button), LINE_TUCK).into_any_element()
        } else {
            chat_status(&look, chat, cx)
        };
        let title_color = if selected || hovering { c.foreground } else { c.muted_foreground };
        let preview_color = if look.unread { title_color } else { c.muted_stronger_foreground };
        let content = div()
            .relative()
            .size_full()
            .px(px(ROW_PADDING))
            .pt(px(TOP_PADDING))
            .pb(px(BOTTOM_PADDING))
            .flex()
            .items_center()
            .gap(px(FACE_GAP))
            .child(look.face(IconSize::Xxl.side(), backdrop(selected, hovering, cx), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .top(px(LINE_TUCK))
                            .h(px(FIRST_LINE_HEIGHT))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(TextSize::Sm)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(title_color)
                                    .truncate()
                                    .child(look.name.clone()),
                            )
                            .child(div().flex_1().min_w(px(6.)))
                            .child(div().flex_shrink_0().child(trailing)),
                    )
                    .child(
                        div()
                            .relative()
                            .top(px(-LINE_TUCK))
                            .h(px(PREVIEW_HEIGHT))
                            .line_height(px(PREVIEW_HEIGHT))
                            .min_w_0()
                            .text_size(TextSize::Xs)
                            .text_color(preview_color)
                            .truncate()
                            .child(look.preview.clone()),
                    ),
            );
        Some(content)
    }

    /// A working or sleeping bot or group chat: one quiet line with its face, its name and what it
    /// does, and how long it has been asleep or what it is up to. A sleeping one is woken from its
    /// row.
    pub(super) fn slim_chat_content(
        &self,
        chat: &ThreadInfo,
        selected: bool,
        hovering: bool,
        jump: Option<String>,
        cx: &App,
    ) -> Option<AnyElement> {
        let c = colors(cx);
        let look = ChatLook::of(self.store.read(cx), chat)?;
        let asleep = chat.asleep.filter(|_| !look.deleting && jump.is_none());
        let layer = row_layer(selected).unwrap_or(Layer::Row);
        let trailing = match (jump, asleep) {
            (Some(jump), _) => slim_jump_hint(jump, cx),
            (None, Some(at)) => div()
                .text_size(TextSize::Xs)
                .text_color(c.muted_stronger_foreground)
                .whitespace_nowrap()
                .when(hovering, |time| time.opacity(0.))
                .child(ago(at))
                .into_any_element(),
            (None, None) => chat_status(&look, chat, cx),
        };
        let wake = asleep.filter(|_| hovering).map(|_| {
            let (store, id) = (self.store.clone(), chat.id.clone());
            // It wakes as a thread is unarchived, with the same arrow back.
            let button = ActionButton::icon(SharedString::from(format!("wake-{id}")), "undo-2", "Wake")
                .size(ControlSize::Inset)
                .row(Some(layer))
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        let Some(chat) = store.threads.get(&id).cloned() else { return };
                        let Some(look) = ChatLook::of(store, &chat) else { return };
                        look.wake(store);
                        cx.notify();
                    })
                });
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(ControlSize::INSET_MARGIN))
                .flex()
                .items_center()
                .child(stop_press(button))
        });
        let doing = look.doing.clone().filter(|_| chat.asleep.is_none());
        let line = div()
            .relative()
            .size_full()
            .px(px(ROW_PADDING))
            .flex()
            .items_center()
            .gap(px(7.))
            .child(look.face(IconSize::Md.side(), backdrop(selected, hovering, cx), cx))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .text_size(TextSize::Sm)
                    .child(
                        div()
                            .min_w_0()
                            .when(chat.asleep.is_none(), |name| name.font_weight(FontWeight::MEDIUM))
                            .text_color(if selected || hovering { c.foreground } else { c.muted_foreground })
                            .truncate()
                            .child(look.name.clone()),
                    )
                    .when_some(doing, |line, doing| {
                        line.child(
                            div()
                                .min_w_0()
                                .text_color(c.muted_stronger_foreground)
                                .truncate()
                                .child(format!(" · {doing}")),
                        )
                    }),
            )
            .child(div().flex_1().min_w(px(6.)))
            .child(div().flex_shrink_0().child(trailing))
            .children(wake);
        Some(line.into_any_element())
    }
}

/// What a bot's or a group chat's chat the search found shows in place of a thread's project and
/// status: its face, what it is up to, what it said last and who says its messages.
pub(super) struct FoundChat {
    pub face: Div,
    pub status: AnyElement,
    pub preview: String,
    pub speaker: String,
}

impl Sidebar {
    pub(super) fn found_chat(&self, chat: &ThreadInfo, highlighted: bool, cx: &App) -> Option<FoundChat> {
        let look = ChatLook::of(self.store.read(cx), chat)?;
        let status = match chat.asleep {
            Some(at) => div()
                .text_size(TextSize::Xs)
                .text_color(colors(cx).muted_stronger_foreground)
                .whitespace_nowrap()
                .child(ago(at))
                .into_any_element(),
            None => chat_status(&look, chat, cx),
        };
        let speaker = if look.bot_id.is_some() { look.name.clone() } else { "Agent".to_string() };
        Some(FoundChat {
            face: look.face(IconSize::Md.side(), backdrop(false, highlighted, cx), cx),
            status,
            preview: look.preview,
            speaker,
        })
    }
}
