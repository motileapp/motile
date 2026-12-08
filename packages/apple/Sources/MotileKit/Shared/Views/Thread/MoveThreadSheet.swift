import SwiftUI

/// Moves an idle thread to another of the account's servers: which one, what goes with it, and
/// linking the two both ways first where they aren't. The thread opens there once it has moved.
struct MoveThreadSheet: View {
    @Environment(AppStore.self) private var store
    let choice: MoveThreadChoice
    @State private var target: String?
    @State private var moving = false

    /// As wide as the app's confirmations.
    private static let width: CGFloat = 360
    #if os(iOS)
    /// The sheet's height, to fit what it shows below its bar.
    @State private var height: CGFloat = 420
    #endif

    private var thread: ThreadInfo? { store.anyThread(choice.threadID) }
    private var title: String { "Move “\(thread?.title ?? "Thread")”" }

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.ui(.lg, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            content
                .padding(.top, 14)
        }
        .frame(width: Self.width, alignment: .leading)
        .padding(20)
        .disabled(moving)
        #else
        NavigationStack {
            content
                .padding(.horizontal, 20)
                .padding(.top, 8)
                .padding(.bottom, 20)
                .fixedSize(horizontal: false, vertical: true)
                .onGeometryChange(for: CGFloat.self) { $0.size.height + $0.safeAreaInsets.top + $0.safeAreaInsets.bottom } action: { height = $0 }
                .frame(maxHeight: .infinity, alignment: .top)
                .disabled(moving)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() } }
        }
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        #endif
    }

    @ViewBuilder private var content: some View {
        if let thread {
            let targets = store.moveTargets(for: thread)
            let to = picked(targets)
            VStack(alignment: .leading, spacing: 0) {
                VStack(spacing: 8) {
                    ForEach(targets) { server in
                        OptionCard(title: server.name, detail: detail(of: server, from: thread), selected: to == server.id) {
                            target = server.id
                        }
                        .disabled(!Self.online(server))
                    }
                }
                notes(thread, to: to)
                    .padding(.top, 16)
                buttons(thread, to: to)
                    .padding(.top, 22)
            }
        }
    }

    private static func online(_ server: Server) -> Bool { server.state == .connected }

    /// The server picked, or the one the sheet opened on, or the first: never an offline one.
    private func picked(_ targets: [Server]) -> String? {
        let online = targets.filter(Self.online)
        let wanted = target ?? choice.to
        return online.first { $0.id == wanted }?.id ?? online.first?.id
    }

    private func detail(of server: Server, from thread: ThreadInfo) -> String {
        guard Self.online(server) else { return server.offlineWord }
        return store.serverLinks.links(thread.serverID, to: server.id) ? "Connected" : "Not connected yet"
    }

    @ViewBuilder private func notes(_ thread: ThreadInfo, to: String?) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            note(.arrowRightLeft, store.project(thread.projectID)?.noProject == true ? movedFolderNote : movedThreadNote)
            note(.lock, "The thread stays here too, read-only.")
            if let to, !store.serverLinks.links(thread.serverID, to: to) {
                let names = (store.server(thread.serverID)?.shortName ?? "This server", store.server(to)?.shortName ?? "the other")
                note(.link2, "\(names.0) and \(names.1) will be connected both ways first.")
            }
        }
    }

    private func note(_ symbol: Symbol, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(symbol, size: .sm)
                .levelWithFirstLine(.sm)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.ui(.sm))
        .foregroundStyle(Color.themeMutedForeground)
    }

    @ViewBuilder private func buttons(_ thread: ThreadInfo, to: String?) -> some View {
        let linked = to.map { store.serverLinks.links(thread.serverID, to: $0) } ?? true
        let move = ActionButton(
            linked ? "Move" : "Connect Both Ways and Move", variant: .primary, pending: moving, fills: Platform.name != "macos",
            margin: Platform.name == "macos" ? .sharing(8, at: 1, of: 2) : EdgeInsets()
        ) {
            guard let to else { return }
            moving = true
            store.moveThread(thread, to: to) { moved in
                moving = false
                guard moved else { return }
                store.movingThread = nil
            }
        }
        .keyboardShortcut(.defaultAction)
        .disabled(to == nil || !store.movable(thread))
        #if os(macOS)
        HStack(spacing: 0) {
            ActionButton("Cancel", variant: .ghost, margin: .sharing(8, at: 0, of: 2)) { store.movingThread = nil }
                .keyboardShortcut(.cancelAction)
            move
        }
        .fixedSize()
        .frame(maxWidth: .infinity, alignment: .trailing)
        #else
        move
        #endif
    }
}
