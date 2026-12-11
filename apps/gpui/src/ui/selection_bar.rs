//! What a selection of a reply can do, shown over it once the pointer lets it go: a popover's card
//! of buttons, each a symbol and words in the colour of text. `SelectionBarMac.swift`.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{ControlSize, Surface, colors};
use crate::ui::dropdown_list::LINE;
use crate::ui::{Highlight, edges, icons, popover_card};

const CONTROL: ControlSize = ControlSize::Regular;
/// The room around the buttons, alike on every side.
const INSET: f32 = 4.;
/// Concentric with its buttons' corners.
const RADIUS: f32 = CONTROL.radius() + INSET;
/// What is drawn between two buttons' lights. Their presses meet across it.
const GAP: f32 = 2.;

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// A button of the bar: its symbol, its words and what a press on it does.
#[derive(Clone)]
pub struct SelectionAction {
    symbol: &'static str,
    title: &'static str,
    run: Run,
}

impl SelectionAction {
    pub fn new(symbol: &'static str, title: &'static str, run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { symbol, title, run: Rc::new(run) }
    }

    /// The room between its symbol and its side, which stands a little nearer than its words do.
    fn leading() -> f32 {
        CONTROL.padding() - CONTROL.symbol_outset()
    }

    /// How far its light stands in from its sides, toward its neighbours, of `count`.
    fn light_inset(index: usize, count: usize) -> (f32, f32) {
        let leading = if index == 0 { 0. } else { GAP / 2. };
        let trailing = if index + 1 == count { 0. } else { GAP / 2. };
        (leading, trailing)
    }

    fn width(&self, index: usize, count: usize, window: &mut Window) -> f32 {
        let words = crate::ui::text_width(self.title, CONTROL.text_size(), FontWeight::NORMAL, window);
        let (leading, trailing) = Self::light_inset(index, count);
        leading + Self::leading() + CONTROL.symbol().side() + CONTROL.gap() + words + CONTROL.padding() + trailing
    }
}

/// The bar, its buttons side by side with `GAP` drawn between their lights, though their presses
/// meet. A button acts on the pointer's press, as the selection it acts on goes with that press.
#[derive(Clone, IntoElement)]
pub struct SelectionBar {
    id: ElementId,
    actions: Vec<SelectionAction>,
}

impl SelectionBar {
    pub fn new(id: impl Into<ElementId>, actions: Vec<SelectionAction>) -> Self {
        Self { id: id.into(), actions }
    }

    /// How large it is drawn.
    pub fn size(&self, window: &mut Window) -> Size<Pixels> {
        let count = self.actions.len();
        let buttons: f32 =
            self.actions.iter().enumerate().map(|(index, action)| action.width(index, count, window)).sum();
        size(px(buttons + 2. * INSET), px(CONTROL.height() + 2. * INSET))
    }
}

impl RenderOnce for SelectionBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let count = self.actions.len();
        // The card's line lies inside the room around the buttons.
        popover_card(div(), RADIUS, cx).id(self.id).occlude().flex().p(px(INSET - LINE)).children(
            self.actions.into_iter().enumerate().map(move |(index, action)| {
                let run = action.run.clone();
                let group = SharedString::from(format!("selection-bar-{index}"));
                let (leading, trailing) = SelectionAction::light_inset(index, count);
                div()
                    .id(index)
                    .group(group.clone())
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(CONTROL.height()))
                    .pl(px(leading + SelectionAction::leading()))
                    .pr(px(CONTROL.padding() + trailing))
                    .gap(px(CONTROL.gap()))
                    .text_color(c.foreground)
                    .text_size(CONTROL.text_size())
                    .font_weight(FontWeight::NORMAL)
                    .whitespace_nowrap()
                    .cursor_default()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        run(window, cx);
                    })
                    .child(
                        Highlight::new()
                            .radius(CONTROL.radius())
                            .inset(edges(0., leading, 0., trailing))
                            .surface(Surface::Popover)
                            .render(group, cx),
                    )
                    .child(div().relative().flex().child(icons::symbol(action.symbol, CONTROL.symbol())))
                    .child(div().relative().child(action.title))
            }),
        )
    }
}
