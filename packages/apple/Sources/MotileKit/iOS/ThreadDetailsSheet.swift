#if os(iOS)
import SwiftUI

/// What a thread's Details opens on iOS, as its card says beside its row on the Mac: its whole title,
/// where it works, the model, effort and server it runs with, and its pull request, in the system's
/// grouped list, in a sheet as tall as the list.
struct ThreadDetailsSheet: View {
    private static let listMargin: CGFloat = 24
    /// The sheet's bar, with its title and close button.
    private static let barHeight: CGFloat = 70
    /// A row's room above and below its line, as the system's list gives it.
    private static let rowPadding: CGFloat = 22
    private static let rowMinimum: CGFloat = 44

    @Environment(AppStore.self) private var store
    @Environment(\.displayScale) private var displayScale
    @State private var listHeight: CGFloat?
    let thread: ThreadInfo

    var body: some View {
        let project = store.project(thread.projectID)?.seen(from: thread)
        let details = details(project)
        NavigationStack {
            SettingsList {
                Section {
                    ForEach(details) { DetailRow(detail: $0) }
                }
            }
            .contentMargins(.vertical, Self.listMargin, for: .scrollContent)
            .measuresListHeight($listHeight)
            .navigationTitle("Thread Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
        }
        .presentationDetents([.height(listHeight ?? height(rows: details.count))])
        .presentationDragIndicator(.visible)
    }

    private func details(_ project: Project?) -> [Detail] {
        var details = [Detail(title: "Title", value: thread.title, icon: .symbol(.messageSquare), isProse: true)]
        details.append(Detail(title: "Project", value: project?.name ?? CoreBridge.pathName(thread.cwd), icon: .project(project)))
        if let project, let branch = project.branch {
            details.append(Detail(title: "Branch", value: branch, icon: .symbol(project.checkoutSymbol)))
        } else {
            let home = store.server(thread.serverID)?.home ?? ""
            details.append(Detail(title: "Folder", value: ThreadFolderLabel.shortened(thread.cwd, home: home), icon: .symbol(.folder)))
        }
        let (ran, serverID) = (thread.ran, thread.serverID)
        details.append(Detail(title: "Model", value: store.modelLabel(of: thread), icon: .agent(ran.agent)))
        if let effort = store.effort(ran.effort ?? "", of: ran.model, account: ran.account, of: ran.agent, on: serverID) {
            details.append(Detail(title: "Reasoning", value: ComposerView.effortLabel(effort), icon: .symbol(ComposerView.effortSymbol(effort))))
        }
        if let server = store.server(serverID) {
            details.append(Detail(title: "Server", value: store.serverLabel(of: thread, server: server), icon: .symbol(server.icon.symbol)))
        }
        if let pullRequest = project?.pullRequest(of: thread) {
            let state = pullRequest.state
            details.append(Detail(title: "Pull Request", value: "#\(pullRequest.number)", icon: .symbol(state.symbol, tint: state.color)))
        }
        return details
    }

    /// As tall as its list is likely to be, before the list is laid out.
    private func height(rows: Int) -> CGFloat {
        let line = (UIFont.preferredFont(forTextStyle: .body).lineHeight * displayScale).rounded(.up) / displayScale
        let row = max(Self.rowMinimum, line + Self.rowPadding)
        return Self.barHeight + 2 * Self.listMargin + CGFloat(rows) * row
    }
}
#endif
