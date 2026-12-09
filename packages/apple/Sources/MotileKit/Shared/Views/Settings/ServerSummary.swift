import SwiftUI

/// A server in the settings' list: its name with its state, what its machine has and what it runs,
/// each fact behind its mark, and how its copies of the other servers' threads stand.
struct ServerSummary: View {
    let server: Server

    var body: some View {
        HStack(alignment: .top, spacing: Self.iconGap) {
            icon
                .frame(height: Chip.compactHeight)
            VStack(alignment: .leading, spacing: Self.lineGap) {
                HStack(spacing: 6) {
                    Text(verbatim: server.name)
                        .font(Self.titleFont)
                        .foregroundStyle(Color.themeForeground)
                        .lineLimit(1)
                    Chip(server.statusLabel, dot: server.deleting ? .themeMutedForeground : server.stateTint ?? .themeSuccess, compact: true)
                        .fixedSize()
                }
                .frame(maxWidth: .infinity, minHeight: Chip.compactHeight, alignment: .leading)
                if server.state == .refused {
                    Text("It no longer accepts this \(Platform.device)")
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedForeground)
                }
                if server.isIncompatible, let error = server.error {
                    Text(error)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedForeground)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let machine = server.machine {
                    FlowRow(spacing: Self.factGap, lineSpacing: Self.lineGap) {
                        Fact(machine.os) { mark(machine.mark?.symbol ?? .monitor) }
                        Fact(machine.cores) { mark(.cpu) }
                        Fact(machine.memory) { mark(.memoryStick) }
                    }
                }
                if server.known {
                    FlowRow(spacing: Self.factGap, lineSpacing: Self.lineGap) {
                        Fact(server.version, help: "Motile \(server.version)") { MarkSymbol(size: Self.markSize) }
                        ForEach(Agent.allCases.filter { server.agents[$0] != nil }, id: \.self) { agent in
                            let version = server.agents[agent] ?? ""
                            Fact(version, help: "\(agent.name) \(version)") { AgentIcon(agent: agent, size: Self.markSize) }
                        }
                    }
                }
                if let sync = server.sync {
                    ServerSyncLine(sync: sync)
                }
            }
        }
    }

    private static let markSize = IconSize.xs
    private static let factGap: CGFloat = 12
    private static let lineGap: CGFloat = 5

    private func mark(_ symbol: Symbol) -> some View {
        Image(symbol, size: Self.markSize)
    }

    #if os(macOS)
    private static let iconGap: CGFloat = 10
    private static let titleFont = Font.ui(.sm, weight: .medium)

    private var icon: some View {
        Image(server.icon.symbol, size: .md)
            .foregroundStyle(Color.themeMutedForeground)
            .offset(y: settingsMarkDrop)
    }
    #else
    private static let iconGap: CGFloat = 12
    private static let titleFont = Font.ui(.md, weight: .medium)

    private var icon: some View {
        SettingsTile(symbol: server.icon.symbol)
    }
    #endif
}

/// One fact of a server, its mark before it.
private struct Fact<Mark: View>: View {
    let text: String
    var help: String?
    @ViewBuilder let mark: () -> Mark

    init(_ text: String, help: String? = nil, @ViewBuilder mark: @escaping () -> Mark) {
        self.text = text
        self.help = help
        self.mark = mark
    }

    var body: some View {
        HStack(spacing: 4) {
            mark()
                .foregroundStyle(Color.themeMutedForeground)
            Text(text)
                .font(.ui(.xs))
                .monospacedDigit()
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(1)
        }
        .tooltip(help ?? "")
    }
}
