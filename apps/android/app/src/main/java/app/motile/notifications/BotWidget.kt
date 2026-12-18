package app.motile.notifications

import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.core.content.res.ResourcesCompat
import androidx.core.net.toUri
import androidx.glance.ColorFilter
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.appwidget.updateAll
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextAlign
import androidx.glance.text.TextStyle
import app.motile.MainActivity
import app.motile.R
import app.motile.core.AlertKind
import app.motile.core.BotColor
import app.motile.core.JSON
import app.motile.core.Preferences
import app.motile.core.PushedAlert
import app.motile.core.ThreadLink
import app.motile.core.json
import app.motile.core.optionalDouble
import app.motile.core.optionalString
import app.motile.core.parseJSONArray
import app.motile.core.string
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.TextSize
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** A bot as the Bot widget shows it and opens its chat, from what the app or a push last told. */
data class KeptBot(
    val serverID: String,
    val serverName: String,
    val botID: String,
    /** The thread its chat is kept in, which a tap opens even before the app has heard of the bot. */
    val chatID: String,
    val name: String,
    val shape: String,
    val color: String,
    /** What it said last, or what it is for before it has said anything. */
    val preview: String = "",
    val lastAt: Double? = null,
    val state: State = State.Idle,
    /** The routine that runs now. */
    val routine: String? = null,
) {
    enum class State(val raw: String) {
        Idle("idle"), Working("working"), NeedsYou("needs_you"), Resting("resting");

        companion object {
            fun of(raw: String?): State = entries.firstOrNull { it.raw == raw } ?: Idle
        }
    }

    /** Stays the same while the bot is renamed or given another face. */
    val id: String get() = "$serverID/$botID"

    val link: ThreadLink get() = ThreadLink(serverID, chatID)

    /** What the bot is up to, or when it last spoke. */
    fun status(now: Long, zone: ZoneId, hour24: Boolean): String = when (state) {
        State.NeedsYou -> "Needs you"
        State.Working -> routine?.let { "Running $it" } ?: "Working"
        State.Resting -> "Resting"
        State.Idle -> lastAt?.let { saidAt(it, now, zone, hour24) } ?: serverName
    }

    /** The bot as an alert of its chat leaves it: what it said, or that it waits for the user. */
    fun hearing(alert: PushedAlert): KeptBot = when {
        alert.kind == AlertKind.Replied || alert.kind == AlertKind.Routine ->
            copy(preview = latestText(alert.body), lastAt = alert.at, state = if (state == State.Resting) state else State.Idle, routine = null)
        alert.kind.waitsForUser -> copy(state = State.NeedsYou)
        else -> this
    }

    val json: JSON get() = json(
        "server_id" to serverID, "server_name" to serverName, "bot_id" to botID, "chat_id" to chatID, "name" to name, "shape" to shape,
        "color" to color, "preview" to preview, "last_at" to lastAt, "state" to state.raw, "routine" to routine,
    )

    companion object {
        /** As much of a reply as the server sends of a bot's latest. */
        private const val LATEST_CHARS = 160

        fun of(json: JSON) = KeptBot(
            json.string("server_id"), json.string("server_name"), json.string("bot_id"), json.string("chat_id"), json.string("name"),
            json.string("shape"), json.string("color"), json.optionalString("preview") ?: "", json.optionalDouble("last_at"),
            State.of(json.optionalString("state")), json.optionalString("routine"),
        )

        /** The start of a reply on one line, as the server cuts a bot's latest. */
        fun latestText(text: String): String {
            val line = text.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
            return if (line.length <= LATEST_CHARS) line else line.take(LATEST_CHARS).trimEnd() + "…"
        }

        /** "9:41 AM" today, then "Yesterday", the day of the week for six days, and then the date. */
        fun saidAt(at: Double, now: Long, zone: ZoneId, hour24: Boolean): String {
            val time = Instant.ofEpochMilli((at * 1000).toLong()).atZone(zone)
            val days = Instant.ofEpochMilli(now).atZone(zone).toLocalDate().toEpochDay() - time.toLocalDate().toEpochDay()
            val pattern = when {
                days <= 0 -> if (hour24) "H:mm" else "h:mm a"
                days == 1L -> return "Yesterday"
                days < 7 -> "EEEE"
                else -> "MMM d"
            }
            return time.format(DateTimeFormatter.ofPattern(pattern, Locale.getDefault()))
        }
    }
}

/** Every server's bots, which the Bot widgets pick from, and the bot each placed widget opens, which the shown widgets follow. */
object KeptBots {
    private const val KEY = "widgetBots"
    private const val CHOSEN_KEY = "botWidgets"

    data class Kept(val bots: List<KeptBot>, val chosen: Map<String, String>) {
        fun bot(widgetID: Int): KeptBot? = chosen[widgetID.toString()]?.let { id -> bots.firstOrNull { it.id == id } }
    }

    private val kept by lazy {
        val bots = parseJSONArray(Preferences.string(KEY))?.mapNotNull { (it as? JsonObject)?.let(KeptBot::of) } ?: emptyList()
        MutableStateFlow(Kept(bots, Preferences.strings(CHOSEN_KEY)))
    }

    /** Reads what was kept the first time it is asked: off the main thread. */
    val state: StateFlow<Kept> get() = kept

    /** Keeps the bots and draws the widgets again, when they changed. Blocks: off the main thread. */
    fun set(context: Context, bots: List<KeptBot>) {
        synchronized(this) {
            if (bots == kept.value.bots) return
            Preferences.set(KEY, JsonArray(bots.map { it.json }).toString())
            kept.update { it.copy(bots = bots) }
        }
        BotWidget.refresh(context)
    }

    /** What an alert of a bot's chat says of the bot, for while the app isn't running. Blocks: off the main thread. */
    fun heard(context: Context, alert: PushedAlert) {
        val botID = alert.botID ?: return
        val bots = synchronized(this) { kept.value.bots.map { if (it.serverID == alert.serverID && it.botID == botID) it.hearing(alert) else it } }
        set(context, bots)
    }

    @Synchronized
    fun choose(widgetID: Int, bot: KeptBot) = setChosen(kept.value.chosen + (widgetID.toString() to bot.id))

    @Synchronized
    fun forget(widgetIDs: IntArray) = setChosen(kept.value.chosen - widgetIDs.map { it.toString() }.toSet())

    private fun setChosen(chosen: Map<String, String>) {
        Preferences.set(CHOSEN_KEY, chosen)
        kept.update { it.copy(chosen = chosen) }
    }
}

/** The "Bot" home screen widget: a bot's face, what it is up to and said last, and a box to write to it. */
class BotWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Exact
    override val previewSizeMode = SizeMode.Responsive(PREVIEW_SIZES)

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val widgetID = GlanceAppWidgetManager(context).getAppWidgetId(id)
        provideContent {
            val kept by KeptBots.state.collectAsState()
            val bot = kept.bot(widgetID)
            val face = remember(bot?.shape) { bot?.let { BotPicture.mask(it.shape, FACE_PIXELS) } }
            BotTile(widgetID, bot, face)
        }
    }

    override suspend fun providePreview(context: Context, widgetCategory: Int) {
        val face = BotPicture.mask(SAMPLE.shape, FACE_PIXELS)
        val bot = SAMPLE.copy(lastAt = System.currentTimeMillis() / 1000.0)
        provideContent { BotTile(AppWidgetManager.INVALID_APPWIDGET_ID, bot, face) }
    }

    companion object {
        private const val FACE_PIXELS = 192
        private val SAMPLE = KeptBot(
            "", "", "", "", "Scout", "cloud", "blue",
            preview = "The deploys went out fine. All three services answer, and the error rate is back to where it was.",
        )

        /** Draws every placed widget again. Blocks: off the main thread. */
        fun refresh(context: Context) {
            runCatching { runBlocking { BotWidget().updateAll(context) } }
        }
    }
}

class BotWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = BotWidget()

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        super.onDeleted(context, appWidgetIds)
        Pushes.later { KeptBots.forget(appWidgetIds) }
    }
}

/** What the system's list of widgets shows them at, as it otherwise would at their smallest: 2 by 2 and 4 by 2. */
internal val PREVIEW_SIZES = setOf(DpSize(180.dp, 180.dp), DpSize(340.dp, 180.dp))

private val PADDING = 14.dp
private val GAP = 8.dp
private val FACE = 34.dp
private val ROW_FACE = 30.dp
private val TINY_FACE = 56.dp
private val NAME_HEIGHT = 20.dp
private val STATUS_HEIGHT = 18.dp
private val LINE = 20.dp
private val BOX = 40.dp
private val SEND = 30.dp
private val ARROW = 16.dp
private const val ARROW_PIXELS = 64
/** Narrower or shorter than these, the widget is the bot's face; shorter than [ROW_HEIGHT], one row. */
private val TINY_WIDTH = 130.dp
private val TINY_HEIGHT = 76.dp
private val ROW_HEIGHT = 130.dp
/** Narrower than this, the box to write in doesn't name the bot, which the widget's top does. */
private val NAMED_BOX_WIDTH = 250.dp

/** The chat in the app, or over the home screen to write to the bot. */
private fun opening(context: Context, bot: KeptBot, compose: Boolean): Intent =
    Intent(Intent.ACTION_VIEW, bot.link.url.toUri(), context, if (compose) BotChatActivity::class.java else MainActivity::class.java)

@Composable
private fun BotTile(widgetID: Int, bot: KeptBot?, face: Bitmap?) {
    val context = LocalContext.current
    val tile = GlanceModifier.fillMaxSize().cornerRadius(Radius.xl).background(widgetColor({ it.background }))
    if (bot == null) {
        val picker = Intent(context, BotWidgetPicker::class.java)
            .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetID)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        Column(tile.padding(PADDING).clickable(actionStartActivity(picker)), verticalAlignment = Alignment.CenterVertically, horizontalAlignment = Alignment.CenterHorizontally) {
            Text("Choose a bot", style = textStyle(TextSize.Sm, { it.mutedForeground }, FontWeight.Medium).copy(textAlign = TextAlign.Center))
        }
        return
    }
    val size = LocalSize.current
    val open = actionStartActivity(opening(context, bot, compose = false))
    val compose = actionStartActivity(opening(context, bot, compose = true))
    val tint = BotColor.of(bot.color) ?: BotColor.Blue
    val status = bot.status(System.currentTimeMillis(), ZoneId.systemDefault(), DateFormat.is24HourFormat(context))
    when {
        size.width < TINY_WIDTH || size.height < TINY_HEIGHT -> Box(tile.padding(PADDING / 2).clickable(open), contentAlignment = Alignment.Center) {
            val named = size.height - PADDING >= TINY_FACE / 2 + GAP + NAME_HEIGHT
            val side = minOf(size.width - PADDING, size.height - PADDING - (if (named) GAP / 2 + NAME_HEIGHT else 0.dp), TINY_FACE)
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Face(face, tint, side, bot.name)
                if (named) {
                    Spacer(GlanceModifier.height(GAP / 2))
                    Text(bot.name, style = textStyle(TextSize.Sm, { it.foreground }, FontWeight.Bold).copy(textAlign = TextAlign.Center), maxLines = 1)
                }
            }
        }
        size.height < ROW_HEIGHT -> Row(tile.padding(PADDING), verticalAlignment = Alignment.CenterVertically) {
            Row(GlanceModifier.defaultWeight().clickable(open), verticalAlignment = Alignment.CenterVertically) {
                Face(face, tint, ROW_FACE, bot.name)
                Spacer(GlanceModifier.width(GAP + 2.dp))
                Column(GlanceModifier.defaultWeight()) {
                    Named(bot)
                    Text(bot.preview.ifEmpty { status }, style = textStyle(TextSize.Sm, { it.mutedForeground }), maxLines = 1)
                }
            }
            Spacer(GlanceModifier.width(GAP))
            Send(GlanceModifier.clickable(compose))
        }
        else -> Column(tile.padding(PADDING)) {
            Column(GlanceModifier.fillMaxWidth().defaultWeight().clickable(open)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Face(face, tint, FACE, bot.name)
                    Spacer(GlanceModifier.width(GAP + 2.dp))
                    Column(GlanceModifier.defaultWeight()) {
                        Named(bot)
                        Text(status, style = textStyle(TextSize.Xs, statusColor(bot.state), FontWeight.Medium), maxLines = 1)
                    }
                }
                val lines = ((size.height - PADDING * 2 - maxOf(FACE, NAME_HEIGHT + STATUS_HEIGHT) - GAP * 2 - BOX) / LINE).toInt()
                if (lines > 0 && bot.preview.isNotEmpty()) {
                    Spacer(GlanceModifier.height(GAP))
                    Text(bot.preview, style = textStyle(TextSize.Sm, { it.foreground }), maxLines = lines)
                }
            }
            Spacer(GlanceModifier.height(GAP))
            val verb = if (bot.state == KeptBot.State.NeedsYou) "Answer" else "Message"
            ChatBox(if (size.width >= NAMED_BOX_WIDTH) "$verb ${bot.name}" else verb, GlanceModifier.clickable(compose))
        }
    }
}

@Composable
private fun Named(bot: KeptBot) {
    Text(bot.name, style = textStyle(TextSize.Md, { it.foreground }, FontWeight.Bold), maxLines = 1)
}

@Composable
private fun Face(face: Bitmap?, tint: BotColor, side: Dp, name: String) {
    val shown = side.coerceAtLeast(0.dp)
    if (face == null) return Spacer(GlanceModifier.size(shown))
    Image(ImageProvider(face), name, GlanceModifier.size(shown), colorFilter = ColorFilter.tint(widgetColor({ tint.color(it) })))
}

/** A box as the composer is, which opens the chat over the home screen with the keyboard up. */
@Composable
private fun ChatBox(placeholder: String, modifier: GlanceModifier) {
    Row(
        modifier.fillMaxWidth().height(BOX).cornerRadius(BOX / 2).background(widgetColor({ it.input })).padding(start = 14.dp, end = (BOX - SEND) / 2),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(placeholder, style = textStyle(TextSize.Sm, { it.mutedForeground }), maxLines = 1, modifier = GlanceModifier.defaultWeight())
        Send(GlanceModifier)
    }
}

/** The composer's button that sends: the box's end, or on its own where there is no room for the box. */
@Composable
private fun Send(modifier: GlanceModifier) {
    val arrow = remember { symbolMask(Symbol.ArrowUp, ARROW_PIXELS) }
    Box(modifier.size(SEND).cornerRadius(SEND / 2).background(widgetColor({ it.primary })), contentAlignment = Alignment.Center) {
        arrow?.let { Image(ImageProvider(it), "Message", GlanceModifier.size(ARROW), colorFilter = ColorFilter.tint(widgetColor({ palette -> palette.primaryForeground }))) }
    }
}

private fun statusColor(state: KeptBot.State): (Palette) -> Color = when (state) {
    KeptBot.State.NeedsYou -> { palette -> palette.warning }
    KeptBot.State.Working -> { palette -> palette.process }
    else -> { palette -> palette.mutedForeground }
}

private fun textStyle(size: TextSize, color: (Palette) -> Color, weight: FontWeight = FontWeight.Normal) =
    TextStyle(color = widgetColor(color), fontSize = widgetSize(size), fontWeight = weight)

/** A symbol in white on nothing, `side` pixels square, for a tint to colour: a widget can't use the symbols' font. */
private fun symbolMask(symbol: Symbol, side: Int): Bitmap? {
    val character = symbol.character ?: return null
    val font = ResourcesCompat.getFont(Platform.context, R.font.lucide) ?: return null
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = font
        textSize = side.toFloat()
        color = android.graphics.Color.WHITE
    }
    val bounds = Rect().also { paint.getTextBounds(character, 0, character.length, it) }
    return Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888).also {
        Canvas(it).drawText(character, side / 2f - bounds.exactCenterX(), side / 2f - bounds.exactCenterY(), paint)
    }
}
