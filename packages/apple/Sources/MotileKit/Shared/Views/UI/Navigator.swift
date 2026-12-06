import SwiftUI

/// The keys of every list that drops from a control, as Base UI's menus and comboboxes have them:
/// the arrows move one highlight that wraps round and skips what is off, Home and End go to the
/// ends, letters typed find a row, Enter picks, Esc closes, and → and ← go into and out of a
/// submenu or the next column. It holds no rows, only which one is lit, so a view drives it with
/// its rows each time. `fixtures/navigator.json` holds it to what the Rust and Kotlin ones do.
struct Navigator {
    /// How long typed letters keep adding up to one search.
    static let typingPause = Duration.milliseconds(500)

    private(set) var highlighted: Int?
    private var typed = ""
    private var typedAt: ContinuousClock.Instant?
    private var typedFrom: Int?

    func isHighlighted(_ index: Int) -> Bool {
        highlighted == index
    }

    /// Starts on the row that is chosen, or the first when the keys opened it, or none, as a click
    /// opens a menu with nothing lit until the first arrow.
    mutating func open(items: [NavItem], chosen: Int?, fromKeys: Bool) {
        self = Navigator()
        let chosen = chosen.flatMap { Self.isEnabled($0, in: items) ? $0 : nil }
        highlighted = chosen ?? (fromKeys ? Self.first(items) : nil)
    }

    mutating func set(_ index: Int?) {
        highlighted = index
        typed = ""
        typedAt = nil
    }

    /// Lights the first row, as a search does with what it finds.
    mutating func highlightFirst(_ items: [NavItem]) {
        set(Self.first(items))
    }

    /// Lets go of a row that is gone or off now that the rows changed.
    mutating func fit(_ items: [NavItem]) {
        guard let highlighted, !Self.isEnabled(highlighted, in: items) else { return }
        self.highlighted = nil
    }

    /// The pointer lights the row it is over, which the keys go on from.
    mutating func hover(_ index: Int, items: [NavItem]) {
        guard Self.isEnabled(index, in: items) else { return }
        highlighted = index
    }

    /// The pointer left the row: nothing is lit, as in Base UI's menus.
    mutating func leave(_ index: Int) {
        guard highlighted == index else { return }
        highlighted = nil
    }

    mutating func key(_ key: NavKey, items: [NavItem], mode: NavMode, now: ContinuousClock.Instant = .now) -> NavOutcome {
        let searching = mode != .menu
        let typing = !typed.isEmpty && typedAt.map { $0.duration(to: now) <= Self.typingPause } == true
        switch key {
        case .up:
            return step(items, forward: false)
        case .down:
            return step(items, forward: true)
        case .home, .end:
            if case .search(_, _, empty: false) = mode { return .ignored }
            return go(key == .home ? Self.first(items) : Self.last(items))
        case .enter:
            return activate()
        case .space:
            guard !searching else { return .ignored }
            return typing ? typeSelect(" ", items: items, now: now) : activate()
        case .escape, .tab:
            return .close
        case .right:
            if case .search(_, atEnd: false, _) = mode { return .ignored }
            return .into
        case .left:
            if case .search(atStart: false, _, _) = mode { return .ignored }
            return .out
        case .char(let letters):
            guard !searching else { return .ignored }
            return typeSelect(letters, items: items, now: now)
        }
    }

    private func activate() -> NavOutcome {
        highlighted.map(NavOutcome.activate) ?? .ignored
    }

    private mutating func go(_ index: Int?) -> NavOutcome {
        guard let index else { return .ignored }
        set(index)
        return .moved
    }

    private mutating func step(_ items: [NavItem], forward: Bool) -> NavOutcome {
        let enabled = Self.enabled(items)
        guard !enabled.isEmpty else { return .ignored }
        let at = highlighted.flatMap { enabled.firstIndex(of: $0) }
        let next = switch (at, forward) {
        case (nil, true): 0
        case (nil, false): enabled.count - 1
        case (let at?, true): (at + 1) % enabled.count
        case (let at?, false): (at + enabled.count - 1) % enabled.count
        }
        return go(enabled[next])
    }

    /// Lights the row that starts with what was typed, from the one after the row lit when the
    /// typing began. The same letter typed again goes on to the next row with it.
    private mutating func typeSelect(_ letters: String, items: [NavItem], now: ContinuousClock.Instant) -> NavOutcome {
        if typedAt.map({ $0.duration(to: now) > Self.typingPause }) ?? true {
            typed = ""
            typedFrom = highlighted
        }
        typed += letters.lowercased()
        typedAt = now
        let repeated = typed.first.flatMap { first in typed.allSatisfy { $0 == first } ? String(first) : nil }
        let found = Self.starting(with: typed, in: items, after: typedFrom)
            ?? repeated.flatMap { Self.starting(with: $0, in: items, after: highlighted) }
        guard let found else { return .ignored }
        highlighted = found
        return .moved
    }

    private static func isEnabled(_ index: Int, in items: [NavItem]) -> Bool {
        items.indices.contains(index) && items[index].enabled
    }

    private static func enabled(_ items: [NavItem]) -> [Int] {
        items.indices.filter { items[$0].enabled }
    }

    private static func first(_ items: [NavItem]) -> Int? {
        items.firstIndex { $0.enabled }
    }

    private static func last(_ items: [NavItem]) -> Int? {
        items.lastIndex { $0.enabled }
    }

    /// The first row that can be picked after `after`, going round, whose label starts with `typed`.
    private static func starting(with typed: String, in items: [NavItem], after: Int?) -> Int? {
        let enabled = enabled(items)
        let start = min(after.flatMap { enabled.firstIndex(of: $0) }.map { $0 + 1 } ?? 0, enabled.count)
        return (enabled[start...] + enabled[..<start]).first { items[$0].label.lowercased().hasPrefix(typed) }
    }
}

/// A row as the keys see it: the words typing finds it by, and whether it can be picked.
struct NavItem {
    let label: String
    var enabled = true

    init(_ label: String, enabled: Bool = true) {
        self.label = label
        self.enabled = enabled
    }
}

enum NavKey: Equatable {
    case up, down, home, end, enter, space, escape, tab, left, right
    case char(String)

    /// The key typed, unless it is a key the list has no use for or one held with ⌘, ⌃ or ⌥,
    /// which are shortcuts.
    init?(key: KeyEquivalent, characters: String, modifiers: EventModifiers) {
        guard modifiers.isDisjoint(with: [.command, .control, .option]) else { return nil }
        switch key {
        case .upArrow: self = .up
        case .downArrow: self = .down
        case .home, .pageUp: self = .home
        case .end, .pageDown: self = .end
        case .return: self = .enter
        case .space: self = .space
        case .escape: self = .escape
        case .tab: self = .tab
        case .leftArrow: self = .left
        case .rightArrow: self = .right
        default:
            guard let typed = Self.typed(characters) else { return nil }
            self = .char(typed)
        }
    }

    init?(_ press: KeyPress) {
        self.init(key: press.key, characters: press.characters, modifiers: press.modifiers)
    }

    #if os(macOS)
    init?(_ event: NSEvent) {
        let flags = event.modifierFlags
        guard flags.isDisjoint(with: [.command, .control, .option]) else { return nil }
        switch event.keyCode {
        case 126: self = .up
        case 125: self = .down
        case 115, 116: self = .home
        case 119, 121: self = .end
        case 36, 76: self = .enter
        case 49: self = .space
        case 53: self = .escape
        case 48: self = .tab
        case 123: self = .left
        case 124: self = .right
        default:
            guard let typed = Self.typed(event.characters ?? "") else { return nil }
            self = .char(typed)
        }
    }
    #endif

    /// Letters, digits and signs, never a control character or a function key's.
    private static func typed(_ characters: String) -> String? {
        let scalars = characters.unicodeScalars
        guard !scalars.isEmpty,
              scalars.allSatisfy({ !CharacterSet.whitespacesAndNewlines.union(.controlCharacters).contains($0) && !(0xF700...0xF8FF).contains($0.value) })
        else { return nil }
        return characters
    }
}

/// Who has the keys: the list itself, which finds rows by the letters typed, or a search field
/// over it, which types them and gives the list only the arrows, Enter and Esc. → and ← leave the
/// field only from the end and the start of what it holds.
enum NavMode: Equatable {
    case menu
    case search(atStart: Bool, atEnd: Bool, empty: Bool)
}

enum NavOutcome: Equatable {
    /// The highlight moved by the keys, to be scrolled into sight.
    case moved
    /// The row was picked. Whether the list closes is the view's to say: a check stays open.
    case activate(Int)
    case close
    /// → on the row: into its submenu, or on to the next column.
    case into
    /// ←: out of the submenu, or back to the column before.
    case out
    case ignored
}
