#if os(iOS)
import SwiftUI

/// The modifiers the key bar holds for the next key or character, while they are lit.
@Observable
final class ScreenHeldKeys {
    var control = false
    var alt = false
    var meta = false
    /// The server is a Mac, whose alt and meta keys are option and command.
    var mac = true

    /// The codes of the modifiers held, in the order they go down.
    var codes: [String] {
        [control ? "ControlLeft" : nil, alt ? "AltLeft" : nil, meta ? "MetaLeft" : nil].compactMap { $0 }
    }

    func release() {
        control = false
        alt = false
        meta = false
    }
}

/// The keys a phone's keyboard lacks, over it: escape, tab, the modifiers, which hold for the next
/// key, the arrows, which repeat while held, and paste, in a row that scrolls, and one at the end
/// that puts the keyboard away.
struct ScreenKeyBar: View {
    let held: ScreenHeldKeys
    let key: (String) -> Void
    let paste: () -> Void
    let hide: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            PanelLine()
            HStack(spacing: 0) {
                keyRow
                ActionButton(icon: .keyboardOff, help: "Hide the keyboard", variant: .secondary, size: .regular, action: hide)
                    .padding(.horizontal, 6)
            }
        }
        .background(Color.themeBackgroundSecondary)
        .environment(\.surface, .secondary)
    }

    private var keyRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ActionButton("esc", size: .regular) { key("Escape") }
                ActionButton("tab", size: .regular) { key("Tab") }
                ActionButton("ctrl", size: .regular, selected: held.control) { held.control.toggle() }
                ActionButton(held.mac ? "opt" : "alt", size: .regular, selected: held.alt) { held.alt.toggle() }
                ActionButton(held.mac ? "cmd" : "super", size: .regular, selected: held.meta) { held.meta.toggle() }
                arrow(.arrowLeft, "Left", "ArrowLeft")
                arrow(.arrowUp, "Up", "ArrowUp")
                arrow(.arrowDown, "Down", "ArrowDown")
                arrow(.arrowRight, "Right", "ArrowRight")
                ActionButton("Paste", size: .regular, action: paste)
            }
            .padding(6)
        }
    }

    private func arrow(_ symbol: Symbol, _ help: String, _ code: String) -> some View {
        ActionButton(icon: symbol, help: help, variant: .secondary, size: .regular) { key(code) }
            .repeating()
    }
}
#endif
