package app.motile.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * The keys of every list that drops from a control, as Base UI's menus and comboboxes have them:
 * the arrows move one highlight that wraps round and skips what is off, Home and End go to the
 * ends, letters typed find a row, Enter picks, Esc closes, and → and ← go into and out of a
 * submenu or the next column. It holds no rows, only which one is lit, so a view drives it with
 * its rows each time. `fixtures/navigator.json` holds it to what the Rust and Swift ones do.
 */
class Navigator {
    var highlighted by mutableStateOf<Int?>(null)
        private set
    private var typed = ""
    private var typedAt: Long? = null
    private var typedFrom: Int? = null

    fun isHighlighted(index: Int): Boolean = highlighted == index

    /** Starts on the row that is chosen, or the first when the keys opened it, or none, as a click opens a menu with nothing lit until the first arrow. */
    fun open(items: List<NavItem>, chosen: Int?, fromKeys: Boolean) {
        typed = ""
        typedAt = null
        typedFrom = null
        val usable = chosen?.takeIf { items.getOrNull(it)?.enabled == true }
        highlighted = usable ?: if (fromKeys) first(items) else null
    }

    fun set(index: Int?) {
        highlighted = index
        typed = ""
        typedAt = null
    }

    /** Lights the first row, as a search does with what it finds. */
    fun highlightFirst(items: List<NavItem>) = set(first(items))

    /** Lets go of a row that is gone or off now that the rows changed. */
    fun fit(items: List<NavItem>) {
        val index = highlighted ?: return
        if (items.getOrNull(index)?.enabled != true) highlighted = null
    }

    /** The pointer lights the row it is over, which the keys go on from. */
    fun hover(index: Int, items: List<NavItem>) {
        if (items.getOrNull(index)?.enabled == true) highlighted = index
    }

    /** The pointer left the row: nothing is lit, as in Base UI's menus. */
    fun leave(index: Int) {
        if (highlighted == index) highlighted = null
    }

    fun key(key: NavKey, items: List<NavItem>, mode: NavMode, now: Long = System.nanoTime()): NavOutcome {
        val searching = mode is NavMode.Search
        val typing = typed.isNotEmpty() && typedAt?.let { now - it <= TYPING_PAUSE } == true
        return when (key) {
            NavKey.Up -> step(items, forward = false)
            NavKey.Down -> step(items, forward = true)
            NavKey.Home, NavKey.End -> {
                if (mode is NavMode.Search && !mode.empty) return NavOutcome.Ignored
                go(if (key == NavKey.Home) first(items) else last(items))
            }
            NavKey.Enter -> activate()
            NavKey.Space -> when {
                searching -> NavOutcome.Ignored
                typing -> typeSelect(" ", items, now)
                else -> activate()
            }
            NavKey.Escape, NavKey.Tab -> NavOutcome.Close
            NavKey.Right -> if (mode is NavMode.Search && !mode.atEnd) NavOutcome.Ignored else NavOutcome.Into
            NavKey.Left -> if (mode is NavMode.Search && !mode.atStart) NavOutcome.Ignored else NavOutcome.Out
            is NavKey.Char -> if (searching) NavOutcome.Ignored else typeSelect(key.typed, items, now)
        }
    }

    private fun activate(): NavOutcome = highlighted?.let { NavOutcome.Activate(it) } ?: NavOutcome.Ignored

    private fun go(index: Int?): NavOutcome {
        if (index == null) return NavOutcome.Ignored
        set(index)
        return NavOutcome.Moved
    }

    private fun step(items: List<NavItem>, forward: Boolean): NavOutcome {
        val enabled = enabled(items)
        if (enabled.isEmpty()) return NavOutcome.Ignored
        val at = highlighted?.let { enabled.indexOf(it) }?.takeIf { it >= 0 }
        val next = when {
            at == null -> if (forward) 0 else enabled.lastIndex
            forward -> (at + 1) % enabled.size
            else -> (at + enabled.size - 1) % enabled.size
        }
        return go(enabled[next])
    }

    /** Lights the row that starts with what was typed, from the one after the row lit when the typing began. The same letter typed again goes on to the next row with it. */
    private fun typeSelect(letters: String, items: List<NavItem>, now: Long): NavOutcome {
        if (typedAt?.let { now - it > TYPING_PAUSE } != false) {
            typed = ""
            typedFrom = highlighted
        }
        typed += letters.lowercase()
        typedAt = now
        val repeated = typed.firstOrNull()?.takeIf { first -> typed.all { it == first } }?.toString()
        val found = startingWith(items, typed, typedFrom) ?: repeated?.let { startingWith(items, it, highlighted) } ?: return NavOutcome.Ignored
        highlighted = found
        return NavOutcome.Moved
    }

    private companion object {
        /** How long typed letters keep adding up to one search. */
        const val TYPING_PAUSE = 500_000_000L
    }
}

/** A row as the keys see it: the words typing finds it by, and whether it can be picked. */
data class NavItem(val label: String, val enabled: Boolean = true)

sealed interface NavKey {
    data object Up : NavKey
    data object Down : NavKey
    data object Home : NavKey
    data object End : NavKey
    data object Enter : NavKey
    data object Space : NavKey
    data object Escape : NavKey
    data object Tab : NavKey
    data object Left : NavKey
    data object Right : NavKey
    data class Char(val typed: String) : NavKey
}

/**
 * Who has the keys: the list itself, which finds rows by the letters typed, or a search field over
 * it, which types them and gives the list only the arrows, Enter and Esc. → and ← leave the field
 * only from the end and the start of what it holds.
 */
sealed interface NavMode {
    data object Menu : NavMode
    data class Search(val atStart: Boolean, val atEnd: Boolean, val empty: Boolean) : NavMode
}

sealed interface NavOutcome {
    /** The highlight moved by the keys, to be scrolled into sight. */
    data object Moved : NavOutcome
    /** The row was picked. Whether the list closes is the view's to say: a check stays open. */
    data class Activate(val index: Int) : NavOutcome
    data object Close : NavOutcome
    /** → on the row: into its submenu, or on to the next column. */
    data object Into : NavOutcome
    /** ←: out of the submenu, or back to the column before. */
    data object Out : NavOutcome
    data object Ignored : NavOutcome
}

private fun enabled(items: List<NavItem>): List<Int> = items.indices.filter { items[it].enabled }

private fun first(items: List<NavItem>): Int? = items.indexOfFirst { it.enabled }.takeIf { it >= 0 }

private fun last(items: List<NavItem>): Int? = items.indexOfLast { it.enabled }.takeIf { it >= 0 }

/** The first row that can be picked after `after`, going round, whose label starts with `typed`. */
private fun startingWith(items: List<NavItem>, typed: String, after: Int?): Int? {
    val enabled = enabled(items)
    val start = after?.let { enabled.indexOf(it) }?.takeIf { it >= 0 }?.plus(1) ?: 0
    val from = start.coerceAtMost(enabled.size)
    return (enabled.drop(from) + enabled.take(from)).firstOrNull { items[it].label.lowercase().startsWith(typed) }
}
