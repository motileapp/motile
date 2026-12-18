package app.motile

import android.app.Application
import app.motile.core.AppStore
import app.motile.core.Appearance
import app.motile.core.Preferences
import app.motile.core.ScreenCredentials
import app.motile.notifications.Pushes
import app.motile.notifications.WidgetPreviews
import app.motile.platform.Platform

/** The process: the store lives as long as it does, whatever the activity goes through. */
class MotileApplication : Application() {
    lateinit var store: AppStore
        private set
    var started = false
        private set

    override fun onCreate() {
        super.onCreate()
        Platform.start(this)
        Preferences.start(this)
        ScreenCredentials.start(this)
        Appearance.load()
        store = AppStore(this)
        Pushes.later { WidgetPreviews.set(this) }
    }

    /** Starts the core once, from whichever activity opens first. */
    fun start(environment: Map<String, String> = emptyMap()) {
        if (started) return
        started = true
        store.start(environment)
    }
}
