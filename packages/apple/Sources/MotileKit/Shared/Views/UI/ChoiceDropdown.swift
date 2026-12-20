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

/// A part of a `ChoiceDropdown`, under its title if it has one.
struct DropdownSection {
    var title: String?
    let choices: [DropdownChoice]
}

/// A short list to pick one from, under a title, as the composer's strip offers its server and
/// its workspace, or under each of a few. Picking one closes it.
struct ChoiceDropdown: View {
    let sections: [DropdownSection]
    let close: () -> Void
    @State private var navigator = Navigator()

    init(title: String, choices: [DropdownChoice], close: @escaping () -> Void) {
        self.init(sections: [DropdownSection(title: title, choices: choices)], close: close)
    }

    init(sections: [DropdownSection], close: @escaping () -> Void) {
        self.sections = sections.filter { !$0.choices.isEmpty }
        self.close = close
    }

    private var choices: [DropdownChoice] { sections.flatMap(\.choices) }

    var body: some View {
        let choices = choices
        let items = choices.map { NavItem($0.title) }
        let starts = sections.indices.map { at in sections[..<at].reduce(0) { $0 + $1.choices.count } }
        VStack(alignment: .leading, spacing: 0) {
            ForEach(sections.indices, id: \.self) { at in
                let section = sections[at]
                if let title = section.title { DropdownTitle(title) }
                ForEach(Array(section.choices.enumerated()), id: \.element.id) { offset, choice in
                    row(choice)
                        .dropdownItem(starts[at] + offset, navigator: $navigator, items: items) { choose(choice) }
                }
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
        #if os(macOS)
        DropdownBackdrop.handBackKeys()
        #endif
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
