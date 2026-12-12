import SwiftUI

/// In place of the composer of a group chat that has fewer than two bots left. Its chat stays to read.
struct ClosedGroupBar: View {
    @Environment(AppStore.self) private var store
    let group: GroupInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(.users, size: .sm)
                Text("This group chat has fewer than two bots left.")
            }
            .font(.ui(.sm, weight: .medium))
            .lineLimit(1)
            .foregroundStyle(Color.themeForeground)
            Text("Add a bot to it to go on, or read what was said.")
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 0) {
                Spacer(minLength: 0)
                ActionButton(
                    "Add a Bot", help: "Change the group chat's members", variant: .primary, round: true, glass: true,
                    margin: ComposerView.margin(leading: 4, trailing: ComposerView.edge)
                ) {
                    store.openGroupSettings(group)
                }
            }
            .padding(.horizontal, -Self.textInset)
        }
        .padding(.horizontal, Self.textInset)
        .padding(.top, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .composerSurface(in: RoundedRectangle(cornerRadius: ComposerView.radius, style: .continuous), shadow: .md)
        .anchorPreference(key: ComposerPlace.self, value: .bounds) { ComposerPlace.Value(box: $0) }
        .composerOutlineShadow()
        .frame(maxWidth: Theme.chatComposerWidth)
    }

    /// How far the words stand from the box's side, as the composer's text does.
    private static let textInset: CGFloat = 14
}
