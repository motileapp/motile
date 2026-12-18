package app.motile

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import android.view.ViewTreeObserver
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.Lifecycle
import app.motile.core.SignInSession
import app.motile.core.ThreadLink
import app.motile.core.chatLink
import app.motile.layout.dropHeldShortcut
import app.motile.notifications.AlertNotifications
import app.motile.panel.PanelTab
import app.motile.platform.Platform

/**
 * The one activity. The dev scripts start a development build with the variables the Apple
 * clients read from their environment, as extras: `MOTILE_AUTH_URL`, `MOTILE_LOCAL`,
 * `MOTILE_SERVER_ADDR`, `MOTILE_SERVER_ADDRS`, `MOTILE_DEMO_SIGN_IN`, `MOTILE_DEMO_SCRIPT`, `MOTILE_RELEASES_URL` and `MOTILE_DICTATION_INPUT`.
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val application = application as MotileApplication
        if (!application.started) {
            // A phone opens on the thread, not on the panel that was open last time.
            if (Platform.panelCoversThread) application.store.rightPanel.isOpen = false
            // Only a development build takes them: any app can start this one with extras.
            val environment = if (!BuildConfig.DEBUG) emptyMap()
            else ENVIRONMENT.mapNotNull { name -> intent.getStringExtra(name)?.let { name to it } }.toMap()
            application.start(environment)
            DemoDriver.startIfRequested(application.store, environment)
        }
        // A restored activity, or one opened again from the recent apps, comes back with the address it was first
        // opened with, which was followed then: following it again would leave the thread the user went to since.
        val fresh = savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0
        if (fresh) opened(intent)
        if (BuildConfig.DEBUG) DemoHooks.touch = { window.decorView.dispatchTouchEvent(it) }
        setContent { Root(application.store) }
        holdFirstFrame()
    }

    /**
     * Keeps the window as it starts until the thread it opens on can show with its messages, for at most [FIRST_FRAME_WAIT], so that a
     * widget or a notification opens on its thread, not on the one open before it, and not on an empty one.
     */
    private fun holdFirstFrame() {
        val content = findViewById<View>(android.R.id.content)
        val started = SystemClock.uptimeMillis()
        content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (!(application as MotileApplication).store.opensWhole && SystemClock.uptimeMillis() - started < FIRST_FRAME_WAIT) return false
                content.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        })
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened(intent)
    }

    override fun onResume() {
        super.onResume()
        SignInSession.resumed()
        engagement.resumed(true)
        AlertNotifications.cancelAll(this)
    }

    override fun onPause() {
        super.onPause()
        engagement.resumed(false)
    }

    override fun onTopResumedActivityChanged(isTopResumedActivity: Boolean) {
        super.onTopResumedActivityChanged(isTopResumedActivity)
        engagement.topResumed(isTopResumedActivity)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        engagement.activityFocused(hasFocus)
        if (!hasFocus) (application as MotileApplication).store.dropHeldShortcut()
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        if (isInPictureInPictureMode) return
        val store = (application as MotileApplication).store
        store.screen.pictureInPicture = null
        if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) store.rightPanel.open(PanelTab.Screen)
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        engagement.interacted()
    }

    private val engagement get() = (application as MotileApplication).store.engagement

    /**
     * A `motile://` address: a thread a notification or the widget opens, or where the browser was
     * sent back to, after a sign-in, connecting Linear or Ricrac, or signing an MCP server in.
     */
    private fun opened(intent: Intent) {
        val data = intent.data ?: return
        if (data.scheme != "motile") return
        val store = (application as MotileApplication).store
        val thread = store.chatLink(data.toString()) ?: ThreadLink.of(data.toString())
        if (thread != null) return store.openThread(thread, compose = data.getBooleanQueryParameter(ThreadLink.COMPOSE, false))
        SignInSession.opened(data.toString())
    }

    companion object {
        private const val FIRST_FRAME_WAIT = 1000L
        private val ENVIRONMENT = listOf(
            "MOTILE_AUTH_URL", "MOTILE_LOCAL", "MOTILE_SERVER_ADDR", "MOTILE_SERVER_ADDRS", "MOTILE_DATA_DIR", "MOTILE_DEMO",
            "MOTILE_DEMO_SIGN_IN", "MOTILE_DEMO_SCRIPT", "MOTILE_RELEASES_URL", "MOTILE_DICTATION_INPUT",
        )
    }
}
