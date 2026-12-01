package app.motile.core

import androidx.compose.runtime.compositionLocalOf

/** Which composer a view is part of: the one of the open thread or draft, or the one of the side chat the right panel shows. Both are the same composer, each writing in its own thread. */
sealed interface ComposerScope {
    data object Main : ComposerScope

    /** The side chat's composer, by its thread's id. */
    data class SideChat(val threadID: String) : ComposerScope
}

val LocalComposerScope = compositionLocalOf<ComposerScope> { ComposerScope.Main }
