#if os(iOS)
import SwiftUI

/// What a sheet on iOS is for, across its bottom: the system's prominent glass capsule, or its
/// filled button before iOS 26. A spinner while it waits.
struct SheetButton: View {
    let title: String
    var pending = false
    let action: () -> Void

    init(_ title: String, pending: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.pending = pending
        self.action = action
    }

    var body: some View {
        let button = Button(action: action) {
            ZStack {
                Text(title)
                    .opacity(pending ? 0 : 1)
                if pending {
                    Spinner(size: .lg)
                }
            }
            .font(.ui(.lg, weight: .semibold))
            .frame(maxWidth: .infinity)
        }
        .controlSize(.large)
        .tint(Color.themePrimary)
        .allowsHitTesting(!pending)
        if #available(iOS 26, *) {
            button.buttonStyle(.glassProminent)
        } else {
            button.buttonStyle(.borderedProminent)
                .buttonBorderShape(.capsule)
        }
    }
}

/// What a sheet that edits something is for, at its bar's end, as the system's own sheets confirm:
/// a check on the accent's glass, or a bin on the destructive colour's for what deletes, or a
/// spinner while it waits. Goes in a `.confirmationAction`.
struct SheetConfirmButton: View {
    let help: String
    var pending = false
    var destructive = false
    let action: () -> Void

    var body: some View {
        if pending {
            Spinner(size: .xl)
        } else {
            let button = Button(action: action) { Image(destructive ? .trash2 : .check, size: .lg) }
                .accessibilityLabel(help)
                .tint(destructive ? Color.themeDestructive : Color.themePrimary)
            if #available(iOS 26, *) {
                button.buttonStyle(.glassProminent)
            } else {
                button.buttonStyle(.borderedProminent)
                    .buttonBorderShape(.circle)
            }
        }
    }
}
#endif
