//! Bots and group chats: the New Bot page, their settings pages and what they show.

pub mod group_settings;
pub mod new_bot;
mod routine;
mod server_access;
pub mod settings;
pub mod sheets;
pub mod welcome;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::BotView;
use motile_core::bots::face::drawing;
use motile_protocol::wire::{BotColor, BotShape};

use crate::models::Server;
use crate::settings::layout;
use crate::store::Store;
use crate::theme::{self, ControlSize, IconSize, Radius, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::control::Alignment;
use crate::ui::dropdown_list as list;
use crate::ui::reorder::{Handlers, Reorder};
use crate::ui::{ActionButton, ChoiceDropdown, DropdownChoice, PickMark, Variant, edges, highlight, icons, sharing};

type Pick<T> = std::rc::Rc<dyn Fn(T, &mut Window, &mut App)>;

/// What a colour or a shape is called where it is picked.
pub fn title<T: std::fmt::Debug>(choice: T) -> String {
    format!("{choice:?}")
}

/// The room between the face picker's buttons, and between its two rows.
const PICK_GAP: f32 = 4.;
const PICK_ROW_GAP: f32 = 12.;
/// How many shapes, and how many colours, stand in a row of the face picker.
const SHAPE_COLUMNS: usize = 6;
const COLOR_COLUMNS: usize = 5;
/// A colour's dot, as wide as a shape's face looks, unedged: none of the colours fades into the page.
const SWATCH: f32 = 19.;

/// A form's field that picks one of `servers`, as the Mac app's `ServerField`: the chosen one's
/// symbol and name, and its servers dropping as the composer's strip offers them, each with its
/// symbol.
pub fn server_field(
    id: &'static str,
    servers: &[&Server],
    selected: Option<&String>,
    size: ControlSize,
    disabled: bool,
    pick: impl Fn(String, &mut Window, &mut App) + 'static,
    cx: &App,
) -> ChoiceDropdown {
    let c = colors(cx);
    let mark = |server: &Server, size: IconSize| {
        icons::symbol(server.icon, size).when_some(server.down_tint(c), |symbol, tint| symbol.text_color(tint))
    };
    let chosen = servers.iter().find(|server| Some(&server.id) == selected);
    let pick = Rc::new(pick);
    let choices = servers
        .iter()
        .map(|server| {
            let (pick, id) = (pick.clone(), server.id.clone());
            DropdownChoice::new(server.short_name.clone(), Some(&server.id) == selected, move |window, cx| {
                pick(id.clone(), window, cx)
            })
            .picture(mark(server, list::SYMBOL))
        })
        .collect();
    let title = chosen.map_or_else(|| "Choose".to_string(), |server| server.short_name.clone());
    let picture = chosen.map(|server| mark(server, size.symbol()));
    ChoiceDropdown::new(id, title, "Server", choices).fills().button(|button| {
        button
            .variant(Variant::Secondary)
            .size(size)
            .fills(true)
            .alignment(Alignment::Leading)
            .spread(true)
            .truncates(true)
            .placeholder(picture.is_none())
            .disabled(disabled)
            .when_some(picture, |button, picture| button.picture(picture))
    })
}

/// The shapes in rows of six over the colours in rows of five, the chosen one of each marked. Each
/// button takes the presses of its half of the room around it.
pub fn face_picker(
    id: &str,
    shape: BotShape,
    color: BotColor,
    on_shape: impl Fn(BotShape, &mut Window, &mut App) + 'static,
    on_color: impl Fn(BotColor, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let (on_shape, on_color): (Pick<BotShape>, Pick<BotColor>) =
        (std::rc::Rc::new(on_shape), std::rc::Rc::new(on_color));
    let tint = face_color(color.token(), cx);
    let pick_button = |name: String, picture: AnyElement, help: String, selected: bool, margin: Edges<f32>| {
        ActionButton::new(SharedString::from(name), "")
            .picture(picture)
            .symbol_size(IconSize::Xl)
            .help(help)
            .variant(Variant::Choice)
            .large()
            .selected(selected)
            .margin(margin)
    };
    let colors = pick_rows(&BotColor::ALL, COLOR_COLUMNS, PICK_ROW_GAP / 2., 0., |index, option, margin| {
        let pick = on_color.clone();
        let dot =
            div().flex_none().size(px(SWATCH)).rounded_full().bg(face_color(option.token(), cx)).into_any_element();
        pick_button(format!("{id}-color-{index}"), dot, title(option), option == color, margin)
            .on_click(move |_, window, cx| pick(option, window, cx))
            .into_any_element()
    });
    let shapes = pick_rows(&BotShape::ALL, SHAPE_COLUMNS, 0., PICK_ROW_GAP / 2., |index, option, margin| {
        let pick = on_shape.clone();
        let face = bot_face(&drawing(option), tint, IconSize::Xl.side()).into_any_element();
        pick_button(format!("{id}-shape-{index}"), face, title(option), option == shape, margin)
            .on_click(move |_, window, cx| pick(option, window, cx))
            .into_any_element()
    });
    div().flex().flex_col().items_center().child(shapes).child(colors)
}

/// `options` in rows of `columns`, each button given its half of the gaps to its neighbours as its
/// margin, and the first row `before` above it and the last `after` under it.
fn pick_rows<T: Copy>(
    options: &[T],
    columns: usize,
    before: f32,
    after: f32,
    button: impl Fn(usize, T, Edges<f32>) -> AnyElement,
) -> Div {
    let lines = options.len().div_ceil(columns);
    let rows = options.chunks(columns).enumerate().map(|(line, row)| {
        let top = if line == 0 { before } else { PICK_GAP / 2. };
        let bottom = if line + 1 == lines { after } else { PICK_GAP / 2. };
        let buttons = row.iter().enumerate().map(|(index, &option)| {
            button(line * columns + index, option, Edges { top, bottom, ..sharing(PICK_GAP, index, row.len()) })
        });
        div().flex().items_center().children(buttons.collect::<Vec<_>>())
    });
    div().flex().flex_col().items_center().children(rows.collect::<Vec<_>>())
}

/// A field of a form: its title over it, and what it is for under it.
pub fn form_field(
    title: impl Into<SharedString>,
    caption: Option<SharedString>,
    field: impl IntoElement,
    cx: &App,
) -> Div {
    let c = colors(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().px(px(4.)).text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(field)
        .when_some(caption, |field, caption| {
            field.child(div().px(px(4.)).text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).child(caption))
        })
}

/// How far a chat's settings page's Save stands from the pane's right edge, past the window's
/// buttons where the app draws them at its end.
const PAGE_TRAILING: f32 = 14.;

/// The frame of a chat's settings, a page in place of the chat as New Bot is: what it sets in the
/// Settings page's column, scrolling and faded under the top bar, which holds the way back, the
/// page's title and Save.
#[derive(Default)]
pub struct PageFrame {
    /// How far the title starts from the pane's left edge: past the window's buttons when the
    /// sidebar is hidden.
    pub title_inset: f32,
    /// The room the window's own buttons take at the top bar's end.
    pub trailing_room: f32,
    moving: Rc<Cell<bool>>,
}

impl PageFrame {
    pub fn new() -> Self {
        Self { title_inset: crate::thread::BESIDE_SIDEBAR_INSET, ..Default::default() }
    }

    /// The page: Back, a line and `title` at the top bar's start, `save` at its end, and the
    /// `groups` under it.
    pub fn render(
        &self,
        id: &str,
        title: String,
        save: ActionButton,
        groups: Vec<AnyElement>,
        store: &Entity<Store>,
        cx: &App,
    ) -> Stateful<Div> {
        let c = colors(cx);
        let size = ControlSize::Regular;
        let store = store.clone();
        let back = ActionButton::new(SharedString::from(format!("{id}-back")), "Back")
            .symbol("arrow-left")
            .ghost()
            .help("Back to the chat (Esc)")
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.close_route();
                    cx.notify();
                })
            });
        let top_bar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(theme::TOP_BAR))
            .pl(px(self.title_inset))
            .pr(px(PAGE_TRAILING + self.trailing_room))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(size.padding()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .ml(px(size.symbol_outset() - size.padding()))
                            .mr(px(-size.padding()))
                            .child(back),
                    )
                    .child(div().flex_shrink_0().w(px(1.)).h(px(14.)).bg(c.border))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(size.text_size())
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    ),
            )
            .child(div().flex_shrink_0().child(save));
        div()
            .id(SharedString::from(id.to_string()))
            .occlude()
            .size_full()
            .relative()
            .bg(c.background)
            .text_color(c.foreground)
            .child(
                div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(
                    div().id(SharedString::from(format!("{id}-scroll"))).size_full().overflow_y_scroll().child(
                        layout::column(div().flex().flex_col().gap(px(layout::GROUP_GAP)).children(groups))
                            .pt(px(layout::PAGE_PADDING))
                            .pb(px(layout::END_ROOM)),
                    ),
                ),
            )
            .child(crate::settings::top_fade(c.background))
            .child(crate::ui::window_drag_strip(
                SharedString::from(format!("{id}-top-bar")),
                theme::TOP_BAR,
                &self.moving,
            ))
            .child(top_bar)
    }
}

/// Whether the key press is ⌘S, which saves a chat's settings.
pub fn is_save(event: &KeyDownEvent) -> bool {
    let (key, modifiers) = (&event.keystroke.key, &event.keystroke.modifiers);
    key == "s" && modifiers.secondary() && !modifiers.shift && !modifiers.alt
}

/// The answer order's word, "first" to "sixth".
fn ordinal(index: usize) -> String {
    const ORDINALS: [&str; 6] = ["first", "second", "third", "fourth", "fifth", "sixth"];
    ORDINALS.get(index).map_or_else(|| format!("#{}", index + 1), |word| word.to_string())
}

/// The bots a group chat's members are picked from, in the order the picked ones answer: the list's,
/// which a drag changes. A picked bot joins the end of those that answer, which lead the list.
pub struct MemberList {
    /// Every bot of the server, as the list shows them.
    order: Vec<String>,
    /// The bots last shown, in order.
    shown: Vec<String>,
    pub picked: Vec<String>,
    pub reorder: Reorder<String>,
}

impl MemberList {
    /// The picked members first, in the order they answer, then the other bots.
    pub fn new(picked: Vec<String>) -> Self {
        Self { order: picked.clone(), shown: Vec::new(), picked, reorder: Reorder::new(Axis::Vertical) }
    }

    /// The bots as the list shows them, which keeps a place for each bot that has none yet.
    fn shown<'a>(&mut self, bots: &[&'a BotView]) -> Vec<&'a BotView> {
        let missing: Vec<String> =
            bots.iter().map(|view| view.bot.id.clone()).filter(|id| !self.order.contains(id)).collect();
        self.order.extend(missing);
        let shown: Vec<&BotView> =
            self.order.iter().filter_map(|id| bots.iter().find(|view| view.bot.id == *id).copied()).collect();
        self.shown = shown.iter().map(|view| view.bot.id.clone()).collect();
        shown
    }

    /// The picked members in the list's order.
    pub fn members(&self) -> Vec<String> {
        self.order.iter().filter(|id| self.picked.contains(id)).cloned().collect()
    }

    /// Picks the bot, last of those that answer, or leaves it out, first of the rest.
    pub fn toggle(&mut self, bot_id: String) {
        let mut picked = self.members();
        match picked.iter().position(|member| *member == bot_id) {
            Some(index) => {
                picked.remove(index);
            }
            None => picked.push(bot_id.clone()),
        }
        let left_out = picked.len() < self.picked.len();
        let mut rest: Vec<String> =
            self.order.iter().filter(|id| !picked.contains(id) && **id != bot_id).cloned().collect();
        if left_out {
            rest.insert(0, bot_id);
        }
        self.order = picked.iter().cloned().chain(rest).collect();
        self.picked = picked;
    }

    /// Moves a bot to the place `to` of those shown.
    pub fn moved(&mut self, bot_id: String, to: usize) {
        let mut shown = self.shown.clone();
        let Some(from) = shown.iter().position(|id| *id == bot_id) else { return };
        let moved = shown.remove(from);
        shown.insert(to.min(shown.len()), moved);
        self.order.retain(|id| !shown.contains(id));
        self.order.splice(0..0, shown);
        self.picked = self.members();
    }
}

/// The bots of a server to pick a group chat's members from, kept by `V` in its `MemberList`,
/// each with the place it answers in once picked, held or pulled to another place.
pub fn member_picker<V: 'static>(
    id: &str,
    bots: &[&BotView],
    list: &mut MemberList,
    view: WeakEntity<V>,
    handlers: Handlers<V, String>,
    window: &mut Window,
    cx: &App,
) -> Div {
    let shown = list.shown(bots);
    let members = list.members();
    let picked = members.len();
    let row = |id: &str, bot: &BotView| -> Stateful<Div> {
        let order = members.iter().position(|member| *member == bot.bot.id).filter(|_| members.len() > 1);
        member_row(id, bot, list.picked.contains(&bot.bot.id), order, cx)
    };
    let lifted = list.reorder.lifted().and_then(|index| shown.get(index)).map(|bot| row(&format!("{id}-lifted"), bot));
    let layer = lifted.and_then(|copy| list.reorder.layer(copy, edges(0., 0., 0., 0.), window, cx));
    let follow = list.reorder.follow_pointer(view.clone(), handlers);
    let rows: Vec<AnyElement> = shown
        .iter()
        .enumerate()
        .map(|(index, bot)| {
            let (press, release, key) = (view.clone(), view.clone(), bot.bot.id.clone());
            let landings = if index < picked { 0..picked } else { index..index + 1 };
            let row = row(id, bot)
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    let _ = press.update(cx, |this, cx| {
                        (handlers.reorder)(this).press(
                            key.clone(),
                            index,
                            landings.clone(),
                            event.position,
                            handlers,
                            cx,
                        )
                    });
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    let _ = release.update(cx, |this, cx| Reorder::release(this, handlers, cx));
                });
            list.reorder.place(index, row)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .on_children_prepainted(list.reorder.measure())
        .children(rows)
        .children(follow)
        .children(layer)
}

/// A bot of the member picker: its mark, face, name and what it is for, the place it answers in, and
/// the grip it is dragged by.
fn member_row(id: &str, view: &BotView, picked: bool, order: Option<usize>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("{id}-{}", view.bot.id).into();
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_default()
        .child(highlight(group.clone(), Radius::MD, edges(0., 0., 0., 0.), false, cx))
        .child(div().relative().child(PickMark::new(
            ElementId::NamedChild(std::sync::Arc::new(ElementId::from(group.clone())), "mark".into()),
            picked,
            true,
        )))
        .child(div().relative().child(bot_face(&view.drawing, face_color(view.color, cx), IconSize::Xl.side())))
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
                        .truncate()
                        .child(view.bot.name.clone()),
                )
                .when(!view.bot.description.is_empty(), |text| {
                    text.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(view.bot.description.clone()),
                    )
                }),
        )
        .when_some(order, |row, order| {
            row.child(
                div()
                    .relative()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground)
                    .child(format!("Answers {}", ordinal(order))),
            )
        })
        .when(picked, |row| {
            row.child(
                div()
                    .relative()
                    .flex_none()
                    .cursor_grab()
                    .child(crate::ui::icons::symbol("grip-vertical", IconSize::Sm).text_color(c.muted_foreground)),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::MemberList;

    #[test]
    fn a_picked_bot_answers_last_and_one_left_out_leads_the_rest() {
        let mut list = MemberList::new(vec!["a".into()]);
        list.order.extend(["b", "c"].map(String::from));
        list.toggle("c".into());
        assert_eq!(list.members(), ["a", "c"]);
        assert_eq!(list.order, ["a", "c", "b"]);
        list.toggle("a".into());
        assert_eq!(list.members(), ["c"]);
        assert_eq!(list.order, ["c", "a", "b"]);
    }
}
