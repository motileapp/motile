//! The view a canvas component embeds: its scene with its legend, the hit under the pointer lit
//! and its tooltip over it.

use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::openui::canvas::{Region, Tip};

use super::hit::hit;
use super::legend::{Arrangement, arrange, paint_legend};
use super::paint::{Palette, Prepared, paint_scene};
use crate::theme::{Radius, Surface, TextSize, UI_FONT, colors};
use crate::transcript::rows::font;
use crate::ui::{popover_card, tabular_numbers};

const TIP_PADDING_X: f32 = 10.;
const TIP_PADDING_Y: f32 = 8.;
const TIP_MIN_WIDTH: f32 = 72.;
const TIP_ROW_GAP: f32 = 3.;
const TIP_DOT: f32 = 8.;
const TIP_DOT_GAP: f32 = 6.;
const TIP_VALUE_GAP: f32 = 8.;
const TIP_TEXT: TextSize = TextSize::Xs;
const TIP_LINE: f32 = 18.;

/// A scene as a component shows it, `width` wide (the column's, for a chart): with its legend,
/// lighting the hit under the pointer and showing its tooltip. It lies on `surface` (the
/// transcript's background unless set) beside text in `current` (`foreground` unless set), and
/// is as large as `arrange` says.
#[derive(IntoElement)]
pub struct SceneView {
    id: ElementId,
    prepared: Arc<Prepared>,
    width: f32,
    surface: Surface,
    current: Option<Hsla>,
}

impl SceneView {
    pub fn new(id: impl Into<ElementId>, prepared: Arc<Prepared>, width: f32) -> Self {
        Self { id: id.into(), prepared, width, surface: Surface::Background, current: None }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn current(mut self, current: Hsla) -> Self {
        self.current = Some(current);
        self
    }
}

/// The hit the pointer lights, and where the scene was painted last, to find the hit under it.
#[derive(Default)]
struct Pointer {
    lit: Option<usize>,
    origin: Point<Pixels>,
    /// The part of the view a scroll around it showed when it was painted last, sideways.
    shown: Option<(f32, f32)>,
}

/// The legend laid out for one scene at one width, kept until either changes.
#[derive(Default)]
struct Arranged {
    key: Option<(usize, u32)>,
    arrangement: Arc<Arrangement>,
}

impl RenderOnce for SceneView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let child = |name: &'static str| ElementId::NamedChild(Arc::new(self.id.clone()), name.into());
        let arrangement = arranged(child("legend"), &self.prepared, self.width, window, cx);
        let pointer = window.use_keyed_state(child("pointer"), cx, |_, _| Pointer::default());
        let lit = pointer.read(cx).lit.filter(|index| *index < self.prepared.scene.hits.len());
        let c = colors(cx);
        let palette = Palette::new(c, self.surface).current(self.current.unwrap_or(c.foreground));
        let scene_at = point(px(arrangement.scene_x), px(arrangement.scene_y));
        let tip = lit.map(|index| {
            let hit = &self.prepared.scene.hits[index];
            let middle = match hit.region {
                Region::Rect { x, width, .. } => Some(x + width / 2.),
                _ => None,
            };
            (hit.tip.clone(), middle)
        });
        let shown = pointer.read(cx).shown;
        let painted = {
            let (prepared, arrangement, pointer) = (self.prepared.clone(), arrangement.clone(), pointer.clone());
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let origin = bounds.origin + scene_at;
                    let mask = window.content_mask().bounds;
                    let left = f32::from(mask.left() - bounds.left()).max(0.);
                    let right = f32::from(mask.right() - bounds.left()).min(f32::from(bounds.size.width));
                    pointer.update(cx, |pointer, cx| {
                        pointer.origin = origin;
                        let shown = (right > left).then_some((left, right));
                        if pointer.lit.is_some() && pointer.shown.is_some_and(|was| Some(was) != shown) {
                            pointer.lit = None;
                            cx.notify();
                        }
                        pointer.shown = shown;
                    });
                    paint_legend(&arrangement, bounds.origin, &palette, window, cx);
                    paint_scene(&prepared, origin, &palette, lit, 0., window, cx);
                },
            )
            .absolute()
            .size_full()
        };
        let moved = {
            let (prepared, pointer) = (self.prepared.clone(), pointer.clone());
            move |event: &MouseMoveEvent, _: &mut Window, cx: &mut App| {
                let at = event.position - pointer.read(cx).origin;
                let under = hit(&prepared.scene, f32::from(at.x), f32::from(at.y));
                light(&pointer, under, cx);
            }
        };
        let left = move |hovered: &bool, _: &mut Window, cx: &mut App| {
            if !*hovered {
                light(&pointer, None, cx);
            }
        };
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .w(px(arrangement.width))
            .h(px(arrangement.height))
            .when_some(self.prepared.scene.label.clone(), |view, label| view.role(Role::Image).aria_label(label))
            .child(painted)
            .on_mouse_move(moved)
            .on_hover(left)
            .when_some(tip, |view, (tip, middle)| {
                let bounds = size(arrangement.width, arrangement.height);
                let place = Place { scene_at, bounds, shown: shown.unwrap_or((0., arrangement.width)), middle };
                view.child(deferred(tooltip(&tip, place, &palette, cx)).with_priority(1))
            })
    }
}

fn light(pointer: &Entity<Pointer>, lit: Option<usize>, cx: &mut App) {
    pointer.update(cx, |pointer, cx| {
        if pointer.lit != lit {
            pointer.lit = lit;
            cx.notify();
        }
    });
}

fn arranged(
    id: ElementId,
    prepared: &Arc<Prepared>,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> Arc<Arrangement> {
    let key = (Arc::as_ptr(prepared) as usize, width.to_bits());
    let state = window.use_keyed_state(id, cx, |_, _| Arranged::default());
    if state.read(cx).key != Some(key) {
        let arrangement = Arc::new(arrange(&prepared.scene, width, cx.text_system()));
        state.update(cx, |arranged, _| *arranged = Arranged { key: Some(key), arrangement });
    }
    state.read(cx).arrangement.clone()
}

/// Where a tooltip goes: where the scene lies in the view, the view's size, the part of it shown
/// sideways, and the middle of a rectangle's hit, which it turns about to the other side.
struct Place {
    scene_at: Point<Pixels>,
    bounds: Size<f32>,
    shown: (f32, f32),
    middle: Option<f32>,
}

/// The tooltip beside what it tells of, its near edge at the tip's x and its top at its y, in the
/// scene's points from where the scene lies in the view, kept inside the view's `bounds` and the
/// part shown, on the hit's other side where only that has room. It takes no input, so the
/// pointer still moves over the scene under it.
fn tooltip(tip: &Tip, place: Place, palette: &Palette, cx: &App) -> Div {
    let Place { scene_at, bounds, shown, middle } = place;
    let c = palette.colors;
    let title = div().font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child(tip.title.clone());
    let rows = tip.rows.iter().map(|row| {
        div()
            .flex()
            .items_center()
            .when_some(row.color.as_ref(), |line, color| {
                let dot = div().flex_none().size(px(TIP_DOT)).rounded_full().bg(palette.resolve(color, 1.));
                line.child(dot.mr(px(TIP_DOT_GAP)))
            })
            .when(!row.name.is_empty(), |line| {
                line.child(div().flex_1().pr(px(TIP_VALUE_GAP)).text_color(c.muted_foreground).child(row.name.clone()))
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .font_features(tabular_numbers())
                    .text_color(c.foreground)
                    .child(row.value.clone()),
            )
    });
    let card = popover_card(div(), Radius::LG, cx)
        .flex()
        .flex_col()
        .gap(px(TIP_ROW_GAP))
        .min_w(px(TIP_MIN_WIDTH))
        .px(px(TIP_PADDING_X))
        .py(px(TIP_PADDING_Y))
        .font_family(UI_FONT)
        .text_size(TIP_TEXT)
        .line_height(px(TIP_LINE))
        .whitespace_nowrap()
        .child(title)
        .children(rows);
    let tip_size = tip_size(tip, cx);
    let left = f32::from(scene_at.x) + if tip.left { tip.x - tip_size.width } else { tip.x };
    let fits = |left: f32| left >= shown.0 && left + tip_size.width <= shown.1;
    let flipped = middle.map(|middle| 2. * (f32::from(scene_at.x) + middle) - left - tip_size.width);
    let left = match flipped {
        Some(flipped) if !fits(left) && fits(flipped) => flipped,
        _ => left,
    };
    let top = f32::from(scene_at.y) + tip.y;
    let left = left.min(shown.1 - tip_size.width).max(shown.0);
    let top = top.min(bounds.height - tip_size.height).max(0.);
    card.absolute().left(px(left)).top(px(top))
}

/// How large the tooltip is: its widest line with its padding, at least `TIP_MIN_WIDTH`, and its
/// lines with their gaps.
fn tip_size(tip: &Tip, cx: &App) -> Size<f32> {
    let text = cx.text_system();
    let width = |line: &str, weight: FontWeight, tabular: bool| {
        let font = Font {
            features: if tabular { tabular_numbers() } else { FontFeatures::default() },
            ..font(UI_FONT, weight, false)
        };
        let id = text.resolve_font(&font);
        line.chars()
            .filter_map(|c| text.advance(id, TIP_TEXT.into(), c).ok())
            .map(|size| f32::from(size.width))
            .sum::<f32>()
    };
    let rows = tip.rows.iter().map(|row| {
        let dot = if row.color.is_some() { TIP_DOT + TIP_DOT_GAP } else { 0. };
        let name = if row.name.is_empty() { 0. } else { width(&row.name, FontWeight::NORMAL, false) + TIP_VALUE_GAP };
        dot + name + width(&row.value, FontWeight::MEDIUM, true)
    });
    let widest = rows.fold(width(&tip.title, FontWeight::SEMIBOLD, false), f32::max);
    let lines = 1 + tip.rows.len();
    let height = lines as f32 * TIP_LINE + (lines - 1) as f32 * TIP_ROW_GAP + 2. * TIP_PADDING_Y;
    size((widest + 2. * TIP_PADDING_X).ceil().max(TIP_MIN_WIDTH), height)
}
