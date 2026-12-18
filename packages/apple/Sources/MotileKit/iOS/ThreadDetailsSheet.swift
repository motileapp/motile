#if os(iOS)
import SwiftUI

/// What a thread's Details opens on iOS, as its card says beside its row on the Mac: where it works,
/// the model, effort and server it runs with, and its pull request, in the system's grouped list,
/// in a sheet titled with the thread's title and as tall as the list.
struct ThreadDetailsSheet: View {
    private static let listMargin: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44
    private static let valueGap: CGFloat = 16

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    let thread: ThreadInfo

    var body: some View {
        let project = store.project(thread.projectID)?.seen(from: thread)
        let rows = rows(project)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(rows, id: \.title) { row in
                        HStack(spacing: Self.valueGap) {
                            Text(row.title).layoutPriority(1)
                            Spacer(minLength: 0)
                            Text(row.value)
                                .lineLimit(1)
                                .truncationMode(row.middle ? .middle : .tail)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                    }
                }
            }
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .navigationTitle(thread.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                SheetTitle(title: thread.title) { ProjectIcon(project: project, size: .md) }
            }
        }
        .presentationDetents([.height(height(rows: rows.count))])
        .presentationDragIndicator(.visible)
    }

    private func rows(_ project: Project?) -> [(title: String, value: String, middle: Bool)] {
        var rows = [(title: "Project", value: project?.name ?? CoreBridge.pathName(thread.cwd), middle: false)]
        if let branch = project?.branch {
            rows.append((title: "Branch", value: branch, middle: true))
        } else {
            let home = store.server(thread.serverID)?.home ?? ""
            rows.append((title: "Folder", value: ThreadFolderLabel.shortened(thread.cwd, home: home), middle: true))
        }
        let (model, account, agent, serverID) = (thread.model, thread.agentAccount, thread.agent, thread.serverID)
        rows.append((title: "Model", value: store.modelLabel(model, account: account, of: agent, on: serverID), middle: false))
        if let effort = store.effort(thread.effort ?? "", of: model, account: account, of: agent, on: serverID) {
            rows.append((title: "Reasoning", value: ComposerView.effortLabel(effort), middle: false))
        }
        if let server = store.server(serverID) {
            rows.append((title: "Server", value: store.serverLabel(of: thread, server: server), middle: false))
        }
        if let pullRequest = project?.pullRequest(of: thread) {
            rows.append((title: "Pull Request", value: "#\(pullRequest.number)", middle: false))
        }
        return rows
    }

    /// As tall as its list, known before it opens, as the model's sheet is.
    private func height(rows: Int) -> CGFloat {
        let line = (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
        let row = max(Self.rowMinimum, line + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row
    }
}
#endif
