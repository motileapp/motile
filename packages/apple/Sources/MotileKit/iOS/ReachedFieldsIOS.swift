#if os(iOS)
import UIKit

/// The fields on the screen in front, in reading order, as `ReachedFields` is on the Mac.
@MainActor
enum ReachedFields {
    /// The field typed in last. SwiftUI lets a field go before it tells of its Return.
    private static weak var edited: UIView?
    private static let watching: Void = {
        for name in [UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { note in
                MainActor.assumeIsolated { edited = note.object as? UIView }
            }
        }
    }()

    /// Notes from now on which field is typed in, for `focusNext`.
    static func watch() {
        _ = watching
    }

    /// Puts the keys in the field after the one typed in last, or puts the keyboard away after
    /// the last field, once the system has let go of the one Return was pressed in.
    static func focusNext() {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first,
            let root = front(window.rootViewController)?.view
        else { return }
        let fields = editable(in: root).sorted { place(of: $0) < place(of: $1) }
        guard let current = fields.firstIndex(where: { $0.isFirstResponder || $0 === edited }) else { return }
        guard current + 1 < fields.count else {
            fields[current].resignFirstResponder()
            return
        }
        let next = fields[current + 1]
        DispatchQueue.main.async { next.becomeFirstResponder() }
    }

    private static func front(_ controller: UIViewController?) -> UIViewController? {
        guard let presented = controller?.presentedViewController, !presented.isBeingDismissed else { return controller }
        return front(presented)
    }

    private static func editable(in view: UIView) -> [UIView] {
        guard !view.isHidden, view.alpha > 0, view.layer.opacity > 0 else { return [] }
        if let field = view as? UITextField { return field.isEnabled ? [field] : [] }
        if let text = view as? UITextView { return text.isEditable ? [text] : [] }
        return view.subviews.flatMap(editable)
    }

    private static func place(of view: UIView) -> Place {
        let rect = view.convert(view.bounds, to: nil)
        return Place(y: rect.minY, x: rect.minX)
    }

    private struct Place: Comparable {
        let y: CGFloat
        let x: CGFloat

        static func < (a: Place, b: Place) -> Bool { a.y == b.y ? a.x < b.x : a.y < b.y }
    }
}
#endif
