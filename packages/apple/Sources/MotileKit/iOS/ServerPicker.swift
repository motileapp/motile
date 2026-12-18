#if os(iOS)
import SwiftUI

/// A list's row that picks one of `servers`: each in its menu with its symbol, as the chosen one is
/// in the row.
struct ServerPicker: View {
    let servers: [Server]
    let selected: String?
    let pick: (String) -> Void

    var body: some View {
        let chosen = servers.first { $0.id == selected }
        LabeledContent {
            Menu {
                Picker("Server", selection: Binding { selected ?? "" } set: { pick($0) }) {
                    ForEach(servers) { Label($0.shortName, symbol: $0.icon.symbol).tag($0.id) }
                }
            } label: {
                HStack(spacing: 4) {
                    if let chosen {
                        SymbolValue(chosen.shortName, symbol: chosen.icon.symbol)
                    } else {
                        Text("Choose")
                    }
                    Image(.chevronsUpDown, size: .sm)
                }
                .foregroundStyle(Color.themePrimary)
            }
            .tint(Color.themeForeground)
        } label: {
            Text("Server")
        }
    }
}
#endif
