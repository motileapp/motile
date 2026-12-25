import Foundation
import Network

#if os(macOS)
import AppKit
#endif

/// Tells the core when the client comes to the front, wakes or changes networks, so that it dials
/// again the moment the client is back instead of waiting to find out. Coming back also looks for
/// a new release, if the last look was a while ago.
final class Lifecycle {
    private weak var store: AppStore?
    private let monitor = NWPathMonitor()
    private var path: String?
    #if os(iOS)
    private var metered: Bool?
    #endif

    func start(_ store: AppStore) {
        self.store = store
        monitor.pathUpdateHandler = { [weak self] path in
            let name = path.status == .satisfied ? path.availableInterfaces.first.map { "\($0.type)" } ?? "up" : "down"
            DispatchQueue.main.async { self?.pathChanged(to: name) }
            #if os(iOS)
            let metered = path.isExpensive || path.isConstrained
            DispatchQueue.main.async { self?.meteredChanged(to: metered) }
            #endif
        }
        monitor.start(queue: DispatchQueue(label: "app.motile.network"))
        sendClock()
        NotificationCenter.default.addObserver(forName: NSLocale.currentLocaleDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            self?.sendClock()
        }
        NotificationCenter.default.addObserver(forName: Platform.becameActive, object: nil, queue: .main) { [weak self] _ in
            self?.cameBack()
        }
        NotificationCenter.default.addObserver(forName: Platform.goesAway, object: nil, queue: .main) { [weak self] _ in
            self?.store?.saveDeletionOffer()
            self?.store?.draftTexts.leaveForFormer()
        }
        NotificationCenter.default.addObserver(forName: Platform.resignsActive, object: nil, queue: .main) { [weak self] _ in
            self?.store?.draftTexts.leaveForFormer()
        }
        #if os(macOS)
        let workspace = NSWorkspace.shared.notificationCenter
        workspace.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            self?.cameBack()
        }
        #endif
    }

    private func cameBack() {
        store?.core.send("foreground")
        store?.updater.checkIfDue()
    }

    /// Tells the core whether the device shows a 12-hour clock, for the times it writes.
    private func sendClock() {
        let format = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .current) ?? ""
        store?.core.send("set_clock", ["hour12": format.contains("a")])
    }

    private func pathChanged(to name: String) {
        defer { path = name }
        guard path != nil, path != name else { return }
        store?.core.send("network_changed")
    }

    #if os(iOS)
    /// Tells the core whether the phone's network costs by the byte, at start and on every change.
    private func meteredChanged(to metered: Bool) {
        guard self.metered != metered else { return }
        self.metered = metered
        store?.core.send("set_metered", ["metered": metered])
    }
    #endif
}
