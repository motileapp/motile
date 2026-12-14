package app.motile.core

import android.os.Handler
import android.os.SystemClock

/** A wait that stops while it is held and goes on with what it had left, as a toast's does while a finger is on it. */
class Countdown(private val handler: Handler) {
    private var fire: (() -> Unit)? = null
    private var left = 0L
    private var startedAt: Long? = null
    private var held = false
    private val run = Runnable {
        val fire = fire
        this.fire = null
        startedAt = null
        fire?.invoke()
    }

    fun start(millis: Long, fire: () -> Unit) {
        cancel()
        left = millis
        this.fire = fire
        if (!held) go()
    }

    fun cancel() {
        handler.removeCallbacks(run)
        fire = null
        startedAt = null
    }

    fun hold(hold: Boolean) {
        if (hold == held) return
        held = hold
        if (!hold) return go()
        val started = startedAt ?: return
        handler.removeCallbacks(run)
        left -= SystemClock.uptimeMillis() - started
        startedAt = null
    }

    private fun go() {
        if (fire == null || startedAt != null) return
        startedAt = SystemClock.uptimeMillis()
        handler.postDelayed(run, left.coerceAtLeast(0))
    }
}
