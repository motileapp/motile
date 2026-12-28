//! The transcript of the open thread: the rows the core sends, and the list that draws them.

pub mod attachment_links;
pub mod bot_rows;
pub mod canvas;
pub mod column;
pub mod columns;
pub mod file_links;
pub mod find;
pub mod kit;
pub mod map;
pub mod mention_cards;
pub mod model;
pub mod openui;
pub mod page;
pub mod page_jumps;
pub mod prose;
pub mod quotes;
pub mod rows;
pub mod selection_bar;
pub mod sender;
pub mod thread_links;
pub mod tool_parts;
pub mod view;

use gpui_kit::*;

/// Lays out a little of every kind of text the transcript has once, at launch, so that the first
/// reply doesn't pay for loading the fonts while it streams, as the Mac's `RowTextView.warmUp`.
pub fn warm_up(window: &mut Window) {
    let samples = [
        rows::font(crate::theme::UI_FONT, FontWeight::NORMAL, false),
        rows::font(crate::theme::UI_FONT, FontWeight::SEMIBOLD, false),
        rows::font(crate::theme::UI_FONT, FontWeight::NORMAL, true),
        rows::font(crate::theme::mono_font(), FontWeight::NORMAL, false),
        crate::fonts::inline_code(crate::theme::PROSE_SIZE, false),
    ];
    for font in samples {
        let text = SharedString::from("Warm up");
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text, crate::theme::PROSE_SIZE.into(), &[run], None);
    }
}
