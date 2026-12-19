import SwiftUI

/// The skills that fit the word being typed, on top of the composer as one of its strips: the
/// best first, each with what it does and where it comes from, or that they are loading. The
/// arrows move the light, Return or Tab puts the lit one in, Esc puts the menu away, and a click
/// puts in the one clicked. The row under a finger is lit in place of the arrows' one. It ends
/// below the top of the thread, however little room it has.
struct SkillMenuStrip: View {
    @Environment(AppStore.self) private var store
    /// Nil while the skills load.
    let menu: SkillMenu?
    let room: CGFloat
    /// The row under a finger, lit in place of the one the keys are on.
    @State private var pressed: Int?

    /// On iOS the description is under the name, where it has room.
    static let rowHeight: CGFloat = Platform.name == "ios" ? scaled(46) : scaled(32)
    static let inset: CGFloat = 4
    /// As many rows as show before the rest scroll, the last cut in half to say there are more.
    private static let shownRows: CGFloat = 7.5
    /// The fewest rows shown, however little room there is.
    private static let fewestRows: CGFloat = 1.5
    /// The room kept between the menu and the top of the thread.
    private static let clearance: CGFloat = 8

    var body: some View {
        Group {
            if let menu {
                list(menu)
            } else {
                SkillMenuLoading()
                    .padding(.vertical, Self.inset)
            }
        }
        .modifier(ComposerStrip(edge: .top, height: nil))
        .accessibilityLabel(store.selectedGroup != nil ? "Members" : "Skills")
    }

    private func list(_ menu: SkillMenu) -> some View {
        ScrollViewReader { scroller in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(menu.rows.enumerated()), id: \.element.id) { index, row in
                        SkillMenuRow(row: row, thread: row.link.flatMap(store.threadOfLink))
                            .button(
                                PressedSaying(
                                    style: .highlight(radius: Radius.md, lit: pressed == nil && index == store.skillHighlight.index, inset: Self.rowInset),
                                    pressed: { pressed = $0 ? index : pressed == index ? nil : pressed }
                                )
                            ) {
                                store.pickSkill(row)
                            }
                            .onHover { if $0 { store.skillHighlight.point(index) } }
                            .id(row.id)
                    }
                }
                .padding(.vertical, Self.inset)
            }
            .scrollIndicators(.never)
            .fadesHiddenEdges()
            .frame(height: shown(of: menu.rows.count) * Self.rowHeight + Self.inset * 2)
            // Liquid Glass doesn't clip a scroll view, whose rows would scroll out over the thread.
            .clipShape(StripShape(edge: .top))
            .onChange(of: store.skillHighlight.shown) { _, shown in
                guard let shown, menu.rows.indices.contains(shown) else { return }
                scroller.scrollTo(menu.rows[shown].id)
            }
        }
    }

    /// How many of `count` rows show: all that fit, or as many and a half as fit in the room.
    private func shown(of count: Int) -> CGFloat {
        let fitting = ((room - Self.clearance - Self.inset * 2) / Self.rowHeight - 0.5).rounded(.down) + 0.5
        return min(CGFloat(count), Self.shownRows, max(fitting, Self.fewestRows))
    }

    private static let rowInset = EdgeInsets(top: 0, leading: inset, bottom: 0, trailing: inset)
}

/// A button's look that says when it is pressed and let go.
private struct PressedSaying: ButtonStyle {
    let style: HighlightButtonStyle
    let pressed: (Bool) -> Void

    func makeBody(configuration: Configuration) -> some View {
        style.makeBody(configuration: configuration)
            .onChange(of: configuration.isPressed) { _, isPressed in pressed(isPressed) }
    }
}

/// The menu's one row while the skills are asked for.
private struct SkillMenuLoading: View {
    var body: some View {
        HStack(spacing: 8) {
            Spinner(size: .md)
            Text("Loading skills")
                .font(.ui(.sm))
            Spacer(minLength: 0)
        }
        .foregroundStyle(Color.themeMutedForeground)
        .padding(.horizontal, 10)
        .frame(height: SkillMenuStrip.rowHeight)
        .padding(.horizontal, SkillMenuStrip.inset)
    }
}

private struct SkillMenuRow: View {
    let row: SkillRow
    /// The thread it is, whose project's icon it shows.
    let thread: ThreadInfo?
    @Environment(AppStore.self) private var store

    var body: some View {
        HStack(spacing: 8) {
            // Motile's own commands and the threads aren't skills, and say what they are.
            let skill = row.source != "Motile" && row.link == nil && row.mention == nil
            if let member = row.member {
                BotFace(drawing: member.drawing, color: member.color, size: .md)
            } else if case .model(let model) = row.mention {
                AgentIcon(agent: model.agent, size: .md)
            } else if case .server(let server) = row.mention {
                Image(server.symbol, size: .md)
                    .foregroundStyle(Color.themeForeground)
            } else if let thread {
                ProjectIcon(project: store.project(thread.projectID), size: .md)
            } else {
                Image(skill ? SkillChip.symbol : row.symbol, size: .md)
                    .foregroundStyle(skill ? Color.themeSkill : Color.themeProcess)
            }
            #if os(iOS)
            VStack(alignment: .leading, spacing: 2) {
                label
                description(size: .xs)
            }
            #else
            label
                .layoutPriority(1)
            description(size: .sm)
            #endif
            Spacer(minLength: 8)
            if !row.source.isEmpty {
                Chip(row.source, icon: Symbol(lucide: row.sourceSymbol), picture: row.sourceSymbol == "motile" ? AnyView(MarkSymbol(size: .xs)) : nil, wide: true)
                    .fixedSize()
            }
        }
        .padding(.horizontal, 10)
        .frame(height: SkillMenuStrip.rowHeight)
        .padding(.horizontal, SkillMenuStrip.inset)
        .contentShape(Rectangle())
    }

    private var label: some View {
        Text(row.label)
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
    }

    private func description(size: TextSize) -> some View {
        Text(row.description)
            .font(.ui(size))
            .foregroundStyle(Color.themeMutedForeground)
            .lineLimit(1)
    }
}
