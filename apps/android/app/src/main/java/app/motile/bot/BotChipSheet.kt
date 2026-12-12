package app.motile.bot

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.Selection
import app.motile.core.openBotSettings
import app.motile.platform.Symbol
import app.motile.settings.RowText
import app.motile.settings.SettingsActionLabel
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPressRow
import app.motile.settings.SettingsRow
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.BotFace
import app.motile.ui.SheetBar
import app.motile.ui.Text

/** What an @mention's chip of a bot says of it: how it is, its model and its next routine. */
class BotFacts(bot: BotInfo, store: AppStore, palette: Palette) {
    class Row(val label: String, val value: String, val tone: Color)

    val rows: List<Row> = listOfNotNull(
        Row("State", state(bot), tone(bot, palette)),
        Row("Model", store.modelLabel(bot.chat), palette.foreground),
        nextRoutine(bot)?.let { Row("Next", it, palette.foreground) },
    )

    private companion object {
        fun state(bot: BotInfo): String = when {
            bot.isAsleep -> "Asleep"
            bot.needsYou -> "Needs you"
            !bot.running -> "Idle"
            else -> bot.working?.let { "Running $it" } ?: "Working"
        }

        fun tone(bot: BotInfo, palette: Palette): Color = when {
            bot.isAsleep -> palette.mutedForeground
            bot.needsYou -> palette.warning
            bot.running -> palette.process
            else -> palette.foreground
        }

        /** "Check the deploys · today at 9:00": the routine that runs soonest. */
        fun nextRoutine(bot: BotInfo): String? {
            val next = bot.routines.filter { it.nextAt != null && it.nextText != null }.minByOrNull { it.nextAt ?: 0.0 } ?: return null
            val text = next.nextText ?: return null
            return "${next.name} · ${text.removePrefix("Next: ")}"
        }
    }
}

/** Opens the bot's own chat from its chip. */
fun AppStore.openChat(bot: BotInfo) {
    chipBotID = null
    select(Selection.Thread(bot.chatID))
}

/**
 * A bot's sheet, from its chip in a message: its face and name in its colour in the bar, what it is
 * for under them, how it is, and the way to its chat and its settings, as tall as what it shows.
 */
@Composable
fun BotChipSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val facts = BotFacts(bot, store, palette)
    Column(Modifier.fillMaxWidth()) {
        SheetBar(bot.name, titleColor = bot.color.color(Theme.colors), leading = { BotFace(bot, IconSize.Xxl, moving = true) })
        if (bot.description.isNotEmpty()) {
            Text(bot.description, Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp), size = TextSize.Md, color = palette.mutedForeground)
        }
        SettingsList(spacing = 24.dp, fits = true) {
            group {
                for (fact in facts.rows) row {
                    SettingsRow {
                        RowText(fact.label, maxLines = 1)
                        Text(fact.value, Modifier.weight(1f), size = TextSize.Md, color = fact.tone, maxLines = 1, align = TextAlign.End)
                    }
                }
            }
            group {
                row { SettingsPressRow({ store.openChat(bot) }) { SettingsActionLabel("Open Chat", Symbol.MessageSquare) } }
                row {
                    SettingsPressRow({
                        store.chipBotID = null
                        store.openBotSettings(bot)
                    }) { SettingsActionLabel("Bot Settings", Symbol.Settings) }
                }
            }
        }
    }
}
