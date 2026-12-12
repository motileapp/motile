package app.motile

/**
 * What the demo driver asks of views it can't reach through the store: each view that can do it
 * sets its hook while it is shown.
 */
object DemoHooks {
    /** Gives the composer the keyboard. */
    var focusComposer: (() -> Unit)? = null
    /** Types in the composer where its cursor is, as a keyboard does. */
    var typeInComposer: ((String) -> Unit)? = null
    /** Scrolls the transcript to its start. */
    var scrollTranscriptToTop: (() -> Unit)? = null
    /** Gives the front search field the keyboard, and types the text in it. */
    var search: ((String) -> Unit)? = null
    /** Where the nodes of each program were laid out, by its row, while the driver runs. */
    var programFrames: MutableMap<String, app.motile.transcript.openui.UiFrames>? = null
    /** Where the transcript's rows laid out their buttons, by their words, while the driver runs. */
    var rowButtons: MutableMap<String, androidx.compose.ui.layout.LayoutCoordinates>? = null
    /** Touches the window as a finger does. */
    var touch: ((android.view.MotionEvent) -> Unit)? = null
    /** Marks up the image the viewer shows, by the steps of `markup`. */
    var markup: ((String) -> Unit)? = null
    /** Finding in the code view shown last, while it is shown. */
    var codeFind: app.motile.panel.CodeFind? = null
    /** The links canvas of Settings > Servers, while it is shown. */
    var links: app.motile.core.LinksCanvas? = null
}
