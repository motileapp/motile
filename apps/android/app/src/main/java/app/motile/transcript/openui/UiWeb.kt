package app.motile.transcript.openui

import android.annotation.SuppressLint
import android.content.Context
import android.content.ContextWrapper
import android.view.View
import android.view.ViewGroup
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.motile.LocalStore
import app.motile.core.Native
import app.motile.core.UiKind
import app.motile.core.UiNode
import app.motile.core.UiTextStyle
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.LocalDark
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Palette
import app.motile.theme.Theme
import app.motile.transcript.LocalTranscriptMoves
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Spinner
import app.motile.ui.aspectWithinReach
import app.motile.ui.heightWithinReach
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * A page core built for a web view, and how to load it (`web::Page`). Open over the window, it is
 * zoomed by what `fitScript` answers, up to `maxFit`.
 */
class UiPage(
    val html: String,
    val base: String?,
    val handler: String,
    val start: Float,
    val min: Float,
    val max: Float,
    val fitScript: String = "1",
    val maxFit: Float = 1f,
) {
    /** The height in a message the page sent, within the page's bounds; none for any other message. */
    fun height(message: String): Float? {
        val json = message(message, HEIGHT_MESSAGE) ?: return null
        val height = json["height"]?.jsonPrimitive?.doubleOrNull?.takeIf { it.isFinite() } ?: return null
        return height.toFloat().coerceIn(min, max)
    }

    /** Whether the page takes the fingers on it, in a message that says so. */
    fun holds(message: String): Boolean? = message(message, HOLD_MESSAGE)?.get("hold")?.jsonPrimitive?.booleanOrNull

    private fun message(message: String, type: String): JsonObject? {
        val json = runCatching { Json.parseToJsonElement(message).jsonObject }.getOrNull() ?: return null
        return json.takeIf { it["type"]?.jsonPrimitive?.content == type }
    }

    companion object {
        const val HEIGHT_MESSAGE = "iui-html-view-height"
        const val HOLD_MESSAGE = "iui-html-view-hold"

        /** The tallest a page is in a window `window` tall (`web::max_height`): a taller one scrolls inside. */
        fun maxHeight(window: Float): Float {
            val margin = maxOf(120f, window * 0.2f)
            return (window - 2 * margin).coerceIn(80f, 2400f)
        }

        /** Asks core for the page of a `web::PageRequest`. */
        fun build(request: JsonObject): UiPage? {
            val json = runCatching { Json.parseToJsonElement(Native.uiPage(request.toString())).jsonObject }.getOrNull() ?: return null
            val html = json["html"]?.jsonPrimitive?.content ?: return null
            val height = json["height"]?.jsonObject ?: return null
            fun bound(key: String) = height[key]?.jsonPrimitive?.floatOrNull ?: 0f
            val fit = json["fit"]?.jsonObject
            return UiPage(
                html = html,
                base = (json["base"] as? JsonPrimitive)?.takeIf { it.isString }?.content,
                handler = json["handler"]?.jsonPrimitive?.content ?: return null,
                start = bound("start"),
                min = bound("min"),
                max = bound("max"),
                fitScript = fit?.get("script")?.jsonPrimitive?.content ?: "1",
                maxFit = fit?.get("max")?.jsonPrimitive?.floatOrNull ?: 1f,
            )
        }
    }
}

/** The heights pages reported, by row and node, so that a page back on screen keeps its own. */
private object UiWebHeights {
    private val heights = object : LinkedHashMap<String, Float>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Float>) = size > 256
    }

    @Synchronized fun get(key: String): Float? = heights[key]

    @Synchronized fun set(key: String, height: Float) {
        heights[key] = height
    }
}

/**
 * The program's page in a sandboxed web view. An app: its height `height`, else what the page
 * reports, 360 until it does, leaving room above and below it in the window to scroll the transcript
 * past it, and under it, centred, the pill that opens it over the window, where it goes on as it was;
 * the row keeps its place, empty, meanwhile. A document (`flow`): as tall as the page reports, 240
 * until it does, flush on the page with no frame or pill. While the program streams, the spinner in
 * its place.
 */
@Composable
fun UiHtmlView(node: UiNode, kind: UiKind.HtmlView) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val surface = LocalSurface.current
    val dark = LocalDark.current
    val shape = if (kind.flow) RectangleShape else RoundedCornerShape(UiStyle.radius(kind.radius))
    val key = "${LocalUiHost.current?.rowID}/${node.id}"
    val foreground = palette.foreground
    val background = surface.color
    val page by produceState<UiPage?>(null, kind.html, dark, foreground, background) {
        value = withContext(Dispatchers.Default) {
            UiPage.build(
                buildJsonObject {
                    put("kind", "html")
                    put("html", kind.html)
                    put("bridge", "android")
                    put("dark", dark)
                    put("text_size", Theme.proseSize.value)
                    put("line_height", scaled(24f))
                    put("color", css(foreground))
                    put("background", css(background))
                },
            )
        }
    }
    var reported by remember(key) { mutableFloatStateOf(UiWebHeights.get(key) ?: 0f) }
    var gone by remember(key) { mutableStateOf(false) }
    val shown = remember(key) { Shown() }
    val window = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp().value }
    val height = if (kind.flow) {
        (reported.takeIf { it > 0f } ?: DOCUMENT_START_HEIGHT).coerceIn(80f, 2400f)
    } else {
        minOf(kind.height ?: reported.takeIf { it > 0f } ?: page?.start ?: START_HEIGHT, UiPage.maxHeight(window))
    }
    val frame = if (kind.flow) Modifier else Modifier.border(1.dp, surface.border, shape)
    Column(
        Modifier.asksForRow(inCell = anyCellWidth).uiNode(node).fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(CHIP_GAP),
    ) {
        Box(
            Modifier.fillMaxWidth().heightWithinReach(height.dp).clip(shape).background(background, shape).then(frame),
            contentAlignment = Alignment.Center,
        ) {
            val loaded = page
            when {
                kind.streaming -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Spinner(ControlSize.Small.symbol, color = palette.mutedForeground)
                    Text(if (kind.flow) "Preparing the view" else "Preparing the interactive view", style = UiStyle.text(UiTextStyle.Small), color = palette.mutedForeground)
                }
                gone -> Still(kind.title, "Interactive view") { gone = false }
                loaded != null -> PageView(
                    loaded, Modifier.fillMaxSize(), opensYouTube = false, shown = shown,
                    onGone = {
                        gone = true
                        if (shown.away != null) store.closeExpandedPage()
                    },
                ) { reportedHeight ->
                    UiWebHeights.set(key, reportedHeight)
                    reported = reportedHeight
                }
            }
        }
        if (kind.flow) return@Column
        ActionButton(
            FULL_SCREEN, Symbol.Maximize2, Modifier.uiControl(FULL_SCREEN), variant = ButtonVariant.Outline, size = CHIP_SIZE,
            symbolSize = CHIP_SIZE.smallSymbol, round = true, disabled = kind.streaming,
        ) {
            shown.expand(kind.title, reported)?.let(store::expand)
        }
    }
}

/** YouTube's player, 16:9 and the column's width, in the same kind of web view. */
@Composable
fun UiYouTube(node: UiNode, kind: UiKind.YouTube) {
    val url = kind.url ?: return
    val shape = RoundedCornerShape(UiStyle.radius(kind.radius))
    val page by produceState<UiPage?>(null, url, kind.title) {
        value = withContext(Dispatchers.Default) {
            UiPage.build(
                buildJsonObject {
                    put("kind", "youtube")
                    put("url", url)
                    put("title", kind.title)
                },
            )
        }
    }
    var gone by remember(node.id, url) { mutableStateOf(false) }
    Box(
        Modifier.asksForRow(inCell = anyCellWidth).uiNode(node).fillMaxWidth().aspectWithinReach(16f / 9f).clip(shape).background(Color.Black, shape),
        contentAlignment = Alignment.Center,
    ) {
        val loaded = page
        when {
            gone -> CompositionLocalProvider(LocalPalette provides Palette.dark, LocalDark provides true) {
                Still(kind.title, "YouTube video") { gone = false }
            }
            loaded != null -> PageView(loaded, Modifier.fillMaxSize(), opensYouTube = true, onGone = { gone = true })
        }
    }
}

/** What stands in for a page whose renderer went: its title, and a button that builds it again. */
@Composable
private fun Still(title: String, kind: String, reload: () -> Unit) {
    val palette = LocalPalette.current
    Column(Modifier.padding(horizontal = 16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (title.isNotEmpty()) Text(title, style = UiStyle.text(UiTextStyle.CardTitle), color = palette.foreground, textAlign = TextAlign.Center)
        Text(kind, style = UiStyle.text(UiTextStyle.Small), color = palette.mutedForeground)
        ActionButton("Reload", Symbol.RotateCw, onClick = reload)
    }
}

/**
 * A web view that loads the page once and goes nowhere else: no files, no storage, no other
 * windows, and one channel, for its height and the fingers it holds, which the transcript and the
 * drawer then leave to it. YouTube's links open in the browser.
 */
@Composable
private fun PageView(
    page: UiPage,
    modifier: Modifier,
    opensYouTube: Boolean,
    onGone: () -> Unit,
    shown: Shown = remember { Shown() },
    onHeight: ((Float) -> Unit)? = null,
) {
    val gone by rememberUpdatedState(onGone)
    val caught = modifier.catchesFling(LocalTranscriptMoves.current)
    AndroidView(
        factory = { context ->
            val view = sandboxed(context, opensYouTube) { gone() }.also { shown.view = it }
            FrameLayout(context).apply { addView(view, matching()) }.also { shown.frame = it }
        },
        modifier = if (onHeight == null) caught else caught.scrollsInside(shown),
        update = {
            if (shown.away != null) return@AndroidView
            val view = shown.view ?: return@AndroidView
            if (view.tag == page || view.tag === Gone) return@AndroidView
            view.tag = page
            if (onHeight != null && WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
                WebViewCompat.removeWebMessageListener(view, page.handler)
                WebViewCompat.addWebMessageListener(view, page.handler, setOf("*")) { _, message, _, isMainFrame, _ ->
                    val data = message.data
                    if (!isMainFrame || data == null) return@addWebMessageListener
                    val height = page.height(data)
                    val away = shown.away
                    if (height != null && away != null) away.reported(height) else if (height != null) onHeight(height)
                    if (page.holds(data) == true) view.requestDisallowInterceptTouchEvent(true)
                }
            }
            view.loadDataWithBaseURL(page.base, page.html, "text/html", "utf-8", null)
        },
        onRelease = {
            shown.frame = null
            val view = shown.view ?: return@AndroidView
            if (shown.away == null) discard(view)
        },
    )
}

/** The web view a page is shown in, once made, what holds it in the row, and the page while it is open over the window. */
private class Shown {
    var view: WebView? = null
    var frame: FrameLayout? = null
    var away by mutableStateOf<ExpandedPage?>(null)

    /** Takes the page out of its row to open it over the window, with the last height it reported. */
    fun expand(title: String, reported: Float): ExpandedPage? {
        val view = view ?: return null
        val page = view.tag as? UiPage ?: return null
        if (away != null) return null
        frame?.removeView(view)
        return ExpandedPage(title, view, page, reported, ::takeBack).also { away = it }
    }

    /** The page comes back from over the window, unless the row let it go meanwhile. */
    private fun takeBack(view: WebView) {
        away = null
        val frame = frame
        if (frame == null || view.tag === Gone) return discard(view)
        frame.addView(view, matching())
    }
}

/** Lets a web view go for good, unless its renderer already went. */
private fun discard(view: WebView) {
    if (view.tag === Gone) return
    (view.webChromeClient as? FullScreenChrome)?.leave()
    view.destroy()
}

private fun matching() = FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)

/**
 * A finger that lands while the user's scroll still moves the transcript is the transcript's, which
 * it stops there, as it does on any other row: the page never sees it.
 */
private fun Modifier.catchesFling(moves: () -> Boolean): Modifier = pointerInput(moves) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        if (moves()) down.consume()
    }
}

/**
 * A drag up or down that a page taller than its view can still scroll that way is the page's, not
 * the transcript's: decided before the transcript's touch slop, so that it never starts.
 */
private fun Modifier.scrollsInside(shown: Shown): Modifier = pointerInput(shown) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        while (true) {
            val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
            if (!change.pressed) return@awaitEachGesture
            val move = change.position - down.position
            if (move.getDistance() < viewConfiguration.touchSlop / 2) continue
            val view = shown.view?.takeIf { shown.away == null } ?: return@awaitEachGesture
            if (abs(move.y) > abs(move.x) && view.canScrollVertically(if (move.y < 0) 1 else -1)) view.requestDisallowInterceptTouchEvent(true)
            return@awaitEachGesture
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
private fun sandboxed(context: Context, opensYouTube: Boolean, onGone: () -> Unit): WebView = WebView(context).apply {
    setBackgroundColor(android.graphics.Color.TRANSPARENT)
    isVerticalScrollBarEnabled = false
    with(settings) {
        javaScriptEnabled = true
        allowFileAccess = false
        allowContentAccess = false
        domStorageEnabled = false
        cacheMode = WebSettings.LOAD_NO_CACHE
        javaScriptCanOpenWindowsAutomatically = false
        setSupportMultipleWindows(false)
        setGeolocationEnabled(false)
        mediaPlaybackRequiresUserGesture = true
    }
    webChromeClient = if (opensYouTube) FullScreenChrome(context) else Chrome()
    webViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (!request.isForMainFrame) return !opensYouTube
            val url = request.url
            if (opensYouTube && request.hasGesture() && url.scheme == "https" && url.host?.let(::isYouTube) == true) Platform.open(url.toString())
            return true
        }

        /** A page whose renderer crashed or was killed goes, instead of taking the app with it, and its still shows. */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            (view.webChromeClient as? FullScreenChrome)?.leave()
            view.tag = Gone
            (view.parent as? ViewGroup)?.removeView(view)
            view.destroy()
            onGone()
            return true
        }
    }
}

/** What a web view's tag is once its renderer is gone: the view is destroyed. */
internal object Gone

/** A page shows no dialogs and doesn't go full screen. */
private open class Chrome : WebChromeClient() {
    override fun onJsAlert(view: WebView, url: String?, message: String?, result: JsResult): Boolean = refuse(result)

    override fun onJsConfirm(view: WebView, url: String?, message: String?, result: JsResult): Boolean = refuse(result)

    override fun onJsPrompt(view: WebView, url: String?, message: String?, defaultValue: String?, result: JsPromptResult): Boolean =
        refuse(result)

    override fun onJsBeforeUnload(view: WebView, url: String?, message: String?, result: JsResult): Boolean = refuse(result)

    override fun onShowCustomView(view: View, callback: CustomViewCallback) = callback.onCustomViewHidden()

    private fun refuse(result: JsResult): Boolean {
        result.cancel()
        return true
    }
}

/**
 * Shows what the page puts full screen, the player's video, over the whole app with the system's
 * bars hidden, as a browser does, until the player leaves it or the back gesture does.
 */
private class FullScreenChrome(private val context: Context) : Chrome() {
    private var shown: View? = null
    private var callback: CustomViewCallback? = null
    private var back: OnBackPressedCallback? = null

    override fun onShowCustomView(view: View, callback: CustomViewCallback) {
        val activity = context.activity()
        val decor = activity?.window?.decorView as? FrameLayout
        if (activity == null || decor == null || shown != null) return callback.onCustomViewHidden()
        view.setBackgroundColor(android.graphics.Color.BLACK)
        decor.addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        shown = view
        this.callback = callback
        WindowCompat.getInsetsController(activity.window, decor).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
        back = object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = leave()
        }.also { activity.onBackPressedDispatcher.addCallback(it) }
    }

    override fun onHideCustomView() = close()

    /** Leaves full screen from outside the page: the page is told, then the view goes. */
    fun leave() {
        val callback = callback ?: return
        close()
        callback.onCustomViewHidden()
    }

    private fun close() {
        val view = shown ?: return
        shown = null
        callback = null
        back?.remove()
        back = null
        (view.parent as? ViewGroup)?.removeView(view)
        val window = context.activity()?.window ?: return
        WindowCompat.getInsetsController(window, window.decorView).show(WindowInsetsCompat.Type.systemBars())
    }
}

private tailrec fun Context.activity(): ComponentActivity? = when (this) {
    is ComponentActivity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

private fun isYouTube(host: String): Boolean = host == "youtu.be" || host == "youtube.com" || host.endsWith(".youtube.com")

/** A colour as CSS takes it, `#rrggbbaa`. */
private fun css(color: Color): String {
    val argb = color.toArgb()
    return "#%06x%02x".format(argb and 0xffffff, (argb ushr 24) and 0xff)
}

private const val START_HEIGHT = 360f

/** A document's height until it reports its own, about a chart's. */
private const val DOCUMENT_START_HEIGHT = 240f

private const val FULL_SCREEN = "Full Screen"
private val CHIP_SIZE = ControlSize.Small
private val CHIP_GAP = 6.dp
