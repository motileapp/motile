#if os(macOS)
import SwiftUI

/// One of what an `ActionDropdown` does: its symbol and its name, and whether it can be done now.
struct DropdownAction: Identifiable {
    var id: String { title }
    let title: String
    let symbol: Symbol
    var enabled = true
    let action: () -> Void
}

/// A button that drops a short list of things to do, each with its symbol, drawn by the app as its
/// other dropdowns are rather than by the system's menu. Picking one closes it. Needs `dropdowns()`
/// around it.
struct ActionDropdown: View {
    let icon: Symbol
    let help: String
    let actions: [DropdownAction]
    @State private var open = false

    var body: some View {
        ActionButton(icon: icon, help: help, selected: open) { show(!open) }
            .background {
                Color.clear
                    .anchorPreference(key: OpenDropdown.self, value: .bounds) { anchor in
                        guard open else { return nil }
                        return OpenDropdown.Shown(anchor: anchor, content: AnyView(ActionList(actions: actions) { show(false) })) { show(false) }
                    }
            }
    }

    private func show(_ shown: Bool) {
        withAnimation(.easeOut(duration: 0.12)) { open = shown }
    }
}

/// The actions an `ActionDropdown` drops, which the keys go through as the pointer does.
private struct ActionList: View {
    let actions: [DropdownAction]
    let close: () -> Void
    @State private var navigator = Navigator()

    var body: some View {
        let items = actions.map { NavItem($0.title, enabled: $0.enabled) }
        VStack(spacing: 0) {
            ForEach(Array(actions.enumerated()), id: \.element.id) { index, action in
                row(action)
                    .dropdownItem(index, navigator: $navigator, items: items) { run(action) }
                    .disabled(!action.enabled)
            }
        }
        .padding(DropdownList.edges)
        .frame(minWidth: 200, alignment: .leading)
        .fixedSize()
        .dropdownCard()
        .onAppear { navigator.open(items: items, chosen: nil, fromKeys: false) }
        .dropdownKeys { key in
            let outcome = navigator.key(key, items: items, mode: .menu)
            if case .activate(let index) = outcome { run(actions[index]) }
            return outcome
        }
    }

    private func run(_ action: DropdownAction) {
        guard action.enabled else { return }
        close()
        #if os(macOS)
        DropdownBackdrop.handBackKeys()
        #endif
        action.action()
    }

    private func row(_ action: DropdownAction) -> some View {
        HStack(spacing: DropdownList.gap) {
            Image(action.symbol, size: DropdownList.symbol)
                .foregroundStyle(Color.themeMutedForeground)
            Text(action.title)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .dropdownRow()
        .opacity(.disabled, when: !action.enabled)
    }
}
#endif
