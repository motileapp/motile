package app.motile.settings

import androidx.compose.ui.text.style.TextOverflow
import app.motile.core.NeededSignIn
import app.motile.platform.Symbol
import app.motile.theme.LocalPalette

/** A row for each sign-in that stopped working, at the top of the settings. Each opens what it signs in to. */
internal fun SettingsGroups.signIns(signIns: List<NeededSignIn>, open: (NeededSignIn) -> Unit) {
    if (signIns.isEmpty()) return
    group("sign-ins") {
        for (signIn in signIns) row {
            SettingsLink({ open(signIn) }) {
                SettingsItem(signIn.title, signIn.detail, truncates = TextOverflow.MiddleEllipsis) {
                    SettingsTile(Symbol.TriangleAlert, LocalPalette.current.warning)
                }
            }
        }
    }
}
