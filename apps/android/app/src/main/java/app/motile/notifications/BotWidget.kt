package app.motile.notifications

import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.unit.dp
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
import androidx.glance.layout.Column
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextAlign
import androidx.glance.text.TextStyle
import app.motile.MainActivity
import app.motile.core.BotColor
import app.motile.core.JSON
import app.motile.core.Preferences
import app.motile.core.ThreadLink
import app.motile.core.json
import app.motile.core.parseJSONArray
import app.motile.core.string
import app.motile.theme.Radius
import app.motile.theme.TextSize
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** A bot as the Bot widget shows it and opens its chat, from what the app last kept. */
data class KeptBot(
    val serverID: String,
    val serverName: String,
    val botID: String,
    /** The thread its chat is kept in, which a tap opens even before the app has heard of the bot. */
    val chatID: String,
    val name: String,
    val shape: String,
    val color: String,
) {
    /** Stays the same while the bot is renamed or given another face. */
    val id: String get() = "$serverID/$botID"

    val link: ThreadLink get() = ThreadLink(serverID, chatID)

    val json: JSON get() = json(
        "server_id" to serverID, "server_name" to serverName, "bot_id" to botID, "chat_id" to chatID, "name" to name, "shape" to shape,
        "color" to color,
    )

    companion object {
        fun of(json: JSON) = KeptBot(
            json.string("server_id"), json.string("server_name"), json.string("bot_id"), json.string("chat_id"), json.string("name"),
            json.string("shape"), json.string("color"),
        )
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

    @Synchronized
    fun choose(widgetID: Int, bot: KeptBot) = setChosen(kept.value.chosen + (widgetID.toString() to bot.id))

    @Synchronized
    fun forget(widgetIDs: IntArray) = setChosen(kept.value.chosen - widgetIDs.map { it.toString() }.toSet())

    private fun setChosen(chosen: Map<String, String>) {
        Preferences.set(CHOSEN_KEY, chosen)
        kept.update { it.copy(chosen = chosen) }
    }
}

/** The "Bot" home screen widget: one bot's face and name, which opens its chat. */
class BotWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Exact

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val widgetID = GlanceAppWidgetManager(context).getAppWidgetId(id)
        provideContent {
            val kept by KeptBots.state.collectAsState()
            val bot = kept.bot(widgetID)
            val face = remember(bot?.shape) { bot?.let { BotPicture.mask(it.shape, FACE_PIXELS) } }
            BotTile(widgetID, bot, face)
        }
    }

    companion object {
        private const val FACE_PIXELS = 192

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

private val PADDING = 10.dp
private val GAP = 6.dp
private val NAME_HEIGHT = 22.dp
private val SERVER_HEIGHT = 16.dp
private val MIN_FACE = 24.dp
private val MAX_FACE = 64.dp

@Composable
private fun BotTile(widgetID: Int, bot: KeptBot?, face: Bitmap?) {
    val context = LocalContext.current
    val tile = GlanceModifier.fillMaxSize().cornerRadius(Radius.xl).background(widgetColor({ it.background })).padding(PADDING)
    if (bot == null) {
        val picker = Intent(context, BotWidgetPicker::class.java)
            .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetID)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        Column(tile.clickable(actionStartActivity(picker)), verticalAlignment = Alignment.CenterVertically, horizontalAlignment = Alignment.CenterHorizontally) {
            val style = TextStyle(color = widgetColor({ it.mutedForeground }), fontSize = widgetSize(TextSize.Sm), fontWeight = FontWeight.Medium, textAlign = TextAlign.Center)
            Text("Choose a bot", style = style)
        }
        return
    }
    val size = LocalSize.current
    val (width, height) = size.width - PADDING * 2 to size.height - PADDING * 2
    val named = face == null || height >= MIN_FACE + GAP + NAME_HEIGHT
    val showsServer = bot.serverName.isNotEmpty() && height >= MIN_FACE * 2 + GAP + NAME_HEIGHT + SERVER_HEIGHT
    val text = (if (named) GAP + NAME_HEIGHT else 0.dp) + (if (showsServer) SERVER_HEIGHT else 0.dp)
    val faceSide = minOf(width, height - text, MAX_FACE)
    val opening = Intent(Intent.ACTION_VIEW, bot.link.url.toUri(), context, MainActivity::class.java)
    Column(tile.clickable(actionStartActivity(opening)), verticalAlignment = Alignment.CenterVertically, horizontalAlignment = Alignment.CenterHorizontally) {
        if (face != null && faceSide > 0.dp) {
            val tint = BotColor.of(bot.color) ?: BotColor.Blue
            Image(ImageProvider(face), bot.name, GlanceModifier.size(faceSide), colorFilter = ColorFilter.tint(widgetColor({ tint.color(it) })))
            if (named) Spacer(GlanceModifier.height(GAP))
        }
        if (named) {
            val style = TextStyle(color = widgetColor({ it.foreground }), fontSize = widgetSize(TextSize.Md), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            Text(bot.name, style = style, maxLines = 1)
        }
        if (showsServer) {
            val style = TextStyle(color = widgetColor({ it.mutedForeground }), fontSize = widgetSize(TextSize.Xs), textAlign = TextAlign.Center)
            Text(bot.serverName, style = style, maxLines = 1)
        }
    }
}
