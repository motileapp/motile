//! Media and data: SearchImage and Image, Icon, Table, YouTube (in `web`) and Map (in `map`).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::openui::host::UiEvent;
use motile_core::render::openui::tree::{
    Fit, PhotoState, Photos, Radius, TableCell, TableColumn, TextStyle, UiKind, UiNode,
};

use super::style::{self, BODY, CAPTION, Look, SMALL, Type};
use super::text::{link_arrow, rich};
use super::{UiCx, framed, node};
use crate::media::pictures::{Picture, Pictures};
use crate::theme::{Layer, colors};
use crate::transcript::kit::{ShimmerBox, Sideways};

const FADE_IN: Duration = Duration::from_millis(300);
const MISSING_SYMBOL: f32 = 26.;
/// How far outside the window an image counts as near it, as the transcript keeps its rows.
const NEARBY: f32 = 400.;

pub fn media(node: &UiNode, cx: &UiCx, window: &mut Window, app: &mut App) -> Stateful<Div> {
    let element = div().id(cx.id(&node.id, "node"));
    match &node.kind {
        UiKind::SearchImage { aspect_ratio, radius, fit, photos, .. } => {
            image(element, &node.id, None, *aspect_ratio, radius, *fit, photos, cx, window, app)
        }
        UiKind::Image { src, aspect_ratio, radius, fit, photos, .. } => {
            image(element, &node.id, src.as_deref(), *aspect_ratio, radius, *fit, photos, cx, window, app)
        }
        UiKind::Icon { icon, size, color } => {
            let color = style::color(color, cx, app);
            element.size(px(*size)).flex_none().when_some(icon.as_ref(), |element, icon| {
                element.child(svg().path(crate::ui::icons::path(&icon.name)).size(px(*size)).text_color(color))
            })
        }
        UiKind::Table { columns, rows, .. } => table(element, &node.id, columns, rows, cx, window, app),
        UiKind::YouTube { url: Some(url), title, radius } => {
            super::web::youtube(element, &node.id, url, title, style::radius(radius), cx, window, app)
        }
        UiKind::Map { .. } => super::map::map(element, node, cx, window, app),
        _ => element,
    }
}

/// When a picture first showed in this box, to fade it in.
struct Shown {
    since: Option<Instant>,
    /// The picture was already there when the box first drew, so it doesn't fade in.
    at_once: Option<bool>,
}

#[allow(clippy::too_many_arguments)]
fn image(
    element: Stateful<Div>,
    id: &str,
    src: Option<&str>,
    aspect_ratio: f32,
    radius: &Radius,
    fit: Fit,
    photos: &Photos,
    cx: &UiCx,
    window: &mut Window,
    app: &mut App,
) -> Stateful<Div> {
    let c = colors(app);
    let width = cx.width.max(1.);
    let max_pixels = (width.max(width / aspect_ratio) * window.scale_factor()).ceil() as u32;
    let near = window.use_keyed_state(cx.id(id, "near"), app, |_, _| false);
    let is_near = *near.read(app);
    if is_near && photos.state == PhotoState::Waiting {
        tell_once(id, "in-view", UiEvent::InView, cx, window, app);
    }
    let picture = match (photos.state, src) {
        (PhotoState::Idle, Some(src)) => web_picture(id, src, max_pixels, is_near, cx, window, app),
        (PhotoState::Found, _) => photo(&photos.media, max_pixels, is_near, cx, app),
        (PhotoState::Waiting, _) => Picture::Loading,
        _ => Picture::Failed(crate::media::pictures::Failure::Decode),
    };
    let shown = window.use_keyed_state(cx.id(id, "shown"), app, |_, _| Shown { since: None, at_once: None });
    let ready = matches!(picture, Picture::Ready(_));
    if shown.read(app).at_once.is_none() {
        shown.update(app, |shown, _| shown.at_once = Some(ready));
    }
    if ready && shown.read(app).since.is_none() {
        shown.update(app, |shown, _| shown.since = Some(Instant::now()));
    }
    let opacity = match (shown.read(app).at_once, shown.read(app).since) {
        (Some(false), Some(since)) if !crate::media::native::reduces_motion() => {
            let progress = since.elapsed().as_secs_f32() / FADE_IN.as_secs_f32();
            if progress < 1. {
                window.request_animation_frame();
            }
            ease(progress.min(1.))
        }
        _ => 1.,
    };
    let radius = style::radius(radius);
    let fit = match fit {
        Fit::Cover => ObjectFit::Cover,
        Fit::Contain => ObjectFit::Contain,
    };
    let content = match picture {
        Picture::Ready(shown) => img(ImageSource::Render(shown.image))
            .size_full()
            .rounded(px(radius))
            .object_fit(fit)
            .opacity(opacity)
            .into_any_element(),
        Picture::Loading => {
            ShimmerBox::new(cx.id(id, "shimmer"), c.wash(c.foreground, false)).radius(radius).into_any_element()
        }
        Picture::Failed(_) => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(crate::ui::icons::path("image"))
                    .size(px(MISSING_SYMBOL))
                    .text_color(c.muted_stronger_foreground),
            )
            .into_any_element(),
    };
    element
        .relative()
        .w_full()
        .h(px(width / aspect_ratio.max(0.01)))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(cx.surface.layer(Layer::Box, c))
        .child(content)
        .when(!is_near, |element| element.child(watch_viewport(near)))
}

/// Marks the image near once its bounds come within `NEARBY` of the window.
fn watch_viewport(near: Entity<bool>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let height = f32::from(window.viewport_size().height);
            let (top, bottom) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
            if bottom <= -NEARBY || top >= height + NEARBY {
                return;
            }
            cx.defer(move |cx| {
                near.update(cx, |near, cx| {
                    *near = true;
                    cx.notify();
                })
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Sends the node's `event` to core the first time it is asked to, while the node stays drawn.
fn tell_once(id: &str, part: &str, event: UiEvent, cx: &UiCx, window: &mut Window, app: &mut App) {
    let told = window.use_keyed_state(cx.id(id, part), app, |_, _| false);
    if *told.read(app) {
        return;
    }
    told.update(app, |told, _| *told = true);
    let (sender, node_id) = (cx.clone(), id.to_string());
    app.defer(move |app| sender.send(&node_id, event, app));
}

fn ease(progress: f32) -> f32 {
    progress * progress * (3. - 2. * progress)
}

/// The best photo core found that can be shown: the next when one fails. Only an image `near` the
/// window loads one.
fn photo(media: &[String], max_pixels: u32, near: bool, cx: &UiCx, app: &mut App) -> Picture {
    let Some(store) = cx.store.clone() else { return Picture::Loading };
    let mut last = Picture::Failed(crate::media::pictures::Failure::Decode);
    for media in media {
        let key = format!("ui:{media}:{max_pixels}");
        let picture = match near {
            true => Pictures::load(&store, &key, media, max_pixels, app),
            false => Pictures::known(&key, app).unwrap_or(Picture::Loading),
        };
        match picture {
            Picture::Failed(failure) => last = Picture::Failed(failure),
            picture => return picture,
        }
    }
    last
}

/// A picture at a web address, fetched once into the temporary folder; when it can't be had, core
/// is told so and looks for photos instead. Only an image `near` the window fetches one.
fn web_picture(
    id: &str,
    src: &str,
    max_pixels: u32,
    near: bool,
    cx: &UiCx,
    window: &mut Window,
    app: &mut App,
) -> Picture {
    let mut hasher = DefaultHasher::new();
    src.hash(&mut hasher);
    let name = format!("{:016x}", hasher.finish());
    let key = format!("web:{name}:{max_pixels}");
    let file = std::env::temp_dir().join("motile-web-images").join(&name);
    let picture = match near {
        true => Pictures::load_web(&key, src, &file, max_pixels, app),
        false => Pictures::known(&key, app).unwrap_or(Picture::Loading),
    };
    let Picture::Failed(_) = picture else { return picture };
    tell_once(id, "fallback", UiEvent::Fallback, cx, window, app);
    Picture::Loading
}

/// A table's padding: its header's and its cells' ends, and the sides of its columns, which are
/// left off before the first and after the last so that the table lines up with the text around it.
struct Padding {
    header: f32,
    cell: f32,
    side: f32,
    count: usize,
}

impl Padding {
    fn of(narrow: bool, count: usize) -> Self {
        let (cell, side) = if narrow { (6., 10.) } else { (7., 12.) };
        Self { header: 8., cell, side, count }
    }

    fn lead(&self, column: usize) -> f32 {
        if column == 0 { 0. } else { self.side }
    }

    fn trail(&self, column: usize) -> f32 {
        if column + 1 == self.count { 0. } else { self.side }
    }

    fn sides(&self, column: usize) -> f32 {
        self.lead(column) + self.trail(column)
    }
}

/// The table's column widths, as the automatic table layout shares `width` out: each column at
/// least its widest word and at most its widest cell on one line, with their padding. When even the
/// least don't fit, the table scrolls and each column gets its widest cell up to its `caps`.
fn column_widths(least: &[f32], most: &[f32], width: f32, caps: &[f32]) -> Vec<f32> {
    let (sum_least, sum_most) = (least.iter().sum::<f32>(), most.iter().sum::<f32>());
    if sum_most <= width && sum_most > 0. {
        return most.iter().map(|most| most + (width - sum_most) * most / sum_most).collect();
    }
    if sum_least <= width {
        let count = least.len() as f32;
        let spread: f32 = least.iter().zip(most).map(|(least, most)| most - least).sum();
        return least
            .iter()
            .zip(most)
            .map(|(least, most)| match spread > 0. {
                true => least + (width - sum_least) * (most - least) / spread,
                false => least + (width - sum_least) / count,
            })
            .collect();
    }
    least.iter().zip(most).zip(caps).map(|((least, most), cap)| most.min(*cap).max(*least)).collect()
}

fn table(
    element: Stateful<Div>,
    id: &str,
    columns: &[TableColumn],
    rows: &[Vec<TableCell>],
    cx: &UiCx,
    window: &mut Window,
    app: &mut App,
) -> Stateful<Div> {
    let c = colors(app);
    let padding = Padding::of(cx.narrow(), columns.len());
    let header_type = CAPTION;
    let cell_type = |numeric: bool| Type { digits: numeric, ..SMALL };
    let mut least = Vec::with_capacity(columns.len());
    let mut most = Vec::with_capacity(columns.len());
    for (index, column) in columns.iter().enumerate() {
        let sides = padding.sides(index);
        // A header is one line: all of it is as unbreakable as a word.
        let header = header_type.width(&column.title, window) + sides;
        let (mut low, mut high) = (header, header);
        for row in rows {
            let (word, line) = match row.get(index) {
                Some(TableCell::Text { text }) => {
                    let ty = cell_type(column.numeric);
                    let line = ty.width(&text.text, window);
                    let word = if column.numeric { line } else { widest_word(&text.text, ty, window) };
                    (word, line)
                }
                Some(TableCell::Node { node }) => match node_width(node, window) {
                    Some(width) => (node_least(node, window).unwrap_or(width), width),
                    None => (UNKNOWN_CELL.0, UNKNOWN_CELL.1),
                },
                None => (0., 0.),
            };
            low = low.max(word + sides);
            high = high.max(line + sides);
        }
        least.push(low.ceil());
        most.push(high.max(low).ceil());
    }
    let caps: Vec<f32> = (0..columns.len()).map(|index| SCROLLING_COLUMN + padding.sides(index)).collect();
    let widths = column_widths(&least, &most, cx.width, &caps);
    let total: f32 = widths.iter().sum();
    let border = cx.surface.border(c);
    // The lines lie inside the rows, as they do on the Mac, taking no room.
    let line = |last: bool| {
        div()
            .relative()
            .flex()
            .flex_row()
            .items_stretch()
            .when(!last, |row| row.child(div().absolute().bottom_0().left_0().right_0().h(px(1.)).bg(border)))
    };
    let header =
        line(rows.is_empty()).children(columns.iter().zip(&widths).enumerate().map(|(index, (column, width))| {
            header_type
                .text_box()
                .w(px(*width))
                .flex_none()
                .py(px(padding.header))
                .pl(px(padding.lead(index)))
                .pr(px(padding.trail(index)))
                .text_color(c.muted_foreground)
                .whitespace_nowrap()
                .overflow_hidden()
                .when(column.numeric, |cell| cell.text_right())
                .child(column.title.clone())
        }));
    let count = rows.len();
    let body: Vec<Div> = rows
        .iter()
        .enumerate()
        .map(|(row_index, row)| {
            line(row_index + 1 == count).children(columns.iter().zip(&widths).enumerate().map(
                |(index, (column, width))| {
                    let cell = div()
                        .w(px(*width))
                        .flex_none()
                        .py(px(padding.cell))
                        .pl(px(padding.lead(index)))
                        .pr(px(padding.trail(index)))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .when(column.numeric, |cell| cell.items_end().text_right());
                    match row.get(index) {
                        Some(TableCell::Text { text }) => {
                            let look = Look::new(cell_type(column.numeric), c.foreground);
                            let words = rich(cx.id(id, &format!("cell-{row_index}-{index}")), text, look, cx, app);
                            cell.child(words.when(column.numeric, |words| words.whitespace_nowrap()))
                        }
                        Some(TableCell::Node { node: child }) => {
                            let inner_cx = cx.within(width - padding.sides(index));
                            let laid = node(child, &inner_cx, window, app)
                                .max_w_full()
                                .when(!column.numeric && super::layout::keeps_width(&child.kind), |laid| {
                                    laid.self_start()
                                });
                            cell.child(framed(&child.id, laid))
                        }
                        None => cell,
                    }
                },
            ))
        })
        .collect();
    let grid = div().w(px(total)).flex().flex_col().child(header).children(body);
    let ground = cx.ground.unwrap_or_else(|| cx.surface.color(c));
    element.w_full().child(Sideways::new(cx.id(id, "scroll"), grid).fades(ground))
}

fn widest_word(text: &str, ty: Type, window: &Window) -> f32 {
    text.split_whitespace().map(|word| ty.width(word, window)).fold(0., f32::max)
}

/// A cell's component that has no width of its own counts this wide at least and at most.
const UNKNOWN_CELL: (f32, f32) = (120., 240.);
/// How wide a column of a table that scrolls may be, past which its cells wrap, as a reply's table's.
const SCROLLING_COLUMN: f32 = 240.;

/// How wide a component in a cell is on one line: a text with its inline parts, a badge, an icon.
fn node_width(node: &UiNode, window: &Window) -> Option<f32> {
    let words = |text: &str, style: TextStyle| style::type_of(style).width(&text.replace('\u{fffc}', ""), window);
    match &node.kind {
        UiKind::Badge { text, tone, icon } => {
            Some(super::text::badge_width(text, tone.is_some(), icon.is_some(), window))
        }
        UiKind::Icon { size, .. } => Some(*size),
        UiKind::Text { text, inlines, style, .. } => {
            let parts: f32 =
                inlines.iter().filter_map(|inline| node_width(inline, window)).map(|width| width + 2.).sum();
            Some(words(&text.text, *style) + parts)
        }
        UiKind::Title { text, style, .. } | UiKind::Caption { text, style, .. } => Some(words(&text.text, *style)),
        UiKind::Label { text, .. } => Some(style::LABEL.width(text, window)),
        UiKind::Link { text, url } => Some(BODY.width(text, window) + link_arrow(url.as_deref())),
        _ => None,
    }
}

/// How narrow a component in a cell may be, wrapping between its words: a link's widest word with its
/// arrow, a text's widest word. None for what keeps one line.
fn node_least(node: &UiNode, window: &Window) -> Option<f32> {
    match &node.kind {
        UiKind::Link { text, url } => Some(widest_word(text, BODY, window) + link_arrow(url.as_deref())),
        UiKind::Text { text, inlines, style, .. } if inlines.is_empty() => {
            Some(widest_word(&text.text, style::type_of(*style), window))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::column_widths;

    #[test]
    fn columns_share_the_room_as_an_automatic_table_does() {
        let caps = [252., 252.];
        assert_eq!(column_widths(&[20., 20.], &[100., 50.], 300., &caps), vec![200., 100.]);
        assert_eq!(column_widths(&[40., 20.], &[100., 50.], 120., &caps), vec![80., 40.]);
        assert_eq!(column_widths(&[40., 20.], &[100., 50.], 50., &caps), vec![100., 50.]);
        assert_eq!(column_widths(&[40., 300.], &[600., 400.], 200., &caps), vec![252., 300.]);
    }
}
