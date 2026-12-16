import SwiftUI

/// The one command that turns a machine into a server. Shown when the account has no server yet,
/// and as a sheet when adding another, centred in it on iOS.
struct ConnectServerView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let isFirst: Bool
    @State private var system = ServerSystem.unix

    private var centred: Bool {
        #if os(iOS)
        true
        #else
        isFirst
        #endif
    }

    var body: some View {
        VStack(spacing: 0) {
            if centred { Spacer() }
            Image(.server, size: .display)
                .foregroundStyle(Color.themePrimary)
                .frame(width: 56, height: 56)
                .background(Color.themePrimary.wash(), in: RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
                .padding(.top, centred ? 0 : 32)
            Text(isFirst ? "Connect Your First Server" : "Run This on Your Server")
                .font(.ui(.xxl, weight: .semibold))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
                .padding(.top, 18)
            Text("Run the command below on the server that will run your agents")
                .font(.ui(.md))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
                .lineSpacing(3)
                .frame(maxWidth: 480)
                .padding(.horizontal, 24)
                .padding(.top, 8)

            let offersWindows = store.enrollToken.map { $0.windows != nil } ?? true
            if offersWindows {
                Segmented(ServerSystem.allCases.map { ($0.label, $0) }, selection: $system)
                    .padding(.top, 22)
            }

            let install = store.enrollToken?.install(on: system)
            CommandBox(command: install?.command, spans: install?.spans ?? [])
                .frame(maxWidth: 560)
                .padding(.top, offersWindows ? 14 : 26)

            TimelineView(.periodic(from: Time.nextSecond, by: 1)) { context in
                status(at: context.date)
            }
            .padding(.top, 22)

            if isFirst {
                Spacer()
                lift
                HStack(spacing: 0) {
                    Text("Signed in as \(store.account.email)")
                    ActionButton("Sign Out", variant: .link, size: .small) { store.signOut() }
                }
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedStrongerForeground)
                .padding(.bottom, 20)
            } else if centred {
                Spacer()
                lift
            } else {
                ActionButton("Done") { close() }
                    .keyboardShortcut(.cancelAction)
                    .padding(.vertical, 26)
            }
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, maxHeight: centred ? .infinity : nil)
        .background {
            if centred { Color.themeBackground.ignoresSafeArea() }
        }
        .onAppear { store.prepareToAddServer() }
        .onDisappear { store.stopAddingServer() }
    }

    /// Raises the centred content a little above the middle.
    private var lift: some View {
        Color.clear.containerRelativeFrame(.vertical) { height, _ in height * 0.08 }
    }

    /// The spinner and the time the command has left, or that it has run out and a way to a new one.
    @ViewBuilder
    private func status(at date: Date) -> some View {
        if let token = store.enrollToken, token.isExpired(at: date) {
            VStack(spacing: 14) {
                Text("The command has expired")
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeMutedForeground)
                ActionButton("Regenerate", pending: store.enrollTokenPending) { store.regenerateEnrollToken() }
            }
        } else {
            VStack(spacing: 14) {
                HStack(spacing: 8) {
                    Spinner(size: .md)
                        .foregroundStyle(Color.themeMutedForeground)
                    Text("Waiting for your server")
                        .font(.ui(.sm))
                        .foregroundStyle(Color.themeMutedForeground)
                }
                Text(store.enrollToken?.timeLeft(at: date) ?? "15:00")
                    .font(.ui(.xs))
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
        }
    }
}
