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

/// What a sheet that edits something is for, at its bar's end: its word on the accent's glass, or the
/// destructive colour's, or a spinner while it waits. One whose words may be too long for the bar
/// shows a symbol instead. Goes in a `.confirmationAction`.
struct SheetConfirmButton: View {
    let title: String
    let help: String
    let symbol: Symbol?
    let pending: Bool
    let destructive: Bool
    let action: () -> Void

    init(_ title: String, help: String? = nil, symbol: Symbol? = nil, pending: Bool = false, destructive: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.help = help ?? title
        self.symbol = symbol
        self.pending = pending
        self.destructive = destructive
        self.action = action
    }

    var body: some View {
        if pending {
            Spinner(size: .xl)
        } else {
            let button = Button(action: action) { label }
                .accessibilityLabel(help)
                .tint(destructive ? Color.themeDestructive : Color.themePrimary)
            if #available(iOS 26, *) {
                button.buttonStyle(.glassProminent)
            } else {
                button.buttonStyle(.borderedProminent)
                    .buttonBorderShape(symbol == nil ? .capsule : .circle)
            }
        }
    }

    @ViewBuilder private var label: some View {
        if let symbol {
            Image(symbol, size: .lg)
        } else {
            Text(title).fontWeight(.semibold)
        }
    }
}
#endif
