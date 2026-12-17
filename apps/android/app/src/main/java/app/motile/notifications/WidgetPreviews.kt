package app.motile.notifications

import android.appwidget.AppWidgetProviderInfo
import android.content.Context
import android.os.Build
import androidx.collection.intSetOf
import androidx.glance.appwidget.GlanceAppWidgetManager
import app.motile.core.Preferences
import kotlinx.coroutines.runBlocking

/** The pictures the system's list of widgets shows of them, drawn by the widgets themselves, from Android 15. */
object WidgetPreviews {
    private const val KEY = "widgetPreviews"

    /** Sets them once for each install of the app, as Android allows it only a few times an hour. Blocks: off the main thread. */
    fun set(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return
        val installed = runCatching { context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime.toString() }.getOrNull() ?: return
        if (Preferences.string(KEY) == installed) return
        val manager = GlanceAppWidgetManager(context)
        val set = runCatching {
            runBlocking {
                listOf(AgentsWidgetReceiver::class, BotWidgetReceiver::class).all { receiver ->
                    manager.setWidgetPreviews(receiver, intSetOf(AppWidgetProviderInfo.WIDGET_CATEGORY_HOME_SCREEN)) == GlanceAppWidgetManager.SET_WIDGET_PREVIEWS_RESULT_SUCCESS
                }
            }
        }.getOrDefault(false)
        if (set) Preferences.set(KEY, installed)
    }
}
