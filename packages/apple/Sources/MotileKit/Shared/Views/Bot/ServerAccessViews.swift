import SwiftUI

/// A bot's Server Access, in its settings and on the New Bot page: the servers its server controls,
/// it first, and those that control its server, each list a title over its servers, each with its
/// icon, wrapped. Only Edit Links does anything.
enum ServerAccessText {
    static let title = "Server Access"
    static let caption = "This bot can start agents and threads on the servers it controls."
    static let editLinks = "Edit Links"
}

/// A list's title over its servers, each its icon and name, as many to a line as fit.
private struct ServerAccessBlock: View {
    let title: String
    let servers: [ServerAccess.Linked]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            FlowRow(spacing: 14, lineSpacing: 4) {
                ForEach(servers) { server in
                    HStack(spacing: 5) {
                        Image(server.icon.symbol, size: .sm)
                        Text(server.own ? "\(server.name) (its server)" : server.name)
                            .font(.ui(.sm))
                            .lineLimit(1)
                    }
                }
            }
            .foregroundStyle(Color.themeMutedForeground)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

#if os(macOS)
/// Server Access in a bot's settings: its two lists in a card, and Edit Links at the end of its
/// title, unavailable while the settings have changes it would lose.
struct ServerAccessGroup: View {
    let access: ServerAccess
    /// Opens Settings > Servers; none where leaving would lose what is being made.
    var editLinks: (() -> Void)?

    var body: some View {
        let edit = ActionButton(ServerAccessText.editLinks, variant: .link) { editLinks?() }
            .disabled(editLinks == nil)
            .tooltip(editLinks == nil ? "Save or discard the changes first" : "")
        SettingsGroup("bot.access", ServerAccessText.title, caption: ServerAccessText.caption, accessory: AnyView(edit)) {
            block(access.controlsTitle, access.controls)
            if !access.controlledBy.isEmpty {
                ThemeDivider()
                block(access.controlledByTitle, access.controlledBy)
            }
        }
    }

    private func block(_ title: String, _ servers: [ServerAccess.Linked]) -> some View {
        ServerAccessBlock(title: title, servers: servers)
            .padding(.vertical, settingsLabelPadding + 2)
            .padding(.horizontal, settingsInset)
    }
}

/// Server Access on the New Bot page: the same two lists under its fields, unboxed.
struct ServerAccessFields: View {
    let access: ServerAccess

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ServerAccessBlock(title: access.controlsTitle, servers: access.controls)
            if !access.controlledBy.isEmpty {
                ServerAccessBlock(title: access.controlledByTitle, servers: access.controlledBy)
            }
        }
        .padding(.horizontal, ControlSize.large.padding)
        .padding(.top, 4)
    }
}
#else
/// Server Access in a list: a section of the two lists, each a static cell, with Edit Links in
/// its header where it is offered.
struct ServerAccessSection: View {
    let access: ServerAccess
    /// Opens Settings > Servers; none where leaving would lose what is being made, and on New Bot.
    var editLinks: (() -> Void)?
    /// Whether it says Edit Links at all, unavailable while `editLinks` is none.
    var offersLinks = false

    var body: some View {
        Section {
            ServerAccessBlock(title: access.controlsTitle, servers: access.controls)
            if !access.controlledBy.isEmpty {
                ServerAccessBlock(title: access.controlledByTitle, servers: access.controlledBy)
            }
        } header: {
            HStack {
                Text(ServerAccessText.title)
                Spacer(minLength: 8)
                if offersLinks {
                    Button(ServerAccessText.editLinks) { editLinks?() }
                        .font(.ui(.sm))
                        .textCase(nil)
                        .foregroundStyle(Color.themePrimary)
                        .disabled(editLinks == nil)
                        .opacity(.disabled, when: editLinks == nil)
                }
            }
        } footer: {
            Text(ServerAccessText.caption)
        }
    }
}

/// Server Access on the New Bot sheet: the two lists under its Agent section, unboxed.
struct ServerAccessFooter: View {
    let access: ServerAccess

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ServerAccessBlock(title: access.controlsTitle, servers: access.controls)
            if !access.controlledBy.isEmpty {
                ServerAccessBlock(title: access.controlledByTitle, servers: access.controlledBy)
            }
        }
        .padding(.top, 8)
    }
}
#endif
