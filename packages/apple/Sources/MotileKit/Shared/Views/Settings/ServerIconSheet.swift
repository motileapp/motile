import SwiftUI

/// The server whose icon is being chosen.
struct EditedServerIcon: Identifiable {
    let serverID: String

    var id: String { serverID }
}

/// Chooses the icon a server is shown with on every device of the account: on the Mac a grid of
/// tiles to pick from and save, on iOS a list that sets it at a tap. The one its machine says it
/// is is marked.
struct ServerIconSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    @Environment(\.dismiss) private var dismiss
    let serverID: String
    @State private var picked: ServerIcon?

    private static let caption = "Shown on every device of your account."

    var body: some View {
        if let server = store.server(serverID) {
            #if os(macOS)
            VStack(alignment: .leading, spacing: 0) {
                Text("Icon for \(server.name)")
                    .font(.ui(.lg, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Text(Self.caption)
                    .font(.ui(.sm))
                    .foregroundStyle(Color.themeMutedForeground)
                    .padding(.top, 4)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: Self.gap), count: 4), spacing: Self.gap) {
                    ForEach(ServerIcon.allCases) { icon in
                        IconOption(title: icon.label, symbol: icon.symbol, mark: icon == server.detectedIcon ? Self.detected : nil, selected: icon == (picked ?? server.icon)) {
                            picked = icon
                        }
                    }
                }
                .padding(.top, 16)
                HStack(spacing: 0) {
                    Spacer()
                    ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                        .keyboardShortcut(.cancelAction)
                    ActionButton("Save", variant: .primary, margin: .beside(leading: 4)) {
                        if let picked { store.setIcon(picked, on: server) }
                        close()
                    }
                    .keyboardShortcut(.defaultAction)
                }
                .padding(.top, 20)
            }
            .padding(20)
            .frame(width: 540)
            #else
            SettingsList(endsOnFooter: true) {
                Section {
                    ForEach(ServerIcon.allCases) { icon in
                        Button {
                            store.setIcon(icon, on: server)
                            dismiss()
                        } label: {
                            HStack(spacing: 12) {
                                SettingsTile(symbol: icon.symbol)
                                Text(icon.label)
                                    .foregroundStyle(Color.themeForeground)
                                if icon == server.detectedIcon {
                                    Image(Self.detected.symbol, size: .md)
                                        .foregroundStyle(Self.detected.color)
                                }
                                Spacer()
                                if icon == server.icon {
                                    Image(.check, size: .md)
                                        .foregroundStyle(Color.themeForeground)
                                }
                            }
                        }
                        .accessibilityLabel(icon == server.detectedIcon ? "\(icon.label), \(Self.detected.help)" : icon.label)
                        .accessibilityAddTraits(icon == server.icon ? .isSelected : [])
                    }
                } footer: {
                    Text(Self.caption)
                }
            }
            .navigationTitle("Icon")
            .navigationBarTitleDisplayMode(.inline)
            #endif
        }
    }

    #if os(macOS)
    private static let gap: CGFloat = 8
    #endif

    /// Marks the icon the server's machine says it is.
    private static let detected = (symbol: Symbol.searchCheck, color: Color.themeSuccess, help: "Detected")
}
