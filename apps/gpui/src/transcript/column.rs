//! Where the transcripts' columns of rows are in their windows, so that what opens from a chip in one
//! keeps to it.

use gpui_kit::prelude::*;
use gpui_kit::*;

#[derive(Default)]
struct Columns(Vec<Column>);

impl Global for Columns {}

struct Column {
    window: WindowId,
    view: AnyWeakEntity,
    bounds: Bounds<Pixels>,
}

/// Keeps the frame of the element it is a child of as the column of `view`.
pub fn tracks_column(view: AnyWeakEntity) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let window = window.window_handle().window_id();
            let columns = &mut cx.default_global::<Columns>().0;
            columns.retain(|column| column.view.is_upgradable() && column.view.entity_id() != view.entity_id());
            columns.push(Column { window, view, bounds });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The column `button` lies in: of those there, the one drawn last, as one that is hidden now was
/// drawn before.
pub fn column_around(button: Bounds<Pixels>, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let window = window.window_handle().window_id();
    let across = button.center().x;
    let columns = &cx.try_global::<Columns>()?.0;
    let around =
        |column: &&Column| column.window == window && (column.bounds.left()..=column.bounds.right()).contains(&across);
    columns.iter().rev().find(around).map(|column| column.bounds)
}
