#if os(macOS)
import SwiftUI

/// A form's field that picks one of `servers`: the chosen one's symbol and name, and its chevron at
/// its end. Its servers drop as the composer's strip offers them, each with its symbol. Needs
/// `dropdowns()` around it.
struct ServerField: View {
    let servers: [Server]
    let selected: String?
    var size = ControlSize.regular
    let pick: (String) -> Void
    @State private var open = false

    private var chosen: Server? {
        servers.first { $0.id == selected }
    }

    var body: some View {
        Button {
            open.toggle()
        } label: {
            HStack(spacing: size.gap) {
                if let chosen {
                    ServerSymbol(server: chosen, size: size.symbol)
                }
                Text(chosen?.shortName ?? "Choose")
                    .font(size.font)
                    .foregroundStyle(chosen == nil ? Color.themeMutedStrongerForeground : Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Image(.chevronDown, size: size.chevron, trimmed: true)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
            .padding(.leading, chosen == nil ? size.padding : size.padding - size.symbolOutset)
            .padding(.trailing, size.padding - size.chevronOutset)
            .frame(height: size.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(ControlButtonStyle(look: ControlLook(variant: .secondary, size: size, selected: open)))
        .dropdown(open, close: { open = false }) {
            ChoiceDropdown(
                title: "Server",
                choices: servers.map { server in
                    DropdownChoice(
                        id: server.id, title: server.shortName,
                        icon: .picture(AnyView(ServerSymbol(server: server, size: DropdownList.symbol))),
                        chosen: server.id == selected
                    ) { pick(server.id) }
                },
                close: { open = false }
            )
        }
        .accessibilityLabel("Server, \(chosen?.shortName ?? "none")")
    }
}
#endif
