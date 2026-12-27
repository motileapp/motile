import SwiftUI

#if os(macOS)
/// A new version of the client, where the sidebar ends: the offer, the download as it goes, and
/// the restart that finishes it.
struct AppUpdateRow: View {
    let updater: AppUpdater
    var variant: ButtonVariant = .secondary
    var size: ControlSize = .small

    var body: some View {
        switch updater.state {
        case .idle where updater.checking:
            line("Checking for updates", symbol: .refreshCw, turning: true)
        case .idle:
            EmptyView()
        case .upToDate:
            HStack {
                UpdateLabel.upToDate
                Spacer(minLength: 4)
            }
            .frame(minHeight: ControlSize.small.height)
        case .available(let version):
            line("v\(version) is available", symbol: .circleArrowDown, tint: .themeSuccess) {
                ActionButton("Update", variant: variant, size: size) { updater.install() }
            }
        case .downloading(let version, let fraction):
            VStack(alignment: .leading, spacing: 5) {
                line("Downloading v\(version)", symbol: .circleArrowDown, tint: .themeForeground) {
                    Text("\(Int(fraction * 100))%")
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .monospacedDigit()
                    ActionButton(icon: .x, help: "Cancel the download", size: size) { updater.cancelDownload() }
                }
                ProgressView(value: fraction)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .tint(Color.themeMutedForeground)
            }
        case .installing(let version):
            line("Installing v\(version)", symbol: .circleArrowDown, tint: .themeForeground) { spinner }
        case .ready(let version):
            line("v\(version) is installed", symbol: .circleCheck, tint: .themeSuccess) {
                ActionButton("Restart", size: .small) { updater.relaunch() }
            }
        case .failed(let message):
            VStack(alignment: .leading, spacing: 4) {
                line("The update didn’t work", symbol: .triangleAlert) {
                    ActionButton("Try Again", size: .small, pending: updater.checking) { updater.retry() }
                }
                Text(message)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var spinner: some View {
        Spinner(size: ControlSize.small.symbol)
            .foregroundStyle(Color.themeMutedForeground)
    }

    private func line(_ text: String, symbol: Symbol, turning: Bool = false) -> some View {
        line(text, symbol: symbol, turning: turning) { EmptyView() }
    }

    private func line<Trailing: View>(
        _ text: String, symbol: Symbol, tint: Color = .themeMutedForeground, turning: Bool = false, @ViewBuilder trailing: () -> Trailing
    ) -> some View {
        HStack(spacing: 7) {
            UpdateLabel(text: text, symbol: symbol, tint: tint, turning: turning)
            Spacer(minLength: 4)
            trailing()
        }
        .frame(minHeight: ControlSize.small.height)
    }
}

/// That a newer release is out for the gateway, where the sidebar ends: its settings are seldom
/// open. Motile can't update a gateway the user deployed, so its button says how to. What it says is
/// as the gateway was last seen.
struct GatewayUpdateRow: View {
    @Environment(AppStore.self) private var store
    var size: ControlSize = .small
    @State private var explaining = false

    static func shows(_ store: AppStore) -> Bool {
        store.gateway.exists && store.gateway.behind(store.updater.latest)
    }

    var body: some View {
        let version = "Gateway v\(store.updater.latest ?? "")"
        HStack(spacing: 7) {
            ViewThatFits(in: .horizontal) {
                UpdateLabel(text: "\(version) is available", symbol: .waypoints, tint: .themeSuccess).fixedSize()
                UpdateLabel(text: version, symbol: .waypoints, tint: .themeSuccess).fixedSize()
            }
            Spacer(minLength: 4)
            ActionButton("Update", help: "How to update your gateway", size: size) { explaining = true }
        }
        .frame(minHeight: ControlSize.small.height)
        .modal(isPresented: $explaining) { GatewayUpdateSheet(latest: store.updater.latest ?? "") }
    }
}

#endif

/// What stands at the end of a server's line: the offer to update it, the update as it goes, or
/// `otherwise`. While agents work there, the server restarts once they have finished, or at once
/// with their threads going on after.
struct ServerUpdateStatus<Otherwise: View>: View {
    @Environment(AppStore.self) private var store
    let server: Server
    /// It offers to update the server's agents too, which the Servers settings leave to the Agent Providers page.
    var agents = true
    var variant: ButtonVariant = .secondary
    var size: ControlSize = .small
    /// Room around its button that takes its presses, and around what it says in place of one.
    var margin = EdgeInsets()
    @ViewBuilder let otherwise: () -> Otherwise

    var body: some View {
        status.onChange(of: server.agentReleases) { before, after in
            let done = after.filter { release in
                release.update == nil && before.contains { $0.agent == release.agent && $0.updating }
            }
            guard !done.isEmpty else { return }
            updated = updated.filter { old in !done.contains { $0.agent == old.agent } } + done
            let shown = updated
            DispatchQueue.main.asyncAfter(deadline: .now() + 4) {
                if updated == shown { updated = [] }
            }
        }
    }

    @ViewBuilder private var status: some View {
        if let update = store.serverUpdate(of: server), update.waiting, !update.restarting {
            HStack(spacing: 6) {
                Text("Waiting")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                ActionButton(
                    "Restart Now", help: "Stop the agents on \(server.shortName) and restart it. Their threads continue once it is back.",
                    variant: variant, size: size, margin: margin
                ) {
                    store.update(server, when: .now)
                }
            }
            .tooltip("\(server.shortName) restarts once its agents have finished")
        } else if let update = store.serverUpdate(of: server) {
            HStack(spacing: 6) {
                Text(progress(of: update))
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .monospacedDigit()
                Spinner(size: size.symbol)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            .padding(margin)
        } else if store.hasQueuedUpdate(server) {
            ActionMenu("Queued", help: "\(server.shortName) updates when it's back", variant: variant, size: size, margin: margin) {
                Button("Cancel Update") { store.cancelQueuedUpdate(server) }
            }
        } else if store.canQueueUpdate(server) {
            ActionButton("Update", help: "Update \(server.shortName) when it's back", variant: variant, size: size, margin: margin) {
                store.queueUpdate(server)
            }
        } else if store.isOutdated(server), store.isBusy(server), store.canChooseRestart(server) {
            ActionMenu(
                "Update", help: "Agents are working on \(server.shortName). Update it once they finish, or now: they stop and continue once it is back.",
                variant: variant, size: size, margin: margin
            ) {
                Button("Update When Agents Finish") { store.update(server, when: .idle) }
                Button("Update Now and Auto-Resume Agents") { store.update(server, when: .now) }
            }
        } else if store.isOutdated(server) {
            ActionButton("Update", help: updateHelp, variant: variant, size: size, margin: margin) {
                store.update(server)
            }
        } else if server.state == .clientOutdated {
            ActionButton("Update App", help: server.error, variant: variant, size: size, margin: margin) {
                store.updater.update()
            }
        } else if !agents {
            otherwise()
        } else if case let updating = server.agentReleases.filter(\.updating), let first = updating.first {
            HStack(spacing: 6) {
                fitting(updating.count == 1 ? "\(first.pendingTitle) \(first.agent.name)" : "Updating \(updating.count) agents", or: first.pendingTitle)
                Spinner(size: size.symbol)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            .padding(margin)
            .tooltip(updating.map { "\($0.pendingTitle) \($0.agent.name)" }.joined(separator: "\n"))
        } else if let first = updated.first, server.agentsBehind.isEmpty {
            HStack(spacing: 6) {
                Image(.circleCheck, size: size.symbol)
                    .foregroundStyle(Color.themeSuccess)
                fitting(updated.count == 1 ? "\(first.agent.name) \(first.version.map { "v\($0)" } ?? "updated")" : "\(updated.count) agents updated", or: "Updated")
            }
            .padding(margin)
            .tooltip("New threads use the new versions. Running agents keep theirs until they start again.")
        } else if case let failed = server.agentReleases.filter({ $0.failure != nil }), !failed.isEmpty {
            // What failed is said in full on the Agent Providers page, which tries it again.
            ActionButton(
                "Failed", icon: .triangleAlert, help: failedHelp(failed), variant: variant, size: size, tint: .themeWarning, margin: margin
            ) {
                store.openSettingsFound(SettingsEntry.all.first { $0.id == "agent-accounts" }!)
            }
        } else if !server.agentsBehind.isEmpty, server.state == .connected {
            ActionButton("Update", help: agentsHelp, variant: variant, size: size, margin: margin) {
                for release in server.agentsBehind { store.updateAgent(release.agent, on: server) }
            }
        } else {
            otherwise()
        }
    }

    /// The agents whose updates just finished, said for a moment.
    @State private var updated: [AgentRelease] = []

    /// `text`, or `short` where the line has no room for it.
    private func fitting(_ text: String, or short: String) -> some View {
        ViewThatFits(in: .horizontal) {
            Text(text).fixedSize()
            Text(short).fixedSize()
        }
        .font(.ui(.xs))
        .foregroundStyle(Color.themeMutedForeground)
    }

    private var agentsHelp: String {
        let versions = server.agentsBehind.map { "\($0.agent.name) v\($0.latest ?? "")" }
        return "Update \(ListFormatter.localizedString(byJoining: versions)) on \(server.shortName)"
    }

    private func failedHelp(_ failed: [AgentRelease]) -> String {
        let names = ListFormatter.localizedString(byJoining: failed.map { "\($0.agent.name)'s" })
        return "\(names) \(failed.count == 1 ? "update" : "updates") on \(server.shortName) didn't work. See why in the Agent Providers settings."
    }

    private var updateHelp: String {
        let version = store.updater.latest ?? ""
        guard store.canChooseRestart(server) else { return "Install version \(version) on \(server.shortName). It restarts, and no agent may be working." }
        return "Install version \(version) on \(server.shortName). It restarts once no agent works there."
    }

    private func progress(of update: ServerUpdate) -> String {
        if update.restarting { return "Restarting" }
        guard let fraction = update.fraction else { return "Updating" }
        return "Updating \(Int(fraction * 100))%"
    }
}

/// What an update is at, after its symbol.
struct UpdateLabel: View {
    let text: String
    let symbol: Symbol
    var tint = Color.themeMutedForeground
    var turning = false

    static var upToDate: UpdateLabel { UpdateLabel(text: "Up to date", symbol: .circleCheck, tint: .themeSuccess) }

    var body: some View {
        HStack(spacing: 7) {
            ShelfLineMark { TurningSymbol(symbol: symbol, size: .sm, turning: turning) }
                .foregroundStyle(tint)
            Text(text)
                .font(.ui(.xs, weight: .medium))
                .lineLimit(1)
        }
    }
}
