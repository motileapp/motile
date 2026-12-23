package app.motile.sidebar

import android.text.format.DateFormat
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AccountPreferences
import app.motile.core.AppStore
import app.motile.core.CustomSnooze
import app.motile.core.JSON
import app.motile.core.Native
import app.motile.core.PanelPage
import app.motile.core.SettingsSection
import app.motile.core.double
import app.motile.core.json
import app.motile.core.obj
import app.motile.core.objects
import app.motile.core.optionalDouble
import app.motile.core.optionalString
import app.motile.core.parseJSON
import app.motile.core.string
import app.motile.settings.RowText
import app.motile.settings.SettingsBottomButton
import app.motile.settings.SettingsRow
import app.motile.settings.SettingsTiles
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.Calendar
import app.motile.ui.MenuBuilder
import app.motile.ui.Text
import app.motile.ui.TimeField
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.format.TextStyle
import java.util.Locale
import kotlinx.serialization.json.JsonArray

/**
 * A choice as a snooze menu offers it now. `choice` is when it ends whenever it is picked, as the core
 * reads and keeps it: its `kind`, with its `hours` or the time of day it is `at`.
 */
data class SnoozePreset(val label: String, val until: Double, val shows: String, val choice: JSON) {
    /** "In 1 Hour", "Tomorrow (9:00 AM)", "Next Week (Mon 9:00 AM)". */
    val title: String
        get() {
            val date = Instant.ofEpochMilli((until * 1000).toLong()).atZone(ZoneId.systemDefault())
            val time = date.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
            return when (shows) {
                "nothing" -> label
                "weekday" -> "$label (${date.dayOfWeek.getDisplayName(TextStyle.SHORT, Locale.getDefault())} $time)"
                else -> "$label ($time)"
            }
        }
}

/** The times of day the menus' days wake at, which the settings change. */
data class SnoozeTimes(val tomorrow: LocalTime, val nextWeek: LocalTime) {
    companion object {
        const val CAPTION = "The time of day a snoozed thread wakes, on every device."
    }
}

/** A time to snooze until, as the picker lists it for what is written. */
data class SnoozeSuggestion(val title: String, val until: Double) {
    /** "Wed, Dec 30, 9:00 AM", with its year when that isn't this one. */
    val moment: String
        get() {
            val date = Instant.ofEpochMilli((until * 1000).toLong()).atZone(ZoneId.systemDefault())
            val locale = Locale.getDefault()
            val pattern = DateFormat.getBestDateTimePattern(locale, if (date.year == LocalDate.now().year) "EEEMMMd" else "EEEyMMMd")
            return "${date.format(DateTimeFormatter.ofPattern(pattern, locale))}, ${date.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))}"
        }
}

object Snooze {
    /** When a choice ends if it is picked now, as "In 1 Hour" means an hour from the tap. */
    fun until(choice: JSON): Double? = ask("type" to "until", "choice" to choice)?.optionalDouble("until")

    /** When a snooze written as a day and a time ends, or why it can't. */
    fun custom(day: LocalDate, time: String): Result<Double> {
        val answer = ask("type" to "custom", "day" to day.toString(), "time" to time)
        val until = answer?.optionalDouble("until") ?: return Result.failure(IllegalArgumentException(answer?.optionalString("error") ?: "Pick a time."))
        return Result.success(until)
    }

    /** The times the user keeps, or Motile's own for those they don't. */
    internal fun times(kept: Any?): SnoozeTimes {
        val answer = ask("type" to "times", "times" to kept) ?: json()
        fun time(name: String) = answer.optionalString(name)?.let(LocalTime::parse) ?: LocalTime.of(9, 0)
        return SnoozeTimes(time("tomorrow"), time("next_week"))
    }

    internal fun ask(vararg question: Pair<String, Any?>) = parseJSON(Native.snooze(json(*question).toString()))
}

private val AppStore.keptSnoozeTimes get() = preferences.values[AccountPreferences.SNOOZE_TIMES]

/** What a snooze menu offers now, in the sections it draws. */
val AppStore.snoozeMenu: List<List<SnoozePreset>>
    get() {
        val answer = Snooze.ask("type" to "menu", "times" to keptSnoozeTimes)
        val sections = answer?.get("sections") as? JsonArray ?: return emptyList()
        return sections.map { section ->
            (section as JsonArray).mapNotNull { it as? JSON }.map { SnoozePreset(it.string("label"), it.double("until"), it.string("shows"), it.obj("choice") ?: json()) }
        }
    }

/** What the picker lists for what is written: nothing when it can't be read. */
fun AppStore.snoozeSuggestions(text: String): List<SnoozeSuggestion> {
    val answer = Snooze.ask("type" to "suggestions", "text" to text, "times" to keptSnoozeTimes) ?: return emptyList()
    return answer.objects("suggestions").map { SnoozeSuggestion(it.string("title"), it.double("until")) }
}

var AppStore.snoozeTimes: SnoozeTimes
    get() = Snooze.times(keptSnoozeTimes)
    set(new) = preferences.set(AccountPreferences.SNOOZE_TIMES, json("tomorrow" to new.tomorrow.toString(), "next_week" to new.nextWeek.toString()))

/** Whether the times are other than Motile's own. */
val AppStore.snoozeTimesChanged: Boolean
    get() = snoozeTimes != Snooze.times(null)

fun AppStore.resetSnoozeTimes() = preferences.set(AccountPreferences.SNOOZE_TIMES, null)

/** The times to snooze threads until, read when the menu opens, and the ways to pick another and to change their times. */
fun MenuBuilder.snoozeItems(store: AppStore, threadIDs: List<String>, fromSidebar: Boolean) {
    for (presets in store.snoozeMenu) {
        for (preset in presets) item(preset.title) { Snooze.until(preset.choice)?.let { store.snooze(threadIDs, it, fromSidebar) } }
        divider()
    }
    item("Custom") { store.openPanel(PanelPage.Snooze(CustomSnooze(threadIDs, fromSidebar))) }
    item("Edit") { store.openSettingsLit(SettingsSection.General, "snooze") }
}

/** Snoozes threads until a day and a time picked from a calendar: a page of the command panel. */
@Composable
fun SnoozeDatePage(snooze: CustomSnooze) {
    val store = LocalStore.current
    var day by remember { mutableStateOf(LocalDate.now().plusDays(1)) }
    var time by remember { mutableStateOf(LocalTime.of(9, 0)) }
    var error by remember { mutableStateOf<String?>(null) }
    fun submit() {
        Snooze.custom(day, time.toString())
            .onSuccess { until ->
                store.snooze(snooze.threadIDs, until, snooze.fromSidebar)
                store.closePanel()
            }
            .onFailure { error = it.message }
    }
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            Calendar(day, onPick = {
                day = it
                error = null
            }, min = LocalDate.now())
            Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp)) {
                SettingsTiles(listOf {
                    SettingsRow {
                        RowText("Time", Modifier.weight(1f))
                        TimeField(time, onPick = {
                            time = it
                            error = null
                        })
                    }
                })
                error?.let { Text(it, Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp), size = TextSize.Xs, color = Theme.colors.destructive) }
            }
        }
        SettingsBottomButton("Snooze", onClick = ::submit)
    }
}
