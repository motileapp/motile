package app.motile.core

import android.content.Context

/** The Rust core's JNI functions (apps/android/core). Everything is JSON text. */
object Native {
    init {
        System.loadLibrary("motile_android")
    }

    /** Starts the core with an `api::Config`. False if it couldn't start. */
    @JvmStatic external fun start(context: Context, config: String): Boolean

    /** Sends one command, an `api::Envelope`. The answer arrives as a `reply` event. */
    @JvmStatic external fun send(command: String)

    /** Writes a line to the client's log. */
    @JvmStatic external fun log(line: String)

    /** Waits for the next event: the thread it belongs to and the command it answers, each on a line of its own, and then the event. */
    @JvmStatic external fun next(): String

    /** Lays out a canvas component, a `canvas::Canvas`, into its `canvas::Scene`. Any thread. */
    @JvmStatic external fun uiLayout(input: String): String
    @JvmStatic external fun uiMap(input: String): String

    /** Builds the page an HtmlView or a YouTube shows, a `web::PageRequest`, into its `web::Page`. Any thread. */
    @JvmStatic external fun uiPage(input: String): String

    /** Whether a message of `text` is shown cut, for the copy shown while it travels. Any thread. */
    @JvmStatic external fun collapses(text: String): Boolean

    /** Whether the composer has a menu for the word that ends `beforeCursor`. Any thread. */
    @JvmStatic external fun opensMenu(beforeCursor: String): Boolean

    /** Which models a model picker's search finds, by their places. Any thread. */
    @JvmStatic external fun modelSearch(input: String): String

    /** The times a snooze menu offers, or when a snooze the user wrote ends. Any thread. */
    @JvmStatic external fun snooze(input: String): String

    /** Marks up an image (`markup::markup_json`). Any thread; `flatten` off the main thread. */
    @JvmStatic external fun markup(input: String): String

    /** Reads or rewrites a message's marks of its attached files (`attachment_marks::marks_json`). Any thread. */
    @JvmStatic external fun attachmentMarks(input: String): String

    /** Drives a links canvas (`server_map::server_map_json`): an op in, its frame out. Any thread, without waiting for the core. */
    @JvmStatic external fun serverMap(input: String): String

    /** Opens a push with the device's key in `dataDir`, without the core running: the opened `Pushed`, or empty. Any thread. */
    @JvmStatic external fun openPush(dataDir: String, sealed: String): String

    /** The drawing of a bot's face of `shape` ("cloud") as JSON (`bots::face::drawing_json`). Any thread, without the core running. */
    @JvmStatic external fun botFace(shape: String): String

    /** Has the frames of watched screens wait for `screenNext` from now on. */
    @JvmStatic external fun screenStart()

    /** Waits for the next frame of a watched screen: keyframe (1 byte), timestamp in µs (8, big-endian), the server id's length (2, big-endian), the id, then H.264 in Annex B. */
    @JvmStatic external fun screenNext(): ByteArray
}
