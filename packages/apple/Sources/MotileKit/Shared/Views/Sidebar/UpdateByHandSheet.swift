import SwiftUI

/// The command that updates a server that can't install an update itself, to run on its machine.
struct UpdateByHandSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let request: UpdateByHand
    #if os(iOS)
    /// The sheet's height, to fit what it shows below its bar.
    @State private var height: CGFloat = 300
    #endif

    private var title: String { "Update \(store.server(request.serverID)?.shortName ?? "Your Server")" }

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                Text(title)
                    .font(.ui(.lg, weight: .semibold))
                message
            }
            CommandBox(command: request.install.command, spans: request.install.spans)
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Done", variant: .primary) { close() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 460)
        #else
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                message
                CommandBox(command: request.install.command, spans: request.install.spans)
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 20)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height + $0.safeAreaInsets.top + $0.safeAreaInsets.bottom } action: { height = $0 }
            .frame(maxHeight: .infinity, alignment: .top)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() } }
        }
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        #endif
    }

    private var message: some View {
        Text(request.message)
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForeground)
            .fixedSize(horizontal: false, vertical: true)
    }
}
