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

    /// The store of the window in front, or of the one last in front.
    private(set) var front: AppStore?
    @ObservationIgnored private(set) var primary: AppStore?
    @ObservationIgnored private var shown: [ObjectIdentifier: Shown] = [:]
    @ObservationIgnored private var openWindow: OpenWindowAction?

    func start(_ primary: AppStore, openWindow: OpenWindowAction) {
        self.primary = primary
        self.openWindow = openWindow
        front = front ?? primary
        follow(primary)
    }

    /// The store of a window that opened beside the others.
    func opened(_ store: AppStore) {
        follow(store)
        store.startBeside()
    }

    func attach(_ store: AppStore, to window: NSWindow) {
        shown[ObjectIdentifier(store)] = Shown(window: window, store: store)
        if window.isKeyWindow { front = store }
    }

    func closed(_ store: AppStore) {
        shown[ObjectIdentifier(store)] = nil
        store.windowClosed()
        guard front === store else { return }
        front = NSApp.keyWindow.flatMap(owner(of:)) ?? shown.values.first?.store ?? primary
    }

    func becameKey(_ window: NSWindow) {
        guard let store = owner(of: window), front !== store else { return }
        front = store
    }

    /// Opens another window: the first one's again if it was closed, else a new one.
    func openNew() {
        guard let primary, let openWindow else { return }
        MainActor.assumeIsolated {
            guard window(of: primary) != nil else { return openWindow(id: MainWindow.id) }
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
        private var becameKey: NSObjectProtocol?

        init(store: AppStore) {
            self.store = store
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let becameKey { NotificationCenter.default.removeObserver(becameKey) }
            becameKey = nil
            guard let window else { return }
            MacWindows.shared.attach(store, to: window)
            becameKey = NotificationCenter.default.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { notification in
                guard let window = notification.object as? NSWindow else { return }
                MainActor.assumeIsolated { MacWindows.shared.becameKey(window) }
            }
        }
    }
}
#endif
