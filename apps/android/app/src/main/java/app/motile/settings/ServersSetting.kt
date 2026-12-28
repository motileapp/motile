package app.motile.settings

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.core.AllServers
import app.motile.core.AppStore
import app.motile.core.Server
import app.motile.theme.LocalPalette
import app.motile.ui.Switch

/** A setting each server has, and all of them at once, those linked later too. `toggle` labels the switch of the only server. */
enum class ServersSetting(
    val id: String,
    val title: String,
    val toggle: String,
    val caption: String,
    val all: (AllServers) -> Boolean,
    val withAll: AllServers.(Boolean) -> AllServers,
    private val has: AppStore.(Server) -> Boolean,
    val isOn: (Server) -> Boolean,
    val set: AppStore.(Server, Boolean) -> Unit,
) {
    AutoUpdate(
        "auto-update", "Update Automatically", "Update automatically",
        "A server installs each new release of Motile and of its providers as it comes out, and restarts once no agent works there.",
        AllServers::autoUpdate, { copy(autoUpdate = it) },
        has = { it.autoUpdate != null }, isOn = { it.autoUpdate == true }, set = { server, on -> setAutoUpdate(on, server) },
    ),
    ContinueAfterLimits(
        "continue-limits", "Continue After Usage Limits", "Continue after usage limits",
        "A thread whose agent reached its usage limit goes on once the limit resets.",
        AllServers::continueAfterLimits, { copy(continueAfterLimits = it) },
        has = { canChooseRestart(it) }, isOn = { it.continueAfterLimits },
        set = { server, on -> setContinueSettings(afterLimits = on, afterRestarts = server.continueAfterRestarts, server = server) },
    ),
    ContinueAfterRestarts(
        "continue-restarts", "Continue After Restarts", "Continue after restarts",
        "When your server comes back from a restart, agents that were working carry on.",
        AllServers::continueAfterRestarts, { copy(continueAfterRestarts = it) },
        has = { canChooseRestart(it) }, isOn = { it.continueAfterRestarts },
        set = { server, on -> setContinueSettings(afterLimits = server.continueAfterLimits, afterRestarts = on, server = server) },
    ),
    PickAccount(
        "pick-account", "Pick the Account for New Threads", "Pick the account for new threads",
        "New threads start on the account with the most room.",
        AllServers::pickAccountForNewThreads, { copy(pickAccountForNewThreads = it) },
        has = { it.keepsAccountSwitching }, isOn = { it.picksAccountForNewThreads },
        set = { server, on -> setAccountSwitching(newThreads = on, atLimits = server.switchesAccountsAtLimits, server = server) },
    ),
    SwitchAccounts(
        "switch-accounts", "Switch Accounts at Usage Limits", "Switch accounts at usage limits",
        "A thread whose account reaches its limit goes on with the account with the most room.",
        AllServers::switchAccountsAtLimits, { copy(switchAccountsAtLimits = it) },
        has = { it.keepsAccountSwitching }, isOn = { it.switchesAccountsAtLimits },
        set = { server, on -> setAccountSwitching(newThreads = server.picksAccountForNewThreads, atLimits = on, server = server) },
    ),
    ComputerUse(
        "computer-use", "Computer Use", "Computer use",
        "Agents can see and use the apps on the server's screen.",
        AllServers::computerUse, { copy(computerUse = it) },
        has = { it.computerUse != null }, isOn = { it.computerUse?.enabled == true }, set = { server, on -> setComputerUse(on, server) },
    ),
    AnswerDialogs(
        "answer-dialogs", "Answer System Dialogs", "Answer system dialogs",
        "With computer use on, agents answer system dialogs themselves.",
        AllServers::answerDialogs, { copy(answerDialogs = it) },
        has = { it.computerUse != null && it.answerDialogs != null }, isOn = { it.answerDialogs == true },
        set = { server, on -> setAnswerDialogs(on, server) },
    ),
    AutoApprove(
        "auto-approve", "Dangerously Auto-Approve", "Dangerously auto-approve",
        "Agents with full access never wait for an approval: your server allows whatever they still ask for. Questions and plans still wait for you.",
        AllServers::autoApprove, { copy(autoApprove = it) },
        has = { it.autoApprove != null }, isOn = { it.autoApprove == true }, set = { server, on -> setAutoApprove(on, server) },
    );

    fun servers(store: AppStore) = store.servers.filter { it.state == Server.State.Connected && store.has(it) }
}

/** The setting's switch for every server, over the page with each server's own. While no server can keep that one, the servers' stand here. */
internal fun SettingsGroups.serversSetting(setting: ServersSetting, store: AppStore, navigator: SettingsNavigator) {
    val servers = setting.servers(store)
    if (servers.isEmpty()) return
    val all = store.allServers
    if (!all.available) return eachServer(setting, servers, store, header = setting.title)
    group(setting.id, header = setting.title, footer = setting.caption) {
        row { SettingsToggle("All servers", setting.all(all)) { store.saveAllServers(setting.withAll(all, it)) } }
        row {
            SettingsLink({ navigator.push(SettingsRoute.Servers(setting)) }) {
                RowText("Servers", Modifier.weight(1f), maxLines = 1)
                RowText("${servers.count(setting.isOn)} of ${servers.size}", color = LocalPalette.current.mutedForeground, maxLines = 1)
            }
        }
    }
}

private fun SettingsGroups.eachServer(setting: ServersSetting, servers: List<Server>, store: AppStore, header: String? = null) {
    if (header != null && setting != ServersSetting.ComputerUse) {
        return toggles(setting.id, header, servers, toggle = setting.toggle, caption = setting.caption, isOn = setting.isOn) { server, on ->
            setting.set(store, server, on)
        }
    }
    group(setting.id, header = header, footer = setting.caption) {
        for (server in servers) {
            val computerUse = server.computerUse.takeIf { setting == ServersSetting.ComputerUse }
            val problem = computerUse?.problem
            row {
                if (problem == null) return@row SettingsToggle(server.name, setting.isOn(server)) { setting.set(store, server, it) }
                SettingsRow {
                    SettingsItem(server.name, problem, lines = Int.MAX_VALUE)
                    Switch(setting.isOn(server), { setting.set(store, server, it) })
                }
            }
            computerUse?.opens?.let { opens -> row { OpenSettingsButton(opens, server, store) } }
        }
    }
}

/** Each server's own switch for the setting. */
@Composable
internal fun ServersSettingPage(setting: ServersSetting) {
    val store = LocalStore.current
    val servers = setting.servers(store)
    SettingsScreen(setting.title) {
        SettingsList { if (servers.isNotEmpty()) eachServer(setting, servers, store) }
    }
}
