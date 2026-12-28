//! The panel beside the thread: the changes in its folder, its files, the files opened from
//! either, the agents the thread started, its side chats and its images and videos.

pub mod actions;
pub mod bot;
pub mod code_find;
pub mod code_view;
pub mod highlights;
pub mod line_comment;
pub mod linear;
pub mod media;
pub mod pull_request;
pub mod pull_request_list;
pub mod ricrac;
pub mod side_chat;
pub mod state;
pub mod terminal;
pub mod view;

/// How far what a tab shows when it has nothing to show keeps from the panel's edges.
pub const EMPTY_PADDING: f32 = 48.;
/// The space between the right panel's list rows, split around each: it looks empty but is the
/// row's.
pub const ROW_MARGIN: f32 = 1.;
/// The room under the end of what the right panel scrolls through, so that it never ends on the
/// window's edge.
pub const END_ROOM: f32 = 64.;
