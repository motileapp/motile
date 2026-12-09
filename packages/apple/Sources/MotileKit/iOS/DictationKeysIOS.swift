#if os(iOS)
import GameController

/// Tells dictation when the shortcut of `command` is let go on a hardware keyboard, for a hold to stop
/// dictating, or Esc, Backspace or Delete goes down while it is held, which drops it: the menu that
/// runs the shortcut only hears it go down.
enum DictationKeyRelease {
    private static var watching: Task<Void, Never>?
    private static let cancelsHeld: [GCKeyCode] = [.escape, .deleteOrBackspace, .deleteForward]

    static func watch(_ store: AppStore, command: String) {
        watching?.cancel()
        guard let keys = store.shortcuts.effective(command).first?.keys, let code = code(keys.key),
              let keyboard = GCKeyboard.coalesced?.keyboardInput, keyboard.button(forKeyCode: code)?.isPressed == true else { return }
        store.dictation.shortcutHeld()
        watching = Task { @MainActor in
            while !Task.isCancelled {
                if cancelsHeld.contains(where: { keyboard.button(forKeyCode: $0)?.isPressed == true }), store.dictation.shortcutCancelled() { return }
                guard keyboard.button(forKeyCode: code)?.isPressed == true else { break }
                try? await Task.sleep(for: .milliseconds(30))
            }
            guard !Task.isCancelled else { return }
            store.dictation.shortcutReleased()
        }
    }

    private static let letters: [Character: GCKeyCode] = [
        "a": .keyA, "b": .keyB, "c": .keyC, "d": .keyD, "e": .keyE, "f": .keyF, "g": .keyG, "h": .keyH, "i": .keyI, "j": .keyJ, "k": .keyK,
        "l": .keyL, "m": .keyM, "n": .keyN, "o": .keyO, "p": .keyP, "q": .keyQ, "r": .keyR, "s": .keyS, "t": .keyT, "u": .keyU, "v": .keyV,
        "w": .keyW, "x": .keyX, "y": .keyY, "z": .keyZ, "0": .zero, "1": .one, "2": .two, "3": .three, "4": .four, "5": .five, "6": .six,
        "7": .seven, "8": .eight, "9": .nine,
    ]

    private static func code(_ key: String) -> GCKeyCode? {
        if key == "space" { return .spacebar }
        guard key.count == 1, let character = key.first else { return nil }
        return letters[character]
    }
}
#endif
