#if os(iOS)
import SwiftUI

/// A page pushed over the settings' list: a section's, or from Providers one of a server's agents.
enum SettingsStep: Hashable {
    case section(SettingsSection)
    case agent(serverID: String, agent: Agent)
    /// Stands for the pages that lead to what it signs in to, which take its place once it is pressed.
    case signIn(NeededSignIn)
}

/// The settings in a sheet, with a close button. A narrow sheet lists the sections and pushes the
/// open one over the list; a wide one has the list beside it.
struct SettingsSheet: View {
    /// A sheet at least this wide has the sections beside the open one.
    private static let wide: CGFloat = 700

    @Environment(AppStore.self) private var store
    @State private var path: [SettingsStep] = []
    /// What is pushed over the open section on a wide sheet.
    @State private var detailPath: [SettingsStep] = []

    var body: some View {
        GeometryReader { sheet in
            let wide = sheet.size.width >= Self.wide
            Group {
                if wide {
                    split
                } else {
                    stack
                }
            }
            .onAppear { follow(wide: wide) }
            .onChange(of: store.settings) {
                detailPath = []
                follow(wide: wide)
            }
            .onChange(of: store.settingsTarget) { follow(wide: wide) }
            .onChange(of: wide) { _, wide in follow(wide: wide) }
        }
        .presentationSizing(.page)
        .presentationDragIndicator(.visible)
    }

    private var stack: some View {
        NavigationStack(path: followedPath) {
            SettingsSections { path = [.section($0)] }
                .navigationTitle("Settings")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                }
                .navigationDestination(for: SettingsStep.self) { page($0).glassBackButton() }
        }
        .onChange(of: path) {
            guard case .section(let section) = path.first, section != store.settings else { return }
            store.openSettings(section, target: store.settingsTarget)
        }
    }

    private var followedPath: Binding<[SettingsStep]> {
        Binding { path } set: { pushed in
            guard case .signIn(let signIn) = pushed.last else { return path = pushed }
            store.open(signIn)
            follow(wide: false)
        }
    }

    private var split: some View {
        NavigationSplitView(columnVisibility: .constant(.all)) {
            SettingsSections(selected: store.settings ?? .general) { store.openSettings($0, target: store.settingsTarget) }
                .navigationTitle("Settings")
                .navigationBarTitleDisplayMode(.inline)
                .navigationSplitViewColumnWidth(MainScreen.sidebarWidth)
                .toolbar(removing: .sidebarToggle)
                .toolbar {
                    GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                }
        } detail: {
            NavigationStack(path: $detailPath) {
                page(.section(store.settings ?? .general))
                    .navigationDestination(for: SettingsStep.self) { page($0).glassBackButton() }
            }
            .id(store.settings)
        }
        .navigationSplitViewStyle(.balanced)
    }

    @ViewBuilder private func page(_ step: SettingsStep) -> some View {
        switch step {
        case .section(let section): page(section)
        case .agent(let serverID, let agent): AgentSettingsPage(serverID: serverID, agent: agent)
        case .signIn: EmptyView()
        }
    }

    private func page(_ section: SettingsSection) -> some View {
        Group {
            if section == .agentGateway {
                AgentGatewaySettings()
            } else if section == .mcpGateway {
                McpGatewaySettings()
            } else if section == .voice {
                VoiceSettingsPage()
            } else {
                SettingsPage(section: section)
            }
        }
        .navigationTitle(section.title)
        .navigationBarTitleDisplayMode(.inline)
    }

    /// A narrow sheet opens the section the store was pointed at, unless that is only the list's
    /// first one. A server's account is on its agent's page, past Providers.
    private func follow(wide: Bool) {
        let account = store.settingsTargetAccount.flatMap { account in
            guard let serverID = account.serverID, let agent = account.agent else { return nil as SettingsStep? }
            return .agent(serverID: serverID, agent: agent)
        }
        guard !wide else {
            path = []
            if let account { detailPath = [account] }
            return
        }
        guard let section = store.settings, section != .general || store.settingsTarget != nil else { return }
        if let account {
            path = [.section(section), account]
        } else if path.first != .section(section) {
            path = [.section(section)]
        }
    }
}
#endif
