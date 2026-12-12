//! Bots and group chats: the New Bot page and what their settings show.

mod group_settings;
pub mod new_bot;
mod routine;
mod settings;
pub mod sheets;
pub mod welcome;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::BotView;
use motile_core::bots::face::drawing;
use motile_protocol::wire::{BotColor, BotShape};

use crate::theme::{IconSize, Radius, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::reorder::{Handlers, Reorder};
use crate::ui::swatch::Swatch;
use crate::ui::{ActionButton, PickMark, Switch, beside, edges, highlight};

/// The room between a modal's fields.
const FIELD_GAP: f32 = 18.;

type Pick<T> = std::rc::Rc<dyn Fn(T, &mut Window, &mut App)>;

/// What a colour or a shape is called where it is picked.
pub fn title<T: std::fmt::Debug>(choice: T) -> String {
    format!("{choice:?}")
}

/// A row of colours and a row of shapes, the chosen one of each marked.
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
    let colors = BotColor::ALL.into_iter().enumerate().map(|(index, option)| {
        let pick = on_color.clone();
        Swatch::new(SharedString::from(format!("{id}-color-{index}")), face_color(option.token(), cx), title(option))
            .selected(option == color)
            .on_click(move |_, window, cx| pick(option, window, cx))
    });
    let shapes = BotShape::ALL.into_iter().enumerate().map(|(index, option)| {
        let pick = on_shape.clone();
        ActionButton::new(SharedString::from(format!("{id}-shape-{index}")), "")
            .picture(bot_face(&drawing(option), tint, IconSize::Xl.side()))
            .help(title(option))
            .ghost()
            .large()
            .selected(option == shape)
            .margin(beside(2., 2.))
            .on_click(move |_, window, cx| pick(option, window, cx))
    });
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(div().flex().items_center().gap(px(4.)).children(colors))
        .child(div().flex().items_center().children(shapes))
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

/// A setting that is on or off: its title and what it does, and the switch at the end.
pub fn switch_row(
    id: &str,
    title: &str,
    caption: &str,
    on: bool,
    change: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    div()
        .px(px(4.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(title.to_string()))
                .child(
                    div()
                        .text_size(TextSize::Xs)
                        .text_color(colors(cx).muted_stronger_foreground)
                        .child(caption.to_string()),
                ),
        )
        .child(Switch::new(SharedString::from(id.to_string()), on).on_change(change))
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
