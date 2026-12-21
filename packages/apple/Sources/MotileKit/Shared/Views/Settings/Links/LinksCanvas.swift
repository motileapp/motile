import SwiftUI

/// The links canvas of Settings > Servers with what floats over it: the toolbar at its bottom, the
/// bar over a selected link, the tooltip, the toast with Undo and the hint. The core draws the
/// rest; what the user commits goes to the core as the account's links and the cards' places.
struct LinksCanvas: View {
    @Environment(AppStore.self) private var store
    let model: LinksCanvasModel
    /// Takes the pointer and fingers, with its toolbar; else it is a preview that only shows.
    var interactive = true
    /// Opens the canvas over the whole screen or window, from its preview.
    var expand: (() -> Void)?
    /// Closes the canvas that is over the whole screen.
    var close: (() -> Void)?
    /// The corners of the card it lies in, which its own view is cut to as well.
    var radius: CGFloat = 0
    /// It fills the window or the screen, where a mouse's wheel zooms it as with ⌘.
    var fills = false
    /// Hears the rounding of the list cell it lies in, on iOS.
    var cellRadius: ((CGFloat) -> Void)?

    static let toolbarGap: CGFloat = 12
    /// The preview's expand button is round on iOS, where the card's corners are round enough to
    /// hold it concentric close to them.
    #if os(iOS)
    private static let roundExpand = true
    #else
    private static let roundExpand = false
    #endif
    private static var toolbarRoom: CGFloat { LinksToolbar.height + toolbarGap * 2 }
    /// Where the controls over the canvas are measured, the canvas's own points.
    static let space = "linksCanvas"

    var body: some View {
        LinksCanvasHost(model: model, interactive: interactive, radius: radius, fills: fills, cellRadius: cellRadius)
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
            .animation(model.toast == nil ? .toastOut : .toast, value: model.toast?.id)
            .onChange(of: store.linksInput, initial: true) { model.set(input: store.linksInput) }
            .modal(item: Binding { interactive ? model.editingGroup : nil } set: { model.editingGroup = $0 }) { edit in
                GroupSheet(edit: edit) { name, icon, removed in
                    model.command(.object([
                        "name": .string("save_group"), "group": .string(edit.group), "title": .string(name),
                        "icon": .string(icon), "removed": .array(removed.map(CanvasJSON.string)),
                    ]))
                }
            }
            .onAppear {
                model.set(bottomInset: interactive ? Self.toolbarRoom : 0)
                model.commit = { [weak store] links, map, groups in
                    if let links { store?.setServerLinks(links) }
                    if let map { store?.setServerMap(map) }
                    if let groups { store?.setServerGroups(groups) }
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
        if interactive, let hint = model.hint, !hint.empty {
            Text(hint.text)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .floatingPill()
                .padding(.horizontal, 24)
                .padding(.top, 12)
                .allowsHitTesting(false)
        }
    }

    @ViewBuilder private var bottom: some View {
        if interactive {
            VStack(spacing: 8) {
                if let toast = model.toast {
                    LinksToast(toast: toast, model: model)
                        .swipeAway(toward: .bottom, key: toast.id, holding: { model.holdToast($0) }) {
                            if model.toast?.id == toast.id { model.dismissToast() }
                        }
                        .control("toast", of: model)
                        .appearing(.toast(rising: true))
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
        if let expand {
            ActionButton(icon: .expand, help: "Open full screen", variant: .ghost, round: Self.roundExpand, action: expand)
                .padding(max(0, radius - (Self.roundExpand ? ControlSize.regular.height / 2 : ControlSize.regular.radius)))
        } else if let close {
            ActionButton(icon: .shrink, help: "Exit full screen", variant: .ghost, action: close)
                .padding(6)
                .control("close", of: model)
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
    let radius: CGFloat
    let fills: Bool
    let cellRadius: ((CGFloat) -> Void)?

    func make() -> LinksCanvasView {
        let view = LinksCanvasView(frame: .zero)
        update(view)
        return view
    }

    /// The view takes the model's frames once it is on screen, and lets go when it leaves.
    func update(_ view: LinksCanvasView) {
        #if os(iOS)
        view.isUserInteractionEnabled = interactive
        view.cellRadius = cellRadius
        #else
        view.takesInput = interactive
        #endif
        view.round(radius)
        view.wheelZooms = fills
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
/// On a phone it is as tall as the composer, with buttons and symbols for fingers. Where they don't
/// all fit, the tools scroll, faded at an end with more behind it, and Undo and Redo stay at its end.
private struct LinksToolbar: View {
    #if os(iOS)
    static let height = floatingHeight
    private static let size = ControlSize.large
    private static let symbol: IconSize? = .lg
    #else
    /// A button, the room around it and the border, as the GPUI app's.
    static let height = size.height + 4 * 2 + 2
    private static let size = PillButton.size
    private static let symbol: IconSize? = nil
    #endif

    let items: [LinksFrame.Item]
    let model: LinksCanvasModel

    #if os(macOS)
    private static let dividerHeight = size.height - 8
    #else
    private static let dividerHeight = size.height / 2
    #endif

    /// Each button's room out to the bar's edges; toward a neighbour it has none, so that the two touch.
    private static func margin(first: Bool, last: Bool) -> EdgeInsets {
        let room = (height - size.height) / 2
        return EdgeInsets(top: room, leading: first ? room : 0, bottom: room, trailing: last ? room : 0)
    }

    /// The tool in use, which the scrolling tools keep in view.
    private var chosen: Int? {
        items.firstIndex { $0.selected == true }
    }

    /// Where the last group, Undo and Redo, starts.
    private var lastGroup: Int {
        guard let group = items.last?.group else { return items.endIndex }
        return items.lastIndex { $0.group != group }.map { $0 + 1 } ?? items.startIndex
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            row(items[...])
                .frame(height: Self.height)
            HStack(spacing: 0) {
                ScrollViewReader { tools in
                    ScrollView(.horizontal, showsIndicators: false) {
                        row(items[..<lastGroup])
                    }
                    .fadesHiddenEdges(.horizontal, length: PanelTabStrip.fade, ramp: PanelTabStrip.fadeRamp)
                    .onChange(of: chosen, initial: true) {
                        guard let chosen else { return }
                        withAnimation { tools.scrollTo(chosen, anchor: .center) }
                    }
                }
                divider
                row(items[lastGroup...])
            }
            .frame(height: Self.height)
        }
        .floatingPill()
    }

    private func row(_ part: ArraySlice<LinksFrame.Item>) -> some View {
        HStack(spacing: 0) {
            ForEach(part.indices, id: \.self) { index in
                let item = items[index]
                if index > part.startIndex && items[index - 1].group != item.group { divider }
                ActionButton(
                    icon: Symbol(lucide: item.symbol) ?? .circle, help: item.title, variant: .ghost, size: Self.size, symbolSize: Self.symbol,
                    selected: item.selected == true, round: true, margin: Self.margin(first: index == 0, last: index == items.count - 1)
                ) {
                    model.command(item.command)
                }
                .disabled(!item.enabled)
                .id(index)
            }
        }
    }

    private var divider: some View {
        Rectangle()
            .fill(Color.themePopoverAccentStronger)
            .frame(width: 1, height: Self.dividerHeight)
            .padding(.horizontal, 4)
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
                icon: .unlink, help: "Disconnect", variant: .ghost, size: PillButton.size, round: true,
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
            .dropdownCard(radius: Radius.md)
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
    /// The look of a bar floating over the canvas, as the markup bar's on the Mac: a capsule of the
    /// popover's colour, with its line and a shadow, whose buttons light as a popover's do whatever
    /// row the canvas lies in.
    func floatingPill() -> some View {
        let shape = Capsule(style: .continuous)
        return background(Color.themePopover, in: shape)
            .overlay { shape.strokeBorder(Color.themeBorderPopover, lineWidth: 1) }
            .shadow(.lg)
            .environment(\.surface, .popover)
            .environment(\.row, nil)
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
    /// On iOS the list's cell it lies in cuts it off: the card takes the cell's own rounding, which the
    /// canvas's view finds, and draws its line a point inside it, where the cut never reaches.
    #if os(iOS)
    private static let radius = Radius.xxl
    private static let lineInset: CGFloat = 1
    #else
    private static let radius = Radius.lg
    private static let lineInset: CGFloat = 0
    #endif

    @Environment(AppStore.self) private var store
    let model: LinksCanvasModel
    let height: CGFloat
    var expand: (() -> Void)?
    @State private var cornerRadius = Self.radius

    var body: some View {
        if store.linkableServers.count < 2 {
            LinksEmpty(text: "Add another server to connect them")
                .frame(height: 120)
                .card()
        } else {
            let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            LinksCanvas(
                model: model, interactive: expand == nil, expand: expand, radius: cornerRadius,
                cellRadius: { cornerRadius = $0 }
            )
                .frame(height: height)
                .background(Color.themeBackground)
                #if os(macOS)
                .clipShape(shape)
                #endif
                .overlay {
                    shape.inset(by: Self.lineInset).strokeBorder(Color.themeBorderCard, lineWidth: 1).allowsHitTesting(false)
                }
                .contentShape(shape)
                .onTapGesture { expand?() }
                .accessibilityAddTraits(expand == nil ? [] : .isButton)
                .accessibilityHint(expand == nil ? "" : "Opens them over the whole screen")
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
            LinksEmpty(text: "Shown over the whole window")
                .frame(height: height)
                .card()
        } else {
            LinksCard(model: store.linksCanvas, height: height, expand: { store.linksFullScreen = true })
        }
    }
}
#endif
