import SwiftUI

/// Whether the client follows the system's light or dark appearance, or keeps one of them.
enum Appearance: String, CaseIterable, Identifiable {
    case system, light, dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    var symbol: Symbol {
        switch self {
        case .system: .monitor
        case .light: .sun
        case .dark: .moon
        }
    }

    static var current: Appearance {
        Appearance(rawValue: UserDefaults.standard.string(forKey: "appearance") ?? "") ?? .system
    }

    static func choose(_ appearance: Appearance) {
        UserDefaults.standard.set(appearance.rawValue, forKey: "appearance")
    }

    func apply() {
        #if os(macOS)
        switch self {
        case .system: NSApp.appearance = nil
        case .light: NSApp.appearance = NSAppearance(named: .aqua)
        case .dark: NSApp.appearance = NSAppearance(named: .darkAqua)
        }
        #else
        let style: UIUserInterfaceStyle =
            switch self {
            case .system: .unspecified
            case .light: .light
            case .dark: .dark
            }
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            for window in scene.windows { window.overrideUserInterfaceStyle = style }
        }
        #endif
    }
}
