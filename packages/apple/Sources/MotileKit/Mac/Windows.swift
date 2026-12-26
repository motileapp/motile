#if os(macOS)
import AppKit
import SwiftUI

/// The Mac app's windows, each with a store of its own on the first one's core, and the one in
/// front, whose store the menus, the keys and the notifications act on.
@Observable
final class MacWindows {
    static let shared = MacWindows()

    private struct Shown {
        weak var window: NSWindow?
        let store: AppStore
    }

    /// A window as the app last left it: what it showed and where. The first window's store takes
    /// the `main` one at the next launch, and the others open beside it.
    private struct Saved: Codable {
        let selection: String
        let frame: String
        var main: Bool
    }

    private static let savedKey = "windows"

    /// The store of the window in front, or of the one last in front.
    private(set) var front: AppStore?
    @ObservationIgnored private(set) var primary: AppStore?
    @ObservationIgnored private var shown: [ObjectIdentifier: Shown] = [:]
    @ObservationIgnored private var openWindow: OpenWindowAction?
    /// The windows of the last launch that open again, by the value each opens with.
    @ObservationIgnored private var reopening: [UUID: Saved] = [:]
    /// The stores of the windows that opened again, back to front, nil for the first window's.
    @ObservationIgnored private var stack: [UUID?] = []
    @ObservationIgnored private var reopened: [UUID: AppStore] = [:]
    @ObservationIgnored private var primaryClosed = false
    @ObservationIgnored private var primaryPlaced = false
    @ObservationIgnored private var quitting = false
    @ObservationIgnored private lazy var saved: [Saved] = {
        guard ProcessInfo.processInfo.environment["MOTILE_DEMO"] != "1" else { return [] }
        let data = UserDefaults.standard.data(forKey: Self.savedKey)
        return data.flatMap { try? JSONDecoder().decode([Saved].self, from: $0) } ?? []
    }()

    /// What the windows that open again beside the first one showed.
    var reopeningSelections: [String] { saved.filter { !$0.main }.map(\.selection) }

    func start(_ primary: AppStore, openWindow: OpenWindowAction) {
        self.primary = primary
        self.openWindow = openWindow
        front = front ?? primary
        follow(primary)
        reopenSaved()
    }

    /// What a window of the last launch that opens again showed.
    func restoring(_ id: UUID?) -> String? {
        id.flatMap { reopening[$0]?.selection }
    }

    /// The store of a window that opened beside the others.
    func opened(_ store: AppStore, as id: UUID?) {
        if let id, reopening[id] != nil { reopened[id] = store }
        follow(store)
        store.startBeside()
    }

    func attach(_ store: AppStore, to window: NSWindow) {
        shown[ObjectIdentifier(store)] = Shown(window: window, store: store)
        window.isRestorable = false
        if let (id, saved) = reopening.first(where: { reopened[$0.key] === store }) {
            reopening[id] = nil
            place(window, at: saved.frame)
        }
        if store.isPrimary, !primaryPlaced {
            primaryPlaced = true
            if let main = saved.first(where: \.main) { place(window, at: main.frame) }
        }
        if window.isKeyWindow { front = store }
        if store === primary, primaryClosed {
            primaryClosed = false
            store.windowReopened()
        }
        restack()
        save()
    }

    func closed(_ store: AppStore) {
        guard shown[ObjectIdentifier(store)] != nil else { return }
        let last = shown.values.allSatisfy { $0.store === store || $0.window == nil }
        shown[ObjectIdentifier(store)] = nil
        if store === primary { primaryClosed = true }
        store.windowClosed(opensAgain: last || quitting)
        // The app quits with its last window, which is kept as it was.
        if !last { save() }
        guard front === store else { return }
        front = NSApp.keyWindow.flatMap(owner(of:)) ?? shown.values.first?.store ?? primary
    }

    /// The window came to the front, or opened again after it was closed.
    func becameKey(_ window: NSWindow, of store: AppStore) {
        guard shown[ObjectIdentifier(store)] != nil else { return attach(store, to: window) }
        save()
        guard front !== store else { return }
        front = store
    }

    /// The app quits: what the windows show is kept as it is now, before they close.
    func quit() {
        save()
        quitting = true
    }

    /// Opens another window: the first one's again on a new draft if it was closed, else a new one.
    func openNew() {
        guard let primary, let openWindow else { return }
        MainActor.assumeIsolated {
            guard window(of: primary) != nil else {
                primary.openEmptyDraft()
                return openWindow(id: MainWindow.id)
            }
            openWindow(id: ExtraWindow.id, value: UUID())
        }
    }

    /// Brings the store's window forward, or the first window's, opened again if it was closed.
    func bringForward(_ store: AppStore) {
        NSApp.activate(ignoringOtherApps: true)
        guard let window = window(of: store) else {
            guard store === primary, let openWindow else { return }
            return MainActor.assumeIsolated { openWindow(id: MainWindow.id) }
        }
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
    }

    /// Keeps the open windows, back to front, for the next launch: what each shows and where. One
    /// that just opened isn't in the system's order yet, and is the one in front.
    /// The first window's store takes the `main` one, which is another's when its window is closed.
    func save() {
        guard !quitting, reopening.isEmpty, let primary else { return }
        let ordered = NSApp.orderedWindows
        let open = shown.values.compactMap { shown in shown.window.map { ($0, shown.store) } }
            .sorted { (ordered.firstIndex(of: $0.0) ?? -1) > (ordered.firstIndex(of: $1.0) ?? -1) }
        guard !open.isEmpty else { return }
        var saved = open.map { window, store in
            Saved(selection: store.keptSelection, frame: NSStringFromRect(window.frame), main: store === primary)
        }
        if !saved.contains(where: \.main) { saved[0].main = true }
        let defaults = UserDefaults.standard
        defaults.set(try? JSONEncoder().encode(saved), forKey: Self.savedKey)
        if let main = saved.first(where: \.main) { defaults.set(main.selection, forKey: "selection") }
    }

    /// Opens the windows the app last had beside the first one, in their order.
    private func reopenSaved() {
        guard let openWindow, saved.count > 1 else { return }
        stack = saved.map { $0.main ? nil : UUID() }
        for (id, window) in zip(stack, saved) {
            guard let id else { continue }
            reopening[id] = window
        }
        MainActor.assumeIsolated {
            for id in stack.compactMap({ $0 }) {
                openWindow(id: ExtraWindow.id, value: id)
            }
        }
        // A window that never opens doesn't hold the others' order and keeping up.
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in
            guard let self, !self.reopening.isEmpty else { return }
            self.reopening = [:]
            self.restack()
        }
    }

    /// Moves a window to where it was, once SwiftUI has finished setting it up.
    private func place(_ window: NSWindow, at frame: String) {
        let frame = NSRectFromString(frame)
        guard !frame.isEmpty else { return }
        DispatchQueue.main.async { [weak window] in window?.setFrame(frame, display: true) }
    }

    /// Once every window of the last launch has opened again, puts them back in their order.
    private func restack() {
        guard !stack.isEmpty, reopening.isEmpty else { return }
        let stores = stack.map { id in id.map { reopened[$0] } ?? primary }
        stack = []
        reopened = [:]
        let windows = stores.compactMap { $0.flatMap(window(of:)) }
        DispatchQueue.main.async {
            windows.forEach { $0.orderFront(nil) }
            windows.last?.makeKey()
        }
    }

    /// The store whose window shows the thread.
    func store(showing threadID: String) -> AppStore? {
        shown.values.first { $0.window != nil && $0.store.shows(threadID) }?.store
    }

    private func owner(of window: NSWindow) -> AppStore? {
        shown.values.first { $0.window === window }?.store
    }

    private func window(of store: AppStore) -> NSWindow? {
        shown[ObjectIdentifier(store)]?.window
    }

    private func follow(_ store: AppStore) {
        store.opensWindow = { [weak self] in self?.openNew() }
        store.isFront = { [weak self, weak store] in self?.front === store }
        store.selectionKept = { [weak self] in self?.save() }
        store.showsElsewhere = { [weak self] threadID in
            guard let self, let other = self.store(showing: threadID) else { return false }
            self.bringForward(other)
            return true
        }
    }
}

/// Tells the windows' registry which window the view is in, and when that window is in front.
struct WindowTracker: NSViewRepresentable {
    let store: AppStore

    func makeNSView(context: Context) -> TrackerView { TrackerView(store: store) }

    func updateNSView(_ view: TrackerView, context: Context) {}

    final class TrackerView: NSView {
        let store: AppStore
        private var observers: [NSObjectProtocol] = []

        init(store: AppStore) {
            self.store = store
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            guard let window else { return }
            MacWindows.shared.attach(store, to: window)
            let center = NotificationCenter.default
            let store = store
            observers.append(center.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { notification in
                guard let window = notification.object as? NSWindow else { return }
                MainActor.assumeIsolated { MacWindows.shared.becameKey(window, of: store) }
            })
            observers.append(center.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { _ in
                MainActor.assumeIsolated { MacWindows.shared.closed(store) }
            })
            for moved in [NSWindow.didMoveNotification, NSWindow.didResizeNotification, NSWindow.didEndLiveResizeNotification] {
                observers.append(center.addObserver(forName: moved, object: window, queue: .main) { notification in
                    // A resize by hand is kept once it ends.
                    let resizing = (notification.object as? NSWindow)?.inLiveResize == true
                    guard moved == NSWindow.didEndLiveResizeNotification || !resizing else { return }
                    MainActor.assumeIsolated { MacWindows.shared.save() }
                })
            }
        }
    }
}
#endif
