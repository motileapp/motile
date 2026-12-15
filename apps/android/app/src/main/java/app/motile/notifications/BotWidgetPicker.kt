package app.motile.notifications

import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.lifecycle.lifecycleScope
import app.motile.chosenAppearance
import app.motile.core.BotColor
import app.motile.core.FaceDrawing
import app.motile.core.Native
import app.motile.core.parseJSON
import app.motile.settings.NOTE_TEXT
import app.motile.settings.RowText
import app.motile.settings.SettingsPressRow
import app.motile.settings.SettingsTiles
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.ui.BotFace
import app.motile.ui.SheetBar
import app.motile.ui.Text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Where a Bot widget, placed or tapped while it has none, is given the bot it opens. */
class BotWidgetPicker : ComponentActivity() {
    private val widgetID by lazy { intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID) }
    private var choosing = false

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setResult(RESULT_CANCELED, result())
        if (widgetID == AppWidgetManager.INVALID_APPWIDGET_ID) return finish()
        setContent { Picker(::choose, ::finish) }
    }

    private fun result() = Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetID)

    private fun choose(bot: KeptBot) {
        if (choosing) return
        choosing = true
        lifecycleScope.launch {
            withContext(Dispatchers.Default) {
                KeptBots.choose(widgetID, bot)
                val glanceID = runCatching { GlanceAppWidgetManager(this@BotWidgetPicker).getGlanceIdBy(widgetID) }.getOrNull()
                glanceID?.let { BotWidget().update(this@BotWidgetPicker, it) }
            }
            setResult(RESULT_OK, result())
            finish()
        }
    }
}

/** The bots with their faces, read off the main thread. */
private class Choices(val bots: List<KeptBot>, val faces: Map<String, FaceDrawing>)

@Composable
private fun Picker(choose: (KeptBot) -> Unit, close: () -> Unit) {
    val dark = chosenAppearance()
    val palette = if (dark) Palette.dark else Palette.light
    val choices by produceState<Choices?>(null) {
        value = withContext(Dispatchers.Default) {
            val bots = KeptBots.state.value.bots
            Choices(bots, bots.map { it.shape }.distinct().associateWith { FaceDrawing.of(parseJSON(Native.botFace(it))) })
        }
    }
    CompositionLocalProvider(LocalPalette provides palette, LocalDark provides dark, LocalForeground provides palette.foreground) {
        Column(Modifier.fillMaxSize().background(palette.background).windowInsetsPadding(WindowInsets.safeDrawing)) {
            SheetBar("Choose a Bot", back = close, closes = true)
            val loaded = choices ?: return@Column
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp)) {
                if (loaded.bots.isEmpty()) {
                    Text("Open Motile once signed in, and your bots show here.", size = NOTE_TEXT, color = palette.mutedForeground)
                    return@Column
                }
                SettingsTiles(loaded.bots.map { bot -> { BotChoice(bot, loaded.faces[bot.shape], choose) } })
            }
        }
    }
}

@Composable
private fun BotChoice(bot: KeptBot, face: FaceDrawing?, choose: (KeptBot) -> Unit) {
    SettingsPressRow({ choose(bot) }) {
        face?.let { BotFace(it, BotColor.of(bot.color) ?: BotColor.Blue, IconSize.Xl) }
        Column(Modifier.weight(1f)) {
            RowText(bot.name, maxLines = 1)
            if (bot.serverName.isNotEmpty()) Text(bot.serverName, size = NOTE_TEXT, color = LocalPalette.current.mutedForeground, maxLines = 1)
        }
    }
}
