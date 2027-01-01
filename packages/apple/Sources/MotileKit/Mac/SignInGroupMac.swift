#if os(macOS)
import SwiftUI

/// The sign-ins that stopped working, at the top of the settings. Each row opens what it signs in to.
struct SignInGroup: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        VStack(spacing: 0) {
            ForEach(store.signIns) { signIn in
                Button { store.open(signIn) } label: { row(signIn) }
                    .buttonStyle(.highlight(radius: 0))
                    .overlay(alignment: .top) {
                        if signIn.id != store.signIns.first?.id { ThemeDivider() }
                    }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
        .card()
    }

    private func row(_ signIn: NeededSignIn) -> some View {
        HStack(spacing: 10) {
            Image(.triangleAlert, size: .md)
                .foregroundStyle(Color.themeWarning)
            VStack(alignment: .leading, spacing: 2) {
                Text(signIn.title)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(Color.themeForeground)
                Text(dotted: signIn.detail)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Spacer(minLength: 0)
            Image(.chevronRight, size: .md)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .padding(.horizontal, settingsInset)
        .padding(.vertical, settingsLabelPadding)
        .frame(minHeight: settingsRowHeight)
    }
}
#endif
