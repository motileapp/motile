//! What drops from a button the app draws, as the Mac's `dropdown` modifier has it: under the
//! button, or over it where it fits better there, lined up with its leading or its trailing edge
//! and kept inside the window. `ChoiceDropdown` is a button with a short list to pick one from, or
//! of things to do.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{Opacity, TextSize, colors};
use crate::transcript::column::column_around;
use crate::ui::dropdown_list as list;
use crate::ui::menu::Anchor;
use crate::ui::navigator::{NavItem, NavKey, NavMode, NavOutcome, Navigator};
use crate::ui::parts::TriggerBounds;
use crate::ui::{ActionButton, Variant, dropdown_card, icons};
use crate::window_frame::content_bounds;

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// The room between a dropdown and its button's light.
pub const GAP: f32 = 6.;
/// The least room a dropdown leaves between itself and the window's edges.
pub const MARGIN: f32 = 8.;
/// A choice dropdown's width; a longer detail gives up its middle.
const MIN_WIDTH: f32 = 200.;
const MAX_WIDTH: f32 = 320.;

/// A dropdown against the button whose light is `button`, over the window's content, which the
/// caller fills with it. It opens under the button, or over it when it doesn't fit under and has
/// more room there, lines up with the button's `trailing` edge or its leading one, and slides back
/// inside the window where it would leave it.
pub fn drop_from(button: Bounds<Pixels>, trailing: bool, window: &Window) -> Floating {
    Floating {
        button: Button::At(button),
        trailing,
        in_transcript: false,
        room: Room { area: content_bounds(window), gap: px(GAP), margin: px(MARGIN), flips: Flips::WhereItFitsBetter },
        children: Vec::new(),
    }
}

/// The most a dropdown from `button` can be tall, on whichever side of it has more room; one
/// taller scrolls.
pub fn room(button: Bounds<Pixels>, window: &Window) -> Pixels {
    let area = content_bounds(window);
    let below = area.bottom() - button.bottom();
    let above = button.top() - area.top();
    (below.max(above) - px(GAP + MARGIN)).max(px(0.))
}

/// What a card is kept inside, how far from its edges and from the button, and when it opens over
/// the button.
struct Room {
    area: Bounds<Pixels>,
    gap: Pixels,
    margin: Pixels,
    flips: Flips,
}

enum Flips {
    /// Where it doesn't fit under the button and has more room over it.
    WhereItFitsBetter,
    /// Where fewer than 220 are left under the button and more than 240 over it.
    WhereShort,
}

/// Which of the button's edges a card lines up with.
#[derive(Clone, Copy)]
enum Edge {
    Leading,
    Trailing,
    /// The leading one, or the trailing one where that keeps more of the card in the column, and slid
    /// into the column where it still leaves it but fits.
    Within(Bounds<Pixels>),
}

impl Edge {
    fn left(self, button: Bounds<Pixels>, width: Pixels) -> Pixels {
        let (leading, trailing) = (button.left(), button.right() - width);
        match self {
            Edge::Leading => leading,
            Edge::Trailing => trailing,
            Edge::Within(column) => {
                let inside = |left: Pixels| (left + width).min(column.right()) - left.max(column.left());
                let left = if inside(trailing) > inside(leading) + px(0.5) { trailing } else { leading };
                if width > column.size.width {
                    return left;
                }
                left.min(column.right() - width).max(column.left())
            }
        }
    }
}

/// Where a card of `card` size stands against `button`.
fn place(button: Bounds<Pixels>, card: Size<Pixels>, room: &Room, edge: Edge) -> Point<Pixels> {
    let Room { area, gap, margin, ref flips } = *room;
    let below = area.bottom() - margin - button.bottom() - gap;
    let above = button.top() - gap - area.top() - margin;
    let up = match flips {
        Flips::WhereItFitsBetter => card.height > below && above > below,
        Flips::WhereShort => below + margin < px(220.) && button.top() - area.top() > px(240.),
    };
    let y = if up { button.top() - gap - card.height } else { button.bottom() + gap };
    let x = edge.left(button, card.width).min(area.right() - margin - card.width).max(area.left() + margin);
    point(x, y.min(area.bottom() - margin - card.height).max(area.top() + margin))
}

/// Where the button is: known, or as last painted.
enum Button {
    At(Bounds<Pixels>),
    Tracked(TriggerBounds),
}

/// What `drop_from` makes: its card, placed once its size is known.
pub struct Floating {
    button: Button,
    trailing: bool,
    in_transcript: bool,
    room: Room,
    children: Vec<AnyElement>,
}

impl Floating {
    /// Motile's popover by its trigger, as `anchored_popover` places it.
    pub fn popover(trigger: TriggerBounds, window: &Window) -> Self {
        Self {
            button: Button::Tracked(trigger),
            trailing: false,
            in_transcript: false,
            room: Room { area: content_bounds(window), gap: px(8.), margin: px(12.), flips: Flips::WhereShort },
            children: Vec::new(),
        }
    }

    /// It opens from something in a transcript, and lines up with the edge of it that keeps more of
    /// the card inside the transcript's column.
    pub fn in_transcript(mut self) -> Self {
        self.in_transcript = true;
        self
    }

    fn edge(&self, button: Bounds<Pixels>, window: &Window, cx: &App) -> Edge {
        let column = self.in_transcript.then(|| column_around(button, window, cx)).flatten();
        match column {
            Some(column) => Edge::Within(column),
            None if self.trailing => Edge::Trailing,
            None => Edge::Leading,
        }
    }
}

impl ParentElement for Floating {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl IntoElement for Floating {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Floating {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<LayoutId>) {
        let children: Vec<_> = self.children.iter_mut().map(|child| child.request_layout(window, cx)).collect();
        let style = Style { position: Position::Absolute, display: Display::Flex, ..Style::default() };
        (window.request_layout(style, children.iter().copied(), cx), children)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        children: &mut Vec<LayoutId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(card) = children.iter().map(|id| window.layout_bounds(*id)).reduce(|all, one| all.union(&one)) else {
            return;
        };
        let button = match &self.button {
            Button::At(button) => *button,
            Button::Tracked(trigger) => trigger.read(cx).unwrap_or(bounds),
        };
        let at = place(button, card.size, &self.room, self.edge(button, window, cx));
        let offset = at - bounds.origin;
        window.with_element_offset(point(offset.x.round(), offset.y.round()), |window| {
            for child in &mut self.children {
                child.prepaint(window, cx);
            }
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<LayoutId>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

/// What a dropdown lies on: the window's content around it, as a menu owns the pointer. A press on
/// it only closes the dropdown, and what lies under it is not lit, scrolled or given the cursor.
pub fn backdrop(
    id: impl Into<ElementId>,
    close: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
) -> Stateful<Div> {
    let content = content_bounds(window).size;
    let close: Run = Rc::new(close);
    let right = close.clone();
    div()
        .id(id)
        .w(content.width)
        .h(content.height)
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            close(window, cx)
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            cx.stop_propagation();
            right(window, cx)
        })
}

/// A layer as big as the window's content, over everything but the menus.
pub fn over_content(layer: impl IntoElement, window: &Window) -> Deferred {
    deferred(anchored().position(crate::window_frame::content_origin(window)).child(layer)).with_priority(1)
}

/// The light of a button, `margin` inside the bounds that take its presses.
pub fn light(bounds: Bounds<Pixels>, margin: Edges<f32>) -> Bounds<Pixels> {
    Bounds::from_corners(
        point(bounds.left() + px(margin.left), bounds.top() + px(margin.top)),
        point(bounds.right() - px(margin.right), bounds.bottom() - px(margin.bottom)),
    )
}

/// The navigator's items of a dropdown's rows: their names, and whether each can be picked.
fn nav_items(labels: &[(SharedString, bool)]) -> Vec<NavItem<'_>> {
    labels.iter().map(|(label, enabled)| NavItem::new(label.as_ref()).enabled(*enabled)).collect()
}

/// One of what a `ChoiceDropdown` offers: its symbol or picture, its name, a line about it,
/// whether it is the one chosen, and whether it can be picked now.
pub struct DropdownChoice {
    title: SharedString,
    detail: Option<SharedString>,
    icon: Option<AnyElement>,
    chosen: bool,
    enabled: bool,
    choose: Run,
}

impl DropdownChoice {
    pub fn new(title: impl Into<SharedString>, chosen: bool, choose: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { title: title.into(), detail: None, icon: None, chosen, enabled: true, choose: Rc::new(choose) }
    }

    /// One of a list of things to do, which none is chosen of.
    pub fn action(title: impl Into<SharedString>, choose: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self::new(title, false, choose)
    }

    /// Whether it can be picked now; one that can't is dimmed, and the keys pass it by.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn symbol(mut self, symbol: &'static str) -> Self {
        self.icon = Some(icons::symbol(symbol, list::SYMBOL).into_any_element());
        self
    }

    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.icon = Some(picture.into_any_element());
        self
    }
}

/// A ghost button that drops a short list to pick one from, under a title or under each of a few
/// (`sections`), as the composer's strip offers its server and its workspace, or a symbol's button
/// that drops a list of things to do (`actions`), as the sidebar's "+" does. Picking one, Esc or a
/// press elsewhere closes it.
#[derive(IntoElement)]
pub struct ChoiceDropdown {
    id: ElementId,
    button: ActionButton,
    /// The titles, each over the choice at its index.
    titles: Vec<(usize, SharedString)>,
    /// Whether its rows keep room for the chosen one's check: not a list of things to do, whose
    /// button is lit instead while it is open.
    checks: bool,
    choices: Vec<DropdownChoice>,
    trailing: bool,
    /// It takes the width it is given, as a form's field does.
    fills: bool,
    shortcut: Option<&'static str>,
    on_close: Option<Run>,
}

/// Whether a `ChoiceDropdown` is open, where its button was drawn, and what has the keys while
/// it is.
struct Dropped {
    open: bool,
    anchor: Anchor,
    focus: FocusHandle,
    nav: Entity<Navigator>,
}

impl ChoiceDropdown {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        title: impl Into<SharedString>,
        choices: Vec<DropdownChoice>,
    ) -> Self {
        Self::sections(id, label, vec![(Some(title.into()), choices)])
    }

    /// The same with its choices in parts, each under its title if it has one, leaving out the
    /// parts with none.
    pub fn sections(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        sections: Vec<(Option<SharedString>, Vec<DropdownChoice>)>,
    ) -> Self {
        let id = id.into();
        let button = ActionButton::new(id.clone(), label).variant(Variant::Ghost).opens(true);
        let (mut titles, mut choices) = (Vec::new(), Vec::new());
        for (title, part) in sections.into_iter().filter(|(_, part)| !part.is_empty()) {
            if let Some(title) = title {
                titles.push((choices.len(), title));
            }
            choices.extend(part);
        }
        Self {
            id,
            button,
            titles,
            checks: true,
            choices,
            trailing: false,
            fills: false,
            shortcut: None,
            on_close: None,
        }
    }

    /// A button of the symbol alone that drops `actions`, each with its symbol, as the Mac app's
    /// `ActionDropdown`.
    pub fn actions(
        id: impl Into<ElementId>,
        symbol: &'static str,
        help: impl Into<SharedString>,
        actions: Vec<DropdownChoice>,
    ) -> Self {
        let id = id.into();
        let button = ActionButton::icon(id.clone(), symbol, help);
        Self {
            id,
            button,
            titles: Vec::new(),
            checks: false,
            choices: actions,
            trailing: false,
            fills: false,
            shortcut: None,
            on_close: None,
        }
    }

    /// Changes the button it drops from.
    pub fn button(mut self, change: impl FnOnce(ActionButton) -> ActionButton) -> Self {
        self.button = change(self.button);
        self
    }

    /// It lines up with its button's trailing edge.
    pub fn trailing(mut self) -> Self {
        self.trailing = true;
        self
    }

    /// It takes the width it is given, as a form's field does; give its button `fills` too.
    pub fn fills(mut self) -> Self {
        self.fills = true;
        self
    }

    /// Makes the button the one the command's keys press.
    pub fn shortcut(mut self, command: &'static str) -> Self {
        self.shortcut = Some(command);
        self
    }

    /// What runs once it closes, as giving the keys back to what had them.
    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }

    /// How wide its button is when nothing cuts its words short.
    pub fn natural_width(&self, window: &mut Window, cx: &App) -> f32 {
        self.button.natural_width(window, cx)
    }

    fn row(
        index: usize,
        choice: DropdownChoice,
        checks: bool,
        close: Run,
        nav: &Entity<Navigator>,
        cx: &App,
    ) -> Stateful<Div> {
        let c = colors(cx);
        let group = SharedString::from(format!("choice-{index}"));
        let (choose, enabled) = (choice.choose, choice.enabled);
        let row = list::row(("choice", index), group.clone(), list::CARD, cx);
        list::follow_pointer(row, nav, index)
            .when(choice.detail.is_some(), |row| row.py(px(list::DETAIL_PADDING)))
            .child(list::light(group, nav.read(cx).is_highlighted(index), list::CARD, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(list::GAP))
                    .children(
                        choice.icon.map(|icon| {
                            div().flex_shrink_0().h(px(list::TITLE_LINE)).flex().items_center().child(icon)
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .whitespace_nowrap()
                            .child(choice.title)
                            .children(choice.detail.map(|detail| {
                                crate::ui::middle_truncated(detail)
                                    .text_size(TextSize::Xs)
                                    .text_color(c.muted_foreground)
                            })),
                    ),
            )
            .when(checks, |row| row.child(list::check(choice.chosen).ml(px(4.))))
            .when(!enabled, |row| row.opacity(c.opacity(Opacity::Disabled)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                if enabled {
                    choose(window, cx);
                    close(window, cx);
                }
            })
    }
}

impl RenderOnce for ChoiceDropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "dropdown".into());
        let state = window.use_keyed_state(key, cx, |_, cx| Dropped {
            open: false,
            anchor: Anchor::default(),
            focus: cx.focus_handle(),
            nav: cx.new(|_| Navigator::default()),
        });
        let (open, anchor, focus, nav) = {
            let dropped = state.read(cx);
            (dropped.open, dropped.anchor.clone(), dropped.focus.clone(), dropped.nav.clone())
        };
        let labels: Rc<Vec<(SharedString, bool)>> =
            Rc::new(self.choices.iter().map(|choice| (choice.title.clone(), choice.enabled)).collect());
        let chosen = self.choices.iter().position(|choice| choice.chosen);
        let on_close = self.on_close.clone();
        let show = Rc::new({
            let state = state.clone();
            let (nav, labels) = (nav.clone(), labels.clone());
            move |shown: bool, window: &mut Window, cx: &mut App| {
                let focus = state.update(cx, |dropped, _| {
                    dropped.open = shown;
                    dropped.focus.clone()
                });
                if shown {
                    crate::ui::overlay_opened(cx);
                    window.focus(&focus, cx);
                    nav.update(cx, |nav, _| nav.open(&nav_items(&labels), chosen, false));
                } else if let Some(on_close) = &on_close {
                    on_close(window, cx);
                }
                window.refresh();
            }
        });
        let margin = self.button.margin_edges();
        let button = self.button.open(open).when(!self.checks, |button| button.selected(open)).on_click({
            let show = show.clone();
            move |_, window, cx| show(true, window, cx)
        });
        let pressed = {
            let show = show.clone();
            move |window: &mut Window, cx: &mut App| show(!open, window, cx)
        };
        let dropdown = open.then(|| {
            let close: Run = {
                let show = show.clone();
                Rc::new(move |window, cx| show(false, window, cx))
            };
            let chooses: Vec<Run> = self.choices.iter().map(|choice| choice.choose.clone()).collect();
            let checks = self.checks;
            let mut titles = self.titles.into_iter().peekable();
            let mut rows = Vec::new();
            for (index, choice) in self.choices.into_iter().enumerate() {
                if let Some((_, title)) = titles.next_if(|(at, _)| *at == index) {
                    rows.push(list::title(title, None, list::CARD, cx).into_any_element());
                }
                rows.push(Self::row(index, choice, checks, close.clone(), &nav, cx).into_any_element());
            }
            let card = list::padded(dropdown_card(div(), cx), list::EDGES, list::CARD)
                .id("choice-dropdown")
                .min_w(px(MIN_WIDTH))
                .max_w(px(MAX_WIDTH))
                .flex()
                .flex_col()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows);
            let keys = {
                let close = close.clone();
                move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    let Some(key) = NavKey::from_keystroke(&event.keystroke) else { return };
                    cx.stop_propagation();
                    match nav.update(cx, |nav, _| nav.key(&key, &nav_items(&labels), NavMode::Menu)) {
                        NavOutcome::Activate(index) => {
                            chooses[index](window, cx);
                            close(window, cx)
                        }
                        NavOutcome::Close => close(window, cx),
                        _ => window.refresh(),
                    }
                }
            };
            let layer = backdrop("choice-dropdown-layer", move |window, cx| close(window, cx), window)
                .track_focus(&focus)
                .on_key_down(keys)
                .child(drop_from(light(anchor.bounds(), margin), self.trailing, window).child(card));
            over_content(layer, window)
        });
        div()
            .relative()
            .flex_shrink_0()
            .when(self.fills, |div| div.w_full().min_w_0())
            .child(anchor.track())
            .children(self.shortcut.map(|command| crate::keyboard::target_pressing(command, pressed)))
            .child(button)
            .children(dropdown)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, Pixels, point, px, size};

    use super::{Edge, Flips, GAP, MARGIN, Room, place};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    const WINDOW: (f32, f32) = (1000., 800.);

    fn stands(button: Bounds<Pixels>, card: (f32, f32), edge: Edge) -> (f32, f32) {
        let area = rect(0., 0., WINDOW.0, WINDOW.1);
        let room = Room { area, gap: px(GAP), margin: px(MARGIN), flips: Flips::WhereItFitsBetter };
        let at = place(button, size(px(card.0), px(card.1)), &room, edge);
        (f32::from(at.x), f32::from(at.y))
    }

    fn placed(button: Bounds<Pixels>, card: (f32, f32), trailing: bool) -> (f32, f32) {
        stands(button, card, if trailing { Edge::Trailing } else { Edge::Leading })
    }

    #[test]
    fn lines_up_with_the_edge_that_keeps_more_of_it_in_the_column() {
        let left = |chip: f32, width: f32| {
            stands(rect(chip, 100., 50., 20.), (width, 200.), Edge::Within(rect(100., 0., 700., 800.))).0
        };
        assert_eq!((left(100., 300.), left(500., 300.)), (100., 500.));
        assert_eq!(left(740., 300.), 490.);
        assert_eq!((left(300., 600.), left(550., 600.)), (200., 100.));
        assert_eq!((left(110., 720.), left(740., 720.)), (110., 70.));
    }

    #[test]
    fn hangs_under_its_button_by_its_leading_edge() {
        assert_eq!(placed(rect(100., 100., 40., 40.), (300., 200.), false), (100., 140. + GAP));
    }

    #[test]
    fn lines_up_with_the_trailing_edge() {
        assert_eq!(placed(rect(500., 100., 40., 40.), (300., 200.), true), (240., 140. + GAP));
    }

    #[test]
    fn slides_back_inside_the_window_at_either_side() {
        assert_eq!(placed(rect(900., 100., 40., 40.), (300., 200.), false).0, 692.);
        assert_eq!(placed(rect(20., 100., 40., 40.), (300., 200.), true).0, 8.);
    }

    #[test]
    fn opens_over_its_button_only_when_it_does_not_fit_under_it() {
        assert_eq!(placed(rect(100., 650., 40., 40.), (300., 90.), false).1, 690. + GAP);
        assert_eq!(placed(rect(100., 650., 40., 40.), (300., 200.), false).1, 450. - GAP);
    }
}
