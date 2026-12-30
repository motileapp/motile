import SwiftUI

/// In place of the composer of a thread that went on on another server: where it went, and the
/// way there. The thread stays here to read.
struct MovedThreadBar: View {
    @Environment(AppStore.self) private var store
    let moved: MovedThread

    var body: some View {
        VStack(spacing: 0) {
            box
            #if os(macOS)
            if let project = store.composerProject {
                ContextStrip(project: project, server: store.server(project.serverID))
            }
            #endif
        }
        .composerOutlineShadow()
        .frame(maxWidth: Theme.composerWidth)
    }

    private var box: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(.arrowRightLeft, size: .sm)
                Text("Moved to")
                ServerNameChip(name: moved.server, icon: store.server(moved.serverID)?.icon ?? .server, color: .themeProcess)
            }
            .font(.ui(.sm, weight: .medium))
            .lineLimit(1)
            .foregroundStyle(Color.themeProcess)
            Text("Open it on \(moved.server) to keep going.")
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 0) {
                Spacer(minLength: 0)
                ActionButton(
                    "Open on \(moved.server)", help: "Open the thread where it went on", variant: .primary, round: true, glass: true,
                    margin: ComposerView.margin(leading: 4, trailing: ComposerView.edge)
                ) {
                    store.openThread(moved.threadID, on: moved.serverID)
                }
            }
            .padding(.horizontal, -Self.textInset)
        }
        .padding(.horizontal, Self.textInset)
        .padding(.top, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .composerSurface(in: RoundedRectangle(cornerRadius: ComposerView.radius, style: .continuous), shadow: .md)
        .anchorPreference(key: ComposerPlace.self, value: .bounds) { ComposerPlace.Value(box: $0) }
    }

    /// How far the words stand from the box's side, as the composer's text does.
    private static let textInset: CGFloat = 14
}

extension AppStore {
    /// Where the open thread went on, once it moved to another server: it then has no composer.
    var openThreadMoved: MovedThread? {
        guard let thread = selectedThread, thread.readOnly, let moved = thread.moved, moved.to else { return nil }
        return moved
    }
}
