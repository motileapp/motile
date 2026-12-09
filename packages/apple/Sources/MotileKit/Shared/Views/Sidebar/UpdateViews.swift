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

#endif

/// What stands at the end of a server's line: the offer to update it, the update as it goes, or
/// `otherwise`. A server whose update stops nothing just updates; one whose update restarts it,
/// while agents work there, restarts once they have finished, or at once with their threads going
/// on after.
struct ServerUpdateStatus<Otherwise: View>: View {
    @Environment(AppStore.self) private var store
    let server: Server
    var variant: ButtonVariant = .secondary
    var size: ControlSize = .small
    /// Room around its button that takes its presses, and around what it says in place of one.
    var margin = EdgeInsets()
    @ViewBuilder let otherwise: () -> Otherwise

    var body: some View {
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
        } else if store.offersUpdate(server), store.asksWhenToUpdate(server) {
            ActionMenu(
                "Update", help: "Agents are working on \(server.shortName). Update it once they finish, or now: they stop and continue once it is back.",
                variant: variant, size: size, margin: margin
            ) {
                Button("Update when agents finish") { store.update(server, when: .idle) }
                Button("Update now and auto-resume agents") { store.update(server, when: .now) }
            }
        } else if store.offersUpdate(server) {
            ActionButton("Update", help: updateHelp, variant: variant, size: size, margin: margin) {
                store.update(server)
            }
        } else if server.state == .clientOutdated {
            ActionButton("Update App", help: server.error, variant: variant, size: size, margin: margin) {
                store.updater.update()
            }
        } else {
            otherwise()
        }
    }

    private var updateHelp: String {
        let version = store.updater.latest ?? ""
        if server.updatesInPlace { return "Install version \(version) on \(server.shortName). Its agents keep working." }
        guard store.canChooseRestart(server) else { return "Install version \(version) on \(server.shortName). It restarts, and no agent may be working." }
        return "Install version \(version) on \(server.shortName). It restarts once no agent works there."
    }

    private func progress(of update: ServerUpdate) -> String {
        if update.restarting { return server.updatesInPlace ? "Updating" : "Restarting" }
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
