// The Rust core's C interface (crates/core/src/ffi.rs). Everything is JSON text.

#ifndef MOTILE_CORE_H
#define MOTILE_CORE_H

#include <stdbool.h>
#include <stdint.h>

// Called on a background thread with one event, the thread it belongs to, NULL for none, and the
// command it answers, 0 for none. The texts are only valid during the call.
typedef void (*motile_event_callback)(const char *event_json, const char *thread_id, uint64_t answers, void *context);

// Starts the core with an `api::Config`. Returns false if it couldn't start.
bool motile_start(const char *config_json, motile_event_callback callback, void *context);

// Sends one command, an `api::Envelope`. The answer arrives as a `reply` event.
void motile_send(const char *command_json);

// Writes a line to the client's log.
void motile_log(const char *line_utf8);

// Called on a background thread with each frame of a watched server's screen: the server's id, an
// H.264 access unit in Annex B form, its time in microseconds and whether it is a keyframe. The
// pointers are only valid during the call.
typedef void (*motile_screen_frame_callback)(const char *server_id, const unsigned char *data, unsigned long length, unsigned long long timestamp_us, bool keyframe, void *context);

// Where the frames of watched screens go, from now on.
void motile_screen_frames(motile_screen_frame_callback callback, void *context);

// Lays out a canvas component (a `canvas::Canvas`) and answers with its `canvas::Scene`, on any
// thread. Free the answer with `motile_free_string`.
char *motile_ui_layout(const char *input_json);

// Answers the map's camera maths (`map::map_json`), on any thread. Free the answer with
// `motile_free_string`.
char *motile_ui_map(const char *input_json);

// Builds the page an HtmlView or a YouTube shows (a `web::PageRequest`) and answers with its
// `web::Page`, on any thread. Free the answer with `motile_free_string`.
char *motile_ui_page(const char *input_json);
char *motile_model_search(const char *input_json);

// Whether a message of `text_utf8` is shown cut, for the copy shown while it travels, on any thread.
bool motile_collapses(const char *text_utf8);

// Whether the composer has a menu for the word that ends `before_cursor_utf8`, on any thread.
bool motile_opens_menu(const char *before_cursor_utf8);

// The last part of a server's path, `x` of `/a/x` and of `C:\a\x`, on any thread. Free the
// answer with `motile_free_string`.
char *motile_path_name(const char *path_utf8);

// The folder a server's path is in, empty at a root, on any thread. Free the answer with
// `motile_free_string`.
char *motile_path_parent(const char *path_utf8);

// What a snooze menu offers, what a written time may mean and when a snooze ends
// (`snooze::snooze_json`), on any thread. Free the answer with `motile_free_string`.
char *motile_snooze(const char *input_json);

// Marks up an image (`markup::markup_json`), on any thread; ask `flatten` off the main thread.
// Free the answer with `motile_free_string`.
char *motile_markup(const char *input_json);

// Reads or rewrites a message's marks of its attached files (`attachment_marks::marks_json`), on any
// thread. Free the answer with `motile_free_string`.
char *motile_attachment_marks(const char *input_json);

// Drives the links canvas (`server_map::server_map_json`) and answers with its frame, on any
// thread, without waiting for the core. Free the answer with `motile_free_string`.
char *motile_server_map(const char *input_json);

// Draws an SVG `side` pixels on its longer side, on any thread, as premultiplied RGBA, its size in
// `width` and `height`; null when it can't be drawn. Free the pixels with `motile_free_pixels`.
unsigned char *motile_svg_draw(const unsigned char *data, unsigned long length, float side, unsigned int *width, unsigned int *height);

// Frees pixels `motile_svg_draw` answered with, `length` bytes long.
void motile_free_pixels(unsigned char *pixels, unsigned long length);

// Frees a string the core answered with.
void motile_free_string(char *string);

#endif
