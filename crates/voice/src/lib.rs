//! Voice input that runs Whisper: the models a machine can download, fetching them, running them
//! with whisper.cpp, and writing out a recording as it comes. The client core runs it on the
//! devices without a recognizer of their own, the server for its clients.

pub mod audio;
pub mod catalog;
pub mod dictate;
pub mod download;
pub mod models;
#[cfg(feature = "whisper")]
pub mod whisper;

pub use models::{Models, Options, Transcriber};
