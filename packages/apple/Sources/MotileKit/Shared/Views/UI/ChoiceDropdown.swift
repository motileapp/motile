import SwiftUI

/// One of what a `ChoiceDropdown` offers: its symbol or picture, its name, a line about it, and
/// whether it is the one chosen.
struct DropdownChoice: Identifiable {
    let id: String
    let title: String
    var detail: String?
    var icon: ControlIcon?
    var chosen = false
    let choose: () -> Void
}

/// A short list to pick one from, under a title, as the composer's strip offers its server and
/// its workspace. Picking one closes it.
struct ChoiceDropdown: View {
    let title: String
    let choices: [DropdownChoice]
    let close: () -> Void
    @State private var navigator = Navigator()

    var body: some View {
        let items = choices.map { NavItem($0.title) }
        VStack(alignment: .leading, spacing: 0) {
            DropdownTitle(title)
            ForEach(Array(choices.enumerated()), id: \.element.id) { index, choice in
                row(choice)
                    .dropdownItem(index, navigator: $navigator, items: items) { choose(choice) }
            }
        }
        .padding(DropdownList.edges)
        .frame(minWidth: 200, maxWidth: Self.maxWidth, alignment: .leading)
        .fixedSize()
        .dropdownCard()
        .onAppear {
            navigator.open(items: items, chosen: choices.firstIndex { $0.chosen }, fromKeys: false)
        }
        .dropdownKeys { key in
            let outcome = navigator.key(key, items: items, mode: .menu)
            if case .activate(let index) = outcome {
                choose(choices[index])
            }
            return outcome
        }
    }

    private func choose(_ choice: DropdownChoice) {
        choice.choose()
        close()
    }

    private func row(_ choice: DropdownChoice) -> some View {
        HStack(spacing: DropdownList.gap) {
            HStack(alignment: .top, spacing: DropdownList.gap) {
                icon(choice.icon)
                    .frame(height: Self.titleLine)
                VStack(alignment: .leading, spacing: 1) {
                    Text(choice.title)
                    if let detail = choice.detail {
                        Text(detail)
                            .font(.ui(.xs))
                            .foregroundStyle(Color.themeMutedForeground)
                            .truncationMode(.middle)
                    }
                }
                .lineLimit(1)
            }
            Spacer(minLength: 12)
            Image(.check, size: DropdownList.check)
                .opacity(choice.chosen ? 1 : 0)
        }
        .padding(.vertical, choice.detail == nil ? 0 : 8)
        .dropdownRow()
    }

    /// The widest it grows, past which a long detail, such as a path, is cut in its middle.
    private static let maxWidth: CGFloat = 320

    /// The icon stands beside the title's line, above the line under it.
    private static let titleLine = PlatformFont.ui(.sm).textLineHeight

    @ViewBuilder
    private func icon(_ icon: ControlIcon?) -> some View {
        switch icon {
        case .symbol(let symbol):
            Image(symbol, size: DropdownList.symbol)
        case .picture(let picture):
            picture
        default:
            EmptyView()
        }
    }
}
