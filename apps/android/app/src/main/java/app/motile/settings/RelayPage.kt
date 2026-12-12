package app.motile.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.motile.LocalStore

/** The iroh relay every device of the account uses, to set up, change or clear. */
@Composable
fun RelayPage() {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    var address by remember { mutableStateOf(store.account.relay ?: "") }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    fun save() {
        saving = true
        error = null
        store.setRelay(address.trim().ifEmpty { null }) { failure ->
            saving = false
            error = failure
            if (failure == null) navigator.pop()
        }
    }

    SettingsScreen("Relay") {
        Column(Modifier.fillMaxSize()) {
            SettingsList(Modifier.weight(1f), fadesEdges = true) {
                group(
                    footer = "Every device of your account uses this iroh relay in place of Motile's. Leave it empty to go back to it.",
                    failure = error,
                ) {
                    row {
                        SettingsField(
                            "https://relay.example.com", address, { address = it }, monospaced = true, keyboardOptions = urlKeyboard,
                            onSubmit = ::save, ready = !saving,
                        )
                    }
                }
            }
            SettingsBottomButton("Save", pending = saving, onClick = ::save)
        }
    }
}
