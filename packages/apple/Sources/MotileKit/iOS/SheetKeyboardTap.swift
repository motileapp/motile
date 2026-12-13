#if os(iOS)
import SwiftUI

/// Puts the keyboard away on a tap anywhere in a sheet but on a field, which UIKit leaves up. One
/// tap on the window serves every sheet, those inside sheets too; the tapped view still takes the
/// tap as it happens, and a tap on another field moves the keyboard to it as before. A field is a
/// text input or a `KeyboardZone`: the whole of a field's fill, with its padding and its clear
/// button, which lie outside the system's text view.
struct SheetKeyboardTap: UIViewRepresentable {
    func makeUIView(context: Context) -> Finder { Finder() }

    func updateUIView(_ view: Finder, context: Context) {}

    final class Finder: UIView, UIGestureRecognizerDelegate {
        private lazy var tap: UITapGestureRecognizer = {
            let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
            tap.cancelsTouchesInView = false
            tap.delaysTouchesBegan = false
            tap.delaysTouchesEnded = false
            tap.delegate = self
            return tap
        }()

        override init(frame: CGRect) {
            super.init(frame: frame)
            isUserInteractionEnabled = false
        }

        required init?(coder: NSCoder) { fatalError() }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard let window else {
                tap.view?.removeGestureRecognizer(tap)
                return
            }
            if tap.view !== window { window.addGestureRecognizer(tap) }
        }

        @objc private func tapped() {
            // Only a field's keys go: another view may hold them for its shortcuts.
            guard UIResponder.current is UITextInput else { return }
            Platform.endEditing()
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            var view = touch.view
            var inSheet = false
            while let shown = view {
                if shown is UITextInput || shown is KeepsKeyboard { return false }
                // A sheet's controllers, its root's children too, were presented and have the
                // sheet's presentation. A full screen cover's have none, and the screen's own were
                // never presented, though UIKit gives any controller a sheet's presentation for
                // when it is.
                if let controller = shown.next as? UIViewController, controller.presentingViewController != nil,
                   controller.sheetPresentationController != nil {
                    inSheet = true
                }
                view = shown.superview
            }
            return inSheet && !KeyboardZone.holds(touch)
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            true
        }
    }
}

extension UIResponder {
    /// What has the keys, found as the first responder answers an action sent to no one.
    static var current: UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.reportFirstResponder), to: nil, from: nil, for: nil)
        return found
    }

    private static weak var found: UIResponder?

    @objc private func reportFirstResponder() {
        UIResponder.found = self
    }
}

/// Where a tap leaves the keyboard up, for `SheetKeyboardTap`: a field's fill, behind it.
struct KeyboardZone: UIViewRepresentable {
    func makeUIView(context: Context) -> Zone { Zone() }

    func updateUIView(_ view: Zone, context: Context) {}

    @MainActor private static let zones = NSHashTable<Zone>.weakObjects()

    /// The touch is on a zone, and on nothing over it: the view it went to holds the zone, so a bar
    /// or a sheet in front of a field doesn't keep the keyboard.
    @MainActor static func holds(_ touch: UITouch) -> Bool {
        guard let hit = touch.view else { return false }
        return zones.allObjects.contains { zone in
            zone.isDescendant(of: hit) && !zone.isHiddenOnScreen && zone.bounds.contains(touch.location(in: zone))
        }
    }

    final class Zone: UIView {
        override init(frame: CGRect) {
            super.init(frame: frame)
            isUserInteractionEnabled = false
        }

        required init?(coder: NSCoder) { fatalError() }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { KeyboardZone.zones.add(self) } else { KeyboardZone.zones.remove(self) }
        }

        /// Hidden itself or under a hidden or transparent view, as a field on a page pushed away is.
        var isHiddenOnScreen: Bool {
            var view: UIView? = self
            while let shown = view {
                if shown.isHidden || shown.alpha < 0.01 { return true }
                view = shown.superview
            }
            return false
        }
    }
}
#endif
