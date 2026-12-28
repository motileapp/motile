//! The Media tab: the images and videos of the thread, the newest first, in squares that fill the
//! panel's width. The core loads them ahead of where the grid is scrolled to, first those kept on
//! this device. `MediaView.swift`.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::gallery::Shown;

use super::bot::bar_title;
use super::view::RightPanelView;
use crate::media::pictures::{Picture, Pictures};
use crate::store::Store;
use crate::store::gallery;
use crate::theme::{IconSize, Opacity, colors};
use crate::ui::menu::Menu;
use crate::ui::{ActionButton, icons};

pub const EMPTY: &str = "The images and videos of the thread show up here.";
/// How narrow a square gets before a column goes.
const SMALLEST_SIDE: f32 = 128.;
const FEWEST_COLUMNS: usize = 3;
/// The gap drawn between squares, which each square's clicks reach across to its neighbours'.
const GAP: f32 = 2.;
/// The steps, in points, a square's picture is decoded at, so that resizing the panel doesn't
/// decode it again at every size.
const DECODE_STEP: f32 = 64.;
/// How long the grid flies on past whole screens before the pictures it stops at are read.
const SETTLES: Duration = Duration::from_millis(50);

/// How many columns the squares are in, and how wide each is, for the grid's width. The grid keeps
/// half a gap at its edges, which the squares' own halves make as wide as the gap between them.
pub fn grid(width: f32) -> (usize, f32) {
    let width = (width - GAP).max(0.);
    let columns = FEWEST_COLUMNS.max((width / SMALLEST_SIDE) as usize);
    (columns, width / columns as f32)
}

/// How large a square's picture is decoded on its longer side, for its shorter one to fill the
/// square at `scale` pixels a point.
pub fn decoded_pixels(side: f32, scale: f32, pixels: Option<(u32, u32)>) -> u32 {
    let square = (side / DECODE_STEP).ceil() * DECODE_STEP * scale;
    let Some((width, height)) = pixels.filter(|(width, height)| *width > 0 && *height > 0) else {
        return (square * 2.) as u32;
    };
    let ratio = width.max(height) as f32 / width.min(height) as f32;
    (square * ratio.min(4.)).round() as u32
}

/// How many rows of squares are in sight at once.
fn screen(height: f32, side: f32) -> usize {
    ((height / side.max(1.)).ceil() as usize).max(1)
}

/// How many squares to have loaded with that row at the top: at first three screens, then two more
/// whenever fewer than two are left.
fn wanted(row: usize, screen: usize, columns: usize) -> usize {
    let page = 2 * screen;
    (3 * screen + row.div_ceil(page) * page) * columns
}

pub struct MediaView {
    store: Entity<Store>,
    thread_id: String,
    scroll: UniformListScrollHandle,
    /// The grid's width and height as it was last laid out.
    size: Rc<Cell<(f32, f32)>>,
    /// How many the core was asked for, none until it was.
    asked: usize,
    /// Whether the thread's have come since.
    listed: bool,
    /// The row at the top as last drawn, and whether it flies past them too fast to read their pictures.
    row: usize,
    flies: bool,
    settling: Option<Task<()>>,
}

impl MediaView {
    pub fn new(store: Entity<Store>, thread_id: String, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let scroll = UniformListScrollHandle::new();
        Self {
            store,
            thread_id,
            scroll,
            size: Rc::default(),
            asked: 0,
            listed: false,
            row: 0,
            flies: false,
            settling: None,
        }
    }

    /// Has enough of them loaded for the grid with that row at the top.
    fn load(&mut self, row: usize, cx: &mut Context<Self>) {
        let (width, height) = self.size.get();
        if width <= 0. || height <= 0. {
            return;
        }
        let (columns, side) = grid(width);
        let count = wanted(row, screen(height, side), columns);
        if count <= self.asked {
            return;
        }
        self.asked = count;
        self.store.update(cx, |store, _| store.list_media(&self.thread_id, count));
    }

    /// Notes where the grid is scrolled to. One that jumps by more than a screen flies, until it hasn't
    /// for a moment.
    fn follow(&mut self, row: usize, screen: usize, cx: &mut Context<Self>) {
        let jumped = row.abs_diff(std::mem::replace(&mut self.row, row)) > screen;
        if !jumped {
            return;
        }
        self.flies = true;
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLES).await;
            let _ = this.update(cx, |this, cx| {
                this.flies = false;
                cx.notify();
            });
        }));
    }

    /// The rows in sight, and the row at the end that shows more are loading. The pictures of the
    /// two screens after them are read ahead.
    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.load(range.start, cx);
        let (columns, side) = grid(self.size.get().0);
        let screen = screen(self.size.get().1, side);
        // The list measures its first row by itself.
        if range.len() > 1 {
            self.follow(range.start, screen, cx);
        }
        let reads = !self.flies;
        let Some(media) = self.store.read(cx).thread_media.get(&self.thread_id) else { return Vec::new() };
        let total = media.items.len();
        let of_row = |row: usize| -> Vec<Shown> {
            let cells = (row * columns).min(total)..((row + 1) * columns).min(total);
            cells.map(|cell| media.items[total - 1 - cell].clone()).collect()
        };
        let rows: Vec<Vec<Shown>> = range.clone().map(of_row).collect();
        let ahead: Vec<Shown> = (range.end..range.end + 2 * screen).flat_map(of_row).collect();
        for shown in ahead.iter().filter(|_| reads) {
            square_picture(&self.store, shown, side, true, window, cx);
        }
        rows.into_iter()
            .map(|row| {
                if row.is_empty() {
                    return div().h(px(side)).child(RightPanelView::loading(cx)).into_any_element();
                }
                let squares =
                    row.iter().map(|shown| square(&self.store, &self.thread_id, shown, side, reads, window, cx));
                div().flex().h(px(side)).children(squares).into_any_element()
            })
            .collect()
    }
}

impl Render for MediaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let media = self.store.read(cx).thread_media.get(&self.thread_id);
        let media = media.map(|media| (media.items.len(), media.older > 0, media.count(), gallery::summary(media)));
        // The thread was left since, and what the core had loaded of it went with it.
        if media.is_none() && std::mem::take(&mut self.listed) {
            self.asked = 0;
        }
        self.listed |= media.is_some();
        self.load(0, cx);
        let (measured, view) = (self.size.clone(), cx.entity().downgrade());
        let measure = canvas(
            move |bounds, _, cx| {
                let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                if measured.replace(size) == size {
                    return;
                }
                let _ = view.update(cx, |_, cx| cx.notify());
            },
            |_, _, _, _| {},
        );
        let body = div().size_full().relative().child(measure.absolute().size_full());
        let title = media.as_ref().map_or_else(|| "Media".to_string(), |(.., summary)| summary.clone());
        let bar = RightPanelView::bar(bar_title(title, cx), cx);
        let Some((loaded, more, count, _)) = media else {
            return RightPanelView::surface(bar, body.child(RightPanelView::loading(cx)).into_any_element());
        };
        if count == 0 {
            let said = RightPanelView::message(EMPTY, false, cx);
            return RightPanelView::surface(bar, body.child(said).into_any_element());
        }
        let rows = match self.size.get().0 > 0. {
            true => loaded.div_ceil(grid(self.size.get().0).0) + usize::from(more),
            false => 0,
        };
        let body = body.child(
            uniform_list("media-grid", rows, cx.processor(|this, range, window, cx| this.rows(range, window, cx)))
                .track_scroll(&self.scroll)
                .size_full()
                .px(px(GAP / 2.))
                .pt(px(GAP / 2.))
                .pb(px(super::END_ROOM)),
        );
        RightPanelView::surface(bar, body.into_any_element())
    }
}

/// The picture of a square `side` wide, which is read the first time one that `reads` asks for it.
fn square_picture(
    store: &Entity<Store>,
    shown: &Shown,
    side: f32,
    reads: bool,
    window: &Window,
    cx: &mut App,
) -> Option<Picture> {
    let id = gallery::picture(shown)?;
    let pixels = decoded_pixels(side, window.scale_factor(), shown.width.zip(shown.height));
    let key = format!("square{pixels}:{id}");
    if !reads {
        return Some(Pictures::known(&key, cx).unwrap_or(Picture::Loading));
    }
    Some(Pictures::load(store, &key, id, pixels, cx))
}

const SQUARE: &str = "gallery-square";

/// One image or video, cropped to a square, its picture at opacity lit-picture under the pointer. The gap around it is only drawn: the square takes
/// clicks up to its neighbours'.
fn square(
    store: &Entity<Store>,
    thread_id: &str,
    shown: &Shown,
    side: f32,
    reads: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let c = colors(cx);
    let id = |part: &str| ElementId::Name(format!("{part}:{}", shown.id).into());
    let picture = square_picture(store, shown, side, reads, window, cx);
    let image = match &picture {
        Some(Picture::Ready(picture)) => Some(picture.image.clone()),
        _ => None,
    };
    let missing = matches!(picture, None | Some(Picture::Failed(_)));
    let video = shown.video;
    let open = {
        let (store, thread_id, id) = (store.clone(), thread_id.to_string(), shown.id.clone());
        move |cx: &mut App| {
            store.update(cx, |store, cx| {
                store.view_thread_media(&thread_id, &id);
                cx.notify();
            });
        }
    };
    let play = open.clone();
    let (menu_store, shown_in, menu_media, name) =
        (store.clone(), gallery::shown_in(shown), shown.media.clone(), shown.name.clone());
    let lit = c.opacity(Opacity::LitPicture);
    div()
        .id(id("gallery-square"))
        .group(SQUARE)
        .flex_none()
        .size(px(side))
        .p(px(GAP / 2.))
        .child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(c.background_secondary)
                .flex()
                .items_center()
                .justify_center()
                .when_some(image.clone(), |square, image| {
                    square.child(
                        div()
                            .id(id("gallery-picture"))
                            .absolute()
                            .inset_0()
                            .group_hover(SQUARE, move |picture| picture.opacity(lit))
                            .group_active(SQUARE, move |picture| picture.opacity(lit))
                            .child(img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Cover)),
                    )
                })
                .when(missing, |square| {
                    square.child(
                        icons::symbol(if video { "play" } else { "image" }, IconSize::Lg)
                            .text_color(c.muted_foreground),
                    )
                })
                // As a reply's video shows it.
                .when(video && image.is_some(), |square| {
                    square.child(
                        ActionButton::icon(id("gallery-play"), "play", "Play")
                            .overlay()
                            .large()
                            .round(true)
                            .on_click(move |_, _, cx| play(cx)),
                    )
                }),
        )
        .tooltip(crate::ui::tooltip(shown.name.clone()))
        .on_click(move |_, _, cx| open(cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let (show_store, add_store, shown_in) = (menu_store.clone(), menu_store.clone(), shown_in.clone());
            let (media, name) = (menu_media.clone(), name.clone());
            let added = media.clone();
            Menu::new()
                .symbol_item("Show in Chat", "message-square-text", move |_, cx| {
                    let media = media.clone();
                    show_store.update(cx, |store, cx| {
                        store.show_in_chat(&shown_in, Some(media), cx);
                        cx.notify();
                    })
                })
                .symbol_item("Add to Message", "paperclip", move |_, cx| {
                    add_store.update(cx, |store, cx| store.add_to_message(&added, &name, cx))
                })
                .show(event.position, window, cx);
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{decoded_pixels, grid, screen, wanted};

    #[test]
    fn two_more_screens_are_asked_for_before_fewer_than_two_are_left() {
        assert_eq!(screen(500., 133.), 4);
        assert_eq!([0, 1, 8, 9].map(|row| wanted(row, 4, 3)), [36, 60, 60, 84]);
        assert!((0..100).all(|row| wanted(row, 4, 3) >= (row + 12) * 3));
    }

    #[test]
    fn the_squares_fill_the_width_in_columns_no_narrower_than_the_smallest_side_but_three_at_least() {
        assert_eq!(grid(342.), (3, 340. / 3.));
        assert_eq!(grid(514.), (4, 128.));
        assert_eq!(grid(902.), (7, 900. / 7.));
    }

    #[test]
    fn a_picture_is_decoded_in_steps_for_its_shorter_side_to_fill_the_square() {
        assert_eq!(decoded_pixels(113., 2., Some((1600, 1600))), 256);
        assert_eq!(decoded_pixels(120., 2., Some((1600, 900))), 455);
        assert_eq!(decoded_pixels(120., 2., Some((100, 1000))), 1024);
        assert_eq!(decoded_pixels(120., 1., None), 256);
    }
}
