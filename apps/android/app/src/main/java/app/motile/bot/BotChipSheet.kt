package app.motile.bot

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.Selection
import app.motile.core.openBotSettings
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.LocalBarBack
import app.motile.settings.SettingsActionLabel
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPressRow
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol

/** What a bot's sheet says of it: its name and what it is for, how it is, the model and effort it last ran with, its access, its server and its next routine. */
object BotFacts {
    fun details(bot: BotInfo, store: AppStore, palette: Palette): List<Detail> = listOfNotNull(
        Detail("Name", bot.name, Detail.Icon.BotOf(bot)),
        bot.description.takeIf { it.isNotEmpty() }?.let { Detail("Description", it, Detail.Icon.Of(Symbol.Info), isProse = true) },
        Detail("State", state(bot), stateIcon(bot), tone(bot, palette)),
        Detail("Model", store.modelLabel(bot.chat), Detail.Icon.AgentOf(bot.chat.ran.agent)),
        bot.chat.ran.let { store.effort(it.effort, it.model, it.account, it.agent, bot.serverID) }?.let {
            Detail("Reasoning", effortLabel(it), Detail.Icon.Of(effortSymbol(it)))
        },
        Detail("Access", bot.chat.access.label, Detail.Icon.Of(bot.chat.access.symbol)),
        store.server(bot.serverID)?.let { Detail("Server", it.shortName, Detail.Icon.Of(it.icon.symbol)) },
        nextRoutine(bot)?.let { Detail("Next", it, Detail.Icon.Of(Symbol.Repeat)) },
    )

    fun state(bot: BotInfo): String = when {
        bot.isAsleep -> "Resting"
        bot.needsYou -> "Needs you"
        bot.chat.monitoring -> "Monitoring"
        !bot.running -> "Idle"
        else -> "Working"
    }

    private fun stateIcon(bot: BotInfo): Detail.Icon = when {
        bot.isAsleep -> Detail.Icon.Of(Symbol.Moon)
        bot.needsYou -> Detail.Icon.Of(Symbol.Hand)
        bot.chat.monitoring -> Detail.Icon.Of(Symbol.Eye)
        !bot.running -> Detail.Icon.Of(Symbol.Circle)
        else -> Detail.Icon.Of(Symbol.CircleDashed)
    }

    fun tone(bot: BotInfo, palette: Palette): Color? = when {
        bot.needsYou -> palette.warning
        bot.running -> palette.process
        else -> null
    }

    /** "Check the deploys · Today at 9:00": the routine that runs soonest. */
    fun nextRoutine(bot: BotInfo): String? {
        val next = bot.routines.filter { it.nextAt != null && it.nextText != null }.minByOrNull { it.nextAt ?: 0.0 } ?: return null
        val text = next.nextText ?: return null
        return "${next.name} · ${text.removePrefix("Next: ")}"
    }
}

/** Opens the bot's own chat, over a sidebar or a panel that covers it. */
fun AppStore.openChat(bot: BotInfo) {
    chipBotID = null
    show(Selection.Thread(bot.chatID))
    if (Platform.panelCoversThread) rightPanel.isOpen = false
}

/**
 * A bot's sheet, from its chip in a message or its Details, as a model's and a server's chips open theirs: its name with its
 * face, what it is for, what its card says where a pointer rests on it, and the way to its chat and its settings, in the settings'
 * grouped list and as tall as it.
 */
@Composable
fun BotChipSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val details = BotFacts.details(bot, store, palette)
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Bot Details") }
        SettingsList(fits = true) {
            group {
                for (detail in details) row { DetailRow(detail) }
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
