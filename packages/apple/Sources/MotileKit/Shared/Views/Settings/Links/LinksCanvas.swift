import SwiftUI

/// The links canvas of Settings > Servers with what floats over it: the toolbar at its bottom, the
/// bar over a selected link, the tooltip, the toast with Undo and the hint. The core draws the
/// rest; what the user commits goes to the core as the account's links and the cards' places.
struct LinksCanvas: View {
    @Environment(AppStore.self) private var store
    let model: LinksCanvasModel
    /// Takes the pointer and fingers, with its toolbar; else it is a preview that only shows.
    var interactive = true
    /// Opens the canvas over the whole screen, from a phone's preview of it.
    var expand: (() -> Void)?
    /// Closes the canvas that is over the whole screen.
    var close: (() -> Void)?
    /// Opens the canvas over the whole window, from the Mac's settings.
    var enlarge: (() -> Void)?

    static let toolbarGap: CGFloat = 12
    private static var toolbarRoom: CGFloat { ControlSize.large.height + toolbarGap * 2 }
    /// Where the controls over the canvas are measured, the canvas's own points.
    static let space = "linksCanvas"

    var body: some View {
        LinksCanvasHost(model: model, interactive: interactive)
            .overlay(alignment: .topLeading) { floating }
            .overlay {
                if let hint = model.hint, hint.empty { LinksEmpty(text: hint.text).allowsHitTesting(false) }
            }
            .overlay(alignment: .top) { caption }
            .overlay(alignment: .bottom) { bottom }
            .overlay(alignment: .topTrailing) { corner }
            .coordinateSpace(.named(Self.space))
            .clipped()
            .animation(.spring(duration: 0.25, bounce: 0.2), value: model.linkBar?.a)
            .animation(.spring(duration: 0.3, bounce: 0.15), value: model.toast?.id)
            .onChange(of: store.linksInput, initial: true) { model.set(input: store.linksInput) }
            .onAppear {
                model.set(bottomInset: interactive ? Self.toolbarRoom : 0)
                model.commit = { [weak store] links, map in
                    if let links { store?.setServerLinks(links) }
                    if let map { store?.setServerMap(map) }
                }
                model.openServer = { [weak store] _ in store?.openSettings(.servers, target: "servers") }
            }
    }

    /// The tip with its top left corner and the link bar with its middle at the points the frame
    /// gives, taking no room: the canvas keeps its size whatever floats over it.
    @ViewBuilder private var floating: some View {
        if interactive, let tip = model.tip {
            LinksTip(text: tip.text)
                .fixedSize()
                .frame(width: 0, height: 0, alignment: .topLeading)
                .offset(x: tip.x, y: tip.y)
                .allowsHitTesting(false)
        }
        if interactive, let bar = model.linkBar {
            LinkBarView(bar: bar, model: model)
                .fixedSize()
                .onGeometryChange(for: CGSize.self) { $0.size } action: { model.barSize = $0 }
                .frame(width: 0, height: 0)
                .offset(x: bar.x, y: bar.y)
                .appearing(.scale(scale: 0.9).combined(with: .opacity))
        }
    }

    @ViewBuilder private var caption: some View {
        if let hint = model.hint, !hint.empty {
            Text(hint.text)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
                .padding(.top, 14)
                .allowsHitTesting(false)
        }
    }

    @ViewBuilder private var bottom: some View {
        if interactive {
            VStack(spacing: 8) {
                if let toast = model.toast {
                    LinksToast(toast: toast, model: model)
                        .control("toast", of: model)
                        .appearing(.move(edge: .bottom).combined(with: .opacity))
                }
                if !model.toolbar.isEmpty, model.hint?.empty != true {
                    LinksToolbar(items: model.toolbar, model: model)
                        .control("toolbar", of: model)
                }
            }
            .padding(.bottom, Self.toolbarGap)
            .padding(.horizontal, Self.toolbarGap)
        }
    }

    @ViewBuilder private var corner: some View {
        if expand != nil {
            Image(.expand, size: .md)
                .foregroundStyle(Color.themeMutedForeground)
                .padding(14)
                .accessibilityHidden(true)
        } else if let close {
            ActionButton(icon: .shrink, help: "Exit full screen", variant: .ghost, action: close)
                .padding(6)
                .control("close", of: model)
        } else if let enlarge {
            ActionButton(icon: .expand, help: "Full screen", variant: .ghost, action: enlarge)
                .padding(6)
                .control("enlarge", of: model)
        }
    }
}

extension View {
    /// Tells the canvas where a control over it is, which the pointer reaches rather than the canvas.
    func control(_ name: String, of model: LinksCanvasModel) -> some View {
        modifier(LinksControl(name: name, model: model))
    }
}

/// Keeps a control's place in the model under a key of its own, so that one leaving after its
/// successor came never takes the successor's place away.
private struct LinksControl: ViewModifier {
    let name: String
    let model: LinksCanvasModel
    @State private var key = UUID()

    func body(content: Content) -> some View {
        let key = "\(name)/\(key)"
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(LinksCanvas.space)) } action: { model.controls[key] = $0 }
            .onDisappear { model.controls[key] = nil }
    }
}

/// The canvas's own view, which the core's scenes are painted in and which takes the input.
@MainActor
private struct LinksCanvasHost {
    let model: LinksCanvasModel
    let interactive: Bool

    func make() -> LinksCanvasView {
        let view = LinksCanvasView(frame: .zero)
        update(view)
        return view
    }

    /// The view takes the model's frames once it is on screen, and lets go when it leaves.
    func update(_ view: LinksCanvasView) {
        #if os(iOS)
        view.isUserInteractionEnabled = interactive
        #endif
        guard view.model !== model else { return }
        view.model = model
        view.attachment()
    }
}

#if os(macOS)
extension LinksCanvasHost: NSViewRepresentable {
    func makeNSView(context: Context) -> LinksCanvasView { make() }
    func updateNSView(_ view: LinksCanvasView, context: Context) { update(view) }
}
#else
extension LinksCanvasHost: UIViewRepresentable {
    func makeUIView(context: Context) -> LinksCanvasView { make() }
    func updateUIView(_ view: LinksCanvasView, context: Context) { update(view) }
}
#endif

/// The bar floating at the bottom of the canvas: its groups of buttons and toggles, a line between them.
private struct LinksToolbar: View {
    let items: [LinksFrame.Item]
    let model: LinksCanvasModel

    var body: some View {
        HStack(spacing: 0) {
            ForEach(items.indices, id: \.self) { index in
                let item = items[index]
                let startsGroup = index > 0 && items[index - 1].group != item.group
                ActionButton(
                    icon: Symbol(lucide: item.symbol) ?? .circle, help: item.title, variant: .ghost, size: PillButton.size,
                    selected: item.selected == true, round: true, margin: PillButton.margin(first: index == 0, last: index == items.count - 1)
                ) {
                    model.command(item.command)
                }
                .disabled(!item.enabled)
                .overlay(alignment: .leading) {
                    if startsGroup {
                        Rectangle()
                            .fill(Color.themeBorderPopover)
                            .frame(width: 1, height: PillButton.size.height / 2)
                            .offset(x: -0.5)
                    }
                }
            }
        }
        .frame(height: ControlSize.large.height)
        .floatingPill()
    }
}

/// Which way the selected link goes, and removing it, over its middle.
private struct LinkBarView: View {
    let bar: LinksFrame.LinkBar
    let model: LinksCanvasModel

    static func symbol(of direction: String) -> Symbol {
        switch direction {
        case "a_to_b": .arrowRight
        case "b_to_a": .arrowLeft
        default: .arrowRightLeft
        }
    }

    @ViewBuilder private func name(_ name: String?) -> some View {
        if let name {
            Text(verbatim: name)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
        }
    }

    var body: some View {
        HStack(spacing: 8) {
            name(bar.aName)
                .padding(.leading, 12)
            Segmented(
                symbols: bar.choices.map { (title: $0.title, symbol: Self.symbol(of: $0.direction), value: $0.direction) },
                selection: Binding { bar.direction } set: { direction in
                    guard let choice = bar.choices.first(where: { $0.direction == direction }) else { return }
                    model.command(choice.command)
                },
                size: .small
            )
            name(bar.bName)
            ActionButton(
                icon: .unlink, help: "Remove link", variant: .ghost, size: PillButton.size, round: true,
                margin: PillButton.margin(first: false, last: true)
            ) {
                model.command(bar.remove)
            }
        }
        .frame(height: ControlSize.large.height)
        .floatingPill()
    }
}

/// What a link or an end under the pointer does, at its top left corner.
private struct LinksTip: View {
    /// As the core measures the tip it places clear of the cards: its text at the Mac's size on
    /// every system, this far from its sides, this tall.
    private static let font = PlatformFont.systemFont(ofSize: TextSize.xs.rawValue)
    private static let padding: CGFloat = 8
    private static let height: CGFloat = 26

    let text: String

    var body: some View {
        Text(text)
            .font(Font(Self.font))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, Self.padding)
            .frame(height: Self.height)
            .dropdownCard()
    }
}

/// What a link, a cut or Link all just did, with the way back.
private struct LinksToast: View {
    let toast: LinksFrame.Toast
    let model: LinksCanvasModel

    var body: some View {
        HStack(spacing: 0) {
            Text(toast.text)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
                .padding(.leading, 14)
                .padding(.trailing, 8)
            if toast.undo {
                ActionButton("Undo", variant: .link, size: PillButton.size, round: true, margin: PillButton.margin(first: false, last: false)) {
                    model.command("undo")
                }
            }
            ActionButton(
                icon: .x, help: "Close", variant: .ghost, size: PillButton.size, symbolSize: PillButton.size.smallSymbol, round: true,
                margin: PillButton.margin(first: false, last: true)
            ) {
                model.dismissToast()
            }
        }
        .frame(height: ControlSize.large.height)
        .floatingPill()
    }
}

extension View {
    /// The look of a bar floating over the canvas: a capsule of the popover's colour, with its
    /// line and a shadow.
    func floatingPill() -> some View {
        let shape = Capsule(style: .continuous)
        return background {
            shape
                .fill(Color.themePopover)
                .shadow(.md, .shadowStronger)
        }
        .overlay { shape.strokeBorder(Color.themeBorderPopover, lineWidth: 1) }
        .environment(\.surface, .popover)
    }
}

/// Said in place of the canvas when there are fewer than two servers to link.
struct LinksEmpty: View {
    let text: String

    var body: some View {
        VStack(spacing: 10) {
            Image(.link2, size: .lg)
                .foregroundStyle(Color.themeMutedStrongerForeground)
            Text(text)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The links canvas as Settings > Servers shows it: a framed card of it, or what to do first when
/// there are fewer than two servers to link.
struct LinksCard: View {
    @Environment(AppStore.self) private var store
    let model: LinksCanvasModel
    let height: CGFloat
    var expand: (() -> Void)?
    var enlarge: (() -> Void)?

    var body: some View {
        if store.linkableServers.count < 2 {
            LinksEmpty(text: "Add another server to link them")
                .frame(height: 120)
                .card()
        } else {
            let shape = RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
            LinksCanvas(model: model, interactive: expand == nil, expand: expand, enlarge: enlarge)
                .frame(height: height)
                .background(Color.themeBackground)
                .clipShape(shape)
                .overlay { shape.strokeBorder(Color.themeBorderCard, lineWidth: 1).allowsHitTesting(false) }
                .contentShape(shape)
                .onTapGesture { expand?() }
                .accessibilityAddTraits(expand == nil ? [] : .isButton)
                .accessibilityHint(expand == nil ? "" : "Opens the links over the whole screen")
                .onAppear { LinksCanvasModel.shown = model }
        }
    }
}

#if os(macOS)
/// The links canvas of the Mac's Settings > Servers, which opens over the whole window. Its model
/// is the store's, so the canvas keeps what is selected and how it is zoomed between the two.
struct LinksPane: View {
    @Environment(AppStore.self) private var store
    let height: CGFloat

    var body: some View {
        if store.linksFullScreen {
            LinksEmpty(text: "The links are shown over the whole window")
                .frame(height: height)
                .card()
        } else {
            LinksCard(model: store.linksCanvas, height: height, enlarge: { store.linksFullScreen = true })
        }
    }
}
#endif

/// A pair of servers that can link and the four ways they can, as a phone lists them under the canvas.
struct LinkPairRow: View {
    let pair: LinksFrame.Pair
    let model: LinksCanvasModel

    private var ways: [(title: String, symbol: Symbol, value: String)] {
        [
            ("Only \(pair.aName) commands \(pair.bName)", .arrowRight, "a_to_b"),
            ("Both ways", .arrowRightLeft, "both"),
            ("Only \(pair.bName) commands \(pair.aName)", .arrowLeft, "b_to_a"),
            ("Not linked", .unlink, "off"),
        ]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(verbatim: pair.aName)
                Image(.arrowRightLeft, size: .sm)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                Text(verbatim: pair.bName)
                if pair.inUse {
                    Circle()
                        .fill(Color.themePrimary)
                        .frame(width: 6, height: 6)
                        .accessibilityLabel("In use")
                }
            }
            .font(.ui(.sm, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(1)
            Segmented(
                symbols: ways,
                selection: Binding { pair.direction } set: { direction in
                    model.command("set_direction", ["a": pair.a, "b": pair.b, "direction": direction])
                },
                size: .regular, fills: true
            )
            .accessibilityLabel("\(pair.aName) and \(pair.bName)")
        }
        .padding(.vertical, 4)
    }
}
