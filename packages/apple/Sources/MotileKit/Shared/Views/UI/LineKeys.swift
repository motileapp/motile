import SwiftUI

extension EnvironmentValues {
    /// What Return does in the lines to type in inside a view, which `onReturn` says, or false
    /// when it goes on to the next line.
    @Entry var lineReturn: (() -> Bool)?
    /// What the keys `onLineKey` names do in the lines to type in inside a view.
    @Entry var lineKey: ((KeyEquivalent) -> KeyPress.Result)?
    /// What a dropdown's navigator does with the keys of the lines to type in inside a view, which
    /// `onLineNavigate` says.
    @Entry var lineNavigate: ((NavKey, NavMode) -> Bool)?
}

extension View {
    /// What Return does in the lines to type in inside this view, after what an `onReturn` inside
    /// it does, as `onSubmit` is for SwiftUI's own fields. The Mac's `LineField` is AppKit's,
    /// which SwiftUI doesn't tell of `onSubmit`.
    func onReturn(_ action: @escaping () -> Void) -> some View {
        modifier(ReturnAction(action: action))
    }

    /// Return in the lines of a form inside this view, as Linear's forms take it: submits the
    /// form, as its default button does, while it is `ready`, and does nothing until then. On iOS
    /// a line that isn't the form's `last` shows Next and goes on to the next line instead, as
    /// Apple's forms do.
    func onReturn(submitting ready: Bool, last: Bool = true, _ submit: @escaping () -> Void) -> some View {
        modifier(FormReturn(ready: ready, last: last, submit: submit))
    }

    /// Return in the lines inside this view goes on to the next line, as from a title to its
    /// description.
    func returnGoesToNextLine() -> some View {
        modifier(NextLine())
    }

    /// What a key does in the lines to type in inside this view, before the line itself and
    /// before an `onLineKey` around this view, as `onKeyPress` is for SwiftUI's own fields. The
    /// line only takes the key when `action` ignores it. The Mac's `LineField` is AppKit's, whose
    /// editor SwiftUI's `onKeyPress` doesn't keep a key from.
    func onLineKey(_ key: KeyEquivalent, action: @escaping () -> KeyPress.Result) -> some View {
        modifier(LineKeyAction(key: key, action: action))
    }

    #if os(macOS)
    /// Gives a dropdown's navigator the keys of the lines to type in inside this view that a list
    /// over them takes: the arrows, Home, End, Return, Esc and Tab, with where the caret stands,
    /// before the line and an `onLineKey`. The line takes a key `action` doesn't.
    func onLineNavigate(_ action: @escaping (NavKey, NavMode) -> Bool) -> some View {
        environment(\.lineNavigate, action)
    }
    #endif
}

private struct ReturnAction: ViewModifier {
    @Environment(\.lineReturn) private var outer
    let action: () -> Void
    var ready = true

    func body(content: Content) -> some View {
        let (outer, action, ready) = (outer, action, ready)
        content
            .onSubmit {
                guard ready else { return }
                action()
            }
            .environment(\.lineReturn) {
                guard ready else { return true }
                action()
                _ = outer?()
                return true
            }
    }
}

private struct FormReturn: ViewModifier {
    let ready: Bool
    let last: Bool
    let submit: () -> Void

    func body(content: Content) -> some View {
        #if os(iOS)
        if last {
            content.submitLabel(.done).modifier(ReturnAction(action: submit, ready: ready))
        } else {
            content.modifier(NextLine())
        }
        #else
        content.modifier(ReturnAction(action: submit, ready: ready))
        #endif
    }
}

private struct NextLine: ViewModifier {
    func body(content: Content) -> some View {
        #if os(iOS)
        content
            .submitLabel(.next)
            .onAppear { ReachedFields.watch() }
            .onSubmit { ReachedFields.focusNext() }
        #else
        content.environment(\.lineReturn) { false }
        #endif
    }
}

private struct LineKeyAction: ViewModifier {
    @Environment(\.lineKey) private var outer
    let key: KeyEquivalent
    let action: () -> KeyPress.Result

    func body(content: Content) -> some View {
        let (outer, key, action) = (outer, key, action)
        #if os(macOS)
        content
            .environment(\.lineKey) { pressed in
                if pressed == key, action() == .handled { return .handled }
                return outer?(pressed) ?? .ignored
            }
        #else
        content.onKeyPress(key, action: action)
        #endif
    }
}
