#if os(macOS)
import AppKit
import SwiftUI

/// The modals open over a window, the last on top. The views that show them put them here and
/// the window's `ModalLayer` draws them. Each window has its own; the first one's is `shared`.
@Observable final class Modals {
    static let shared = Modals()
    @ObservationIgnored private static var all: [WeakModals] = []

    /// No window has a modal open.
    static var noneShown: Bool { all.allSatisfy { $0.modals?.isEmpty ?? true } }

    private struct WeakModals {
        weak var modals: Modals?
    }

    init() {
        Self.all.removeAll { $0.modals == nil }
        Self.all.append(WeakModals(modals: self))
    }

    struct Shown: Identifiable {
        let id: UUID
        let content: AnyView
        /// Tells the view that showed it that it closed.
        let closed: () -> Void
    }

    private(set) var stack: [Shown] = []

    var isEmpty: Bool { stack.isEmpty }

    fileprivate func show(_ shown: Shown) {
        guard let index = stack.firstIndex(where: { $0.id == shown.id }) else {
            Self.crossFade()
            return stack.append(shown)
        }
        stack[index] = shown
    }

    fileprivate func remove(_ id: UUID) {
        guard stack.contains(where: { $0.id == id }) else { return }
        Self.crossFade()
        stack.removeAll { $0.id == id }
    }

    /// Fades the window into what it shows next as one picture. A modal's fields are AppKit's
    /// views, which a SwiftUI transition doesn't fade: they showed at once, over a card still
    /// see-through, and a text view's box blurred in before the card.
    private static func crossFade() {
        guard let layer = (NSApp.mainWindow ?? NSApp.keyWindow)?.contentView?.layer else { return }
        let fade = CATransition()
        fade.type = .fade
        fade.duration = ModalLayer.fadeDuration
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.add(fade, forKey: "modal")
    }

    func close(_ id: UUID) {
        stack.first { $0.id == id }?.closed()
        remove(id)
    }

    func closeTop() {
        guard let top = stack.last else { return }
        close(top.id)
    }
}

extension EnvironmentValues {
    @Entry var modals = Modals.shared
}

struct ModalPresenter<Item: Identifiable, ModalContent: View>: ViewModifier {
    @Binding var item: Item?
    let content: (Item) -> ModalContent
    @State private var id = UUID()
    @Environment(\.modals) private var modals

    func body(content view: Content) -> some View {
        view
            .onChange(of: item?.id, initial: true) { present() }
            .onDisappear { modals.close(id) }
    }

    private func present() {
        guard let item else { return modals.remove(id) }
        let binding = $item
        modals.show(Modals.Shown(id: id, content: AnyView(content(item)), closed: { binding.wrappedValue = nil }))
    }
}

/// The open modals over the window, the top one on the scrim. Esc or a click on the scrim closes
/// it. While one is open the window's own views lose the keys, and get them back after.
struct ModalLayer: View {
    static let fadeDuration: CFTimeInterval = 0.18

    @Environment(\.modals) private var modals
    @State private var keys: Any?
    @State private var focusedBefore: NSResponder?

    var body: some View {
        let stack = modals.stack
        ZStack {
            if !stack.isEmpty {
                Color.themeScrim
                    .ignoresSafeArea()
                    .onTapGesture { modals.closeTop() }
                    .zIndex(Double(stack.count * 2 - 2))
            }
            ForEach(Array(stack.enumerated()), id: \.element.id) { index, shown in
                ModalCard(shown: shown, top: index == stack.count - 1, modals: modals)
                    .zIndex(Double(index * 2 + 1))
            }
        }
        // A dropdown opened in a modal shows over it, as the window's own over the window.
        .dropdowns(hung: !stack.isEmpty)
        .onChange(of: stack.isEmpty) { _, empty in empty ? stopTakingKeys() : takeKeys() }
    }

    private func takeKeys() {
        ThreadPeek.shared.hide()
        let window = NSApp.keyWindow
        focusedBefore = window?.firstResponder
        window?.makeFirstResponder(nil)
        keys = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [modals] event in
            // A dropdown open in the modal closes first: its own monitor takes this Esc.
            guard event.keyCode == 53, DropdownKeyCatcher.Catcher.open == 0 else { return event }
            modals.closeTop()
            return nil
        }
    }

    private func stopTakingKeys() {
        if let keys { NSEvent.removeMonitor(keys) }
        keys = nil
        guard let view = focusedBefore as? NSView, let window = view.window else { return }
        window.makeFirstResponder(view)
        focusedBefore = nil
    }
}

private struct ModalCard: View {
    let shown: Modals.Shown
    let top: Bool
    let modals: Modals

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Radius.xl, style: .continuous) }

    var body: some View {
        shown.content
            .environment(\.closeModal, CloseModal { modals.close(shown.id) })
            .environment(\.surface, .background)
            .background {
                shape
                    .fill(Color.themeBackground)
                    .shadow(.xl, .shadowStrongest)
            }
            .overlay { shape.strokeBorder(Color.themeBorder, lineWidth: 1) }
            .disabled(!top)
            .padding(32)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onAppear { ReachedFields.focusFirst() }
    }
}

/// The fields a click can reach, in reading order, which over a modal are only the top modal's.
enum ReachedFields {
    /// Puts the keys in the top modal's first field, as the system does in a sheet. Its fields are
    /// made a moment after it appears, so it looks again a few times.
    static func focusFirst(tries: Int = 10) {
        guard tries > 0, let window = NSApp.keyWindow else { return }
        guard let first = fields(in: window).first else {
            return DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { focusFirst(tries: tries - 1) }
        }
        window.makeFirstResponder(first)
    }

    /// Puts the keys in the field after `field`, the first again after the last.
    static func focus(after field: NSView) {
        guard let window = field.window else { return }
        let fields = fields(in: window)
        guard let index = fields.firstIndex(of: field) else { return }
        window.makeFirstResponder(fields[(index + 1) % fields.count])
    }

    private static func fields(in window: NSWindow) -> [NSView] {
        guard let root = window.contentView else { return [] }
        return editable(in: root).filter { reached($0, in: root) }.sorted { topLeft(of: $0, in: root) < topLeft(of: $1, in: root) }
    }

    private static func editable(in view: NSView) -> [NSView] {
        guard !view.isHidden else { return [] }
        if let field = view as? NSTextField { return field.isEditable ? [field] : [] }
        if let text = view as? NSTextView { return text.isEditable && !text.isFieldEditor ? [text] : [] }
        return view.subviews.flatMap(editable)
    }

    private static func reached(_ view: NSView, in root: NSView) -> Bool {
        let middle = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        let point = root.superview?.convert(middle, from: nil) ?? middle
        return root.hitTest(point)?.isDescendant(of: view) == true
    }

    private static func topLeft(of view: NSView, in root: NSView) -> Place {
        let rect = view.convert(view.bounds, to: root)
        return Place(y: root.isFlipped ? rect.minY : root.bounds.height - rect.maxY, x: rect.minX)
    }

    private struct Place: Comparable {
        let y: CGFloat
        let x: CGFloat

        static func < (a: Place, b: Place) -> Bool { a.y == b.y ? a.x < b.x : a.y < b.y }
    }
}

#endif
