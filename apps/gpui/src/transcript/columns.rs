//! How wide a table's columns are, alike for a program's `Table` and markdown's tables.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::*;

use super::prose::TableCell;
use crate::ui::rich_text::TINT_PAD;

/// How wide a column of a table that scrolls may be, past which its cells wrap.
pub const SCROLLING_COLUMN: f32 = 240.;
/// How narrow a markdown table's column may be.
const LEAST_COLUMN: f32 = 44.;

/// The table's column widths, as the automatic table layout shares `width` out: each column at
/// least its widest word and at most its widest cell on one line, with their padding. A table whose
/// cells all fit on one line is stretched to `width` if it `stretches`. When even the least don't
/// fit, the table scrolls and each column gets its widest cell up to its `caps`.
pub fn column_widths(least: &[f32], most: &[f32], width: f32, caps: &[f32], stretches: bool) -> Vec<f32> {
    let (sum_least, sum_most) = (least.iter().sum::<f32>(), most.iter().sum::<f32>());
    if sum_most <= width && sum_most > 0. {
        if !stretches {
            return most.to_vec();
        }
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

/// How wide the widest of `text`'s words is, by the `width` of each word's bytes.
pub fn widest_word(text: &str, width: impl Fn(Range<usize>) -> f32) -> f32 {
    text.split_whitespace()
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            width(start..start + word.len())
        })
        .fold(0., f32::max)
}

/// A cell's text as it is set: its runs, and its inline code, which keeps room beside it.
pub struct CellText {
    pub text: SharedString,
    pub runs: Vec<TextRun>,
    pub code: Vec<Range<usize>>,
}

/// The widths a markdown table's columns take out of `width`, `padding` included, each cell's
/// text given by `set`. A table that fits keeps its own width.
pub fn markdown_widths(
    rows: &[Vec<TableCell>],
    columns: usize,
    padding: f32,
    size: Pixels,
    width: f32,
    set: impl Fn(&TableCell) -> CellText,
    window: &Window,
) -> Vec<f32> {
    let (least, most) = &*markdown_bounds(rows, columns, padding, size, set, window);
    let caps = vec![SCROLLING_COLUMN + padding; columns];
    column_widths(least, most, width, &caps, false)
}

type Measured = Rc<(Vec<f32>, Vec<f32>)>;

thread_local! {
    static MEASURED: RefCell<HashMap<u64, Measured>> = RefCell::default();
}

/// Each column's least and most width, measured once for the cells' contents.
fn markdown_bounds(
    rows: &[Vec<TableCell>],
    columns: usize,
    padding: f32,
    size: Pixels,
    set: impl Fn(&TableCell) -> CellText,
    window: &Window,
) -> Measured {
    let mut hasher = DefaultHasher::new();
    (columns, padding.to_bits(), f32::from(size).to_bits()).hash(&mut hasher);
    for row in rows {
        row.len().hash(&mut hasher);
        for cell in row {
            (&cell.para.text, &cell.para.runs, cell.header).hash(&mut hasher);
            for chip in &cell.para.chips {
                format!("{chip:?}").hash(&mut hasher);
            }
        }
    }
    let key = hasher.finish();
    if let Some(kept) = MEASURED.with_borrow(|kept| kept.get(&key).cloned()) {
        return kept;
    }
    let mut least = vec![LEAST_COLUMN; columns];
    let mut most = vec![LEAST_COLUMN; columns];
    for row in rows {
        for (column, cell) in row.iter().take(columns).enumerate() {
            let (word, line) = cell_widths(set(cell), size, window);
            least[column] = least[column].max((word + padding).ceil());
            most[column] = most[column].max((line + padding).ceil()).max(least[column]);
        }
    }
    let bounds = Rc::new((least, most));
    MEASURED.with_borrow_mut(|kept| {
        if kept.len() > 256 {
            kept.clear();
        }
        kept.insert(key, bounds.clone());
    });
    bounds
}

/// How wide a cell's widest word is, and all of it on one line.
fn cell_widths(cell: CellText, size: Pixels, window: &Window) -> (f32, f32) {
    let CellText { text, runs, code } = cell;
    if text.trim().is_empty() {
        return (0., 0.);
    }
    let text: SharedString = if text.contains('\n') { text.replace('\n', " ").into() } else { text };
    let line = window.text_system().shape_line(text.clone(), size, &runs, None);
    let rooms: Vec<usize> =
        code.iter().flat_map(|range| [range.start, range.end]).filter(|at| *at > 0 && *at < text.len()).collect();
    let room = |word: &Range<usize>| {
        rooms.iter().filter(|at| word.contains(at) || **at == word.end).count() as f32 * f32::from(TINT_PAD)
    };
    let word =
        widest_word(&text, |word| f32::from(line.x_for_index(word.end) - line.x_for_index(word.start)) + room(&word));
    (word, f32::from(line.width) + rooms.len() as f32 * f32::from(TINT_PAD))
}

#[cfg(test)]
mod tests {
    use super::column_widths;

    #[test]
    fn columns_share_the_room_as_an_automatic_table_does() {
        let caps = [252., 252.];
        assert_eq!(column_widths(&[20., 20.], &[100., 50.], 300., &caps, true), vec![200., 100.]);
        assert_eq!(column_widths(&[40., 20.], &[100., 50.], 120., &caps, true), vec![80., 40.]);
        assert_eq!(column_widths(&[40., 20.], &[100., 50.], 50., &caps, true), vec![100., 50.]);
        assert_eq!(column_widths(&[40., 300.], &[600., 400.], 200., &caps, true), vec![252., 300.]);
    }

    #[test]
    fn a_markdown_table_that_fits_keeps_its_width() {
        let caps = [260., 260.];
        assert_eq!(column_widths(&[50., 44.], &[100., 64.], 600., &caps, false), vec![100., 64.]);
        assert_eq!(column_widths(&[50., 44.], &[100., 64.], 129., &caps, false), vec![75., 54.]);
        assert_eq!(column_widths(&[90., 44.], &[400., 60.], 100., &caps, false), vec![260., 60.]);
    }
}
