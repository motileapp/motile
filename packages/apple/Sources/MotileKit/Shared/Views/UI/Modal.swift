import SwiftUI

/// Closes the modal a view lies in.
struct CloseModal {
    let action: () -> Void

    func callAsFunction() { action() }
}

extension EnvironmentValues {
    @Entry var closeModal = CloseModal {}
}

/// What `asking` puts to the user: a title, what it means, and the answers besides the one that
/// lets it go. The last answer is the one Return picks.
struct Confirmation {
    let title: String
    var message = ""
    var answers: [Answer] = []
    /// What the button that lets it go says.
    var dismissal = "Cancel"
    /// Words the user types before the last answer can be picked, for what can't be undone and
    /// would cost too much to do by mistake.
    var typed: String?

    /// Whether `text` is the words to type, as they were meant, whatever their case and the
    /// spaces around them.
    func matches(_ text: String) -> Bool {
        guard let typed else { return true }
        return text.trimmingCharacters(in: .whitespaces).caseInsensitiveCompare(typed) == .orderedSame
    }
}

struct Answer {
    let title: String
    var variant: ButtonVariant = .primary
    let action: () -> Void
}

extension View {
    /// Shows the content while `item` is set: our own modal over the window on the Mac, a sheet on
    /// iOS. The content closes it with `closeModal`.
    func modal<Item: Identifiable, Content: View>(item: Binding<Item?>, @ViewBuilder content: @escaping (Item) -> Content) -> some View {
        #if os(macOS)
        modifier(ModalPresenter(item: item, content: content))
        #else
        sheet(item: item) { content($0).sheetSurface() }
        #endif
    }

    func modal<Content: View>(isPresented: Binding<Bool>, @ViewBuilder content: @escaping () -> Content) -> some View {
        #if os(macOS)
        modal(item: Binding { isPresented.wrappedValue ? Presented() : nil } set: { isPresented.wrappedValue = $0 != nil }) { _ in content() }
        #else
        sheet(isPresented: isPresented) { content().sheetSurface() }
        #endif
    }

    /// Asks before something happens, while `item` is set: our own modal on the Mac, the system's
    /// alert on iOS, untinted so that its last answer stands out from the dismissal.
    func asking<Item: Identifiable>(_ item: Binding<Item?>, _ confirmation: @escaping (Item) -> Confirmation) -> some View {
        #if os(macOS)
        modal(item: item) { ConfirmationView(confirmation: confirmation($0)) }
        #else
        modifier(AskingAlert(item: item, confirmation: confirmation))
                #endif
    }
}

#if os(iOS)
/// The system's alert that asks, or our own sheet for one that asks for words to type.
private struct AskingAlert<Item: Identifiable>: ViewModifier {
    @Binding var item: Item?
    let confirmation: (Item) -> Confirmation

    /// It asks for words, so it is our own sheet, which sets them apart.
    private var typing: Bool {
        item.map { confirmation($0).typed != nil } ?? false
    }

    func body(content: Content) -> some View {
        content.background {
            Color.clear.alert(
                item.map { confirmation($0).title } ?? "",
                isPresented: Binding { item != nil && !typing } set: { if !$0 { item = nil } },
                presenting: item
            ) { shown in
                let asked = confirmation(shown)
                ForEach(Array(asked.answers.reversed().enumerated()), id: \.offset) { index, answer in
                    if answer.variant == .danger {
                        Button(answer.title, role: .destructive, action: answer.action)
                    } else if index == 0 {
                        Button(answer.title, action: answer.action)
                            .keyboardShortcut(.defaultAction)
                    } else {
                        Button(answer.title, action: answer.action)
                    }
                }
                Button(asked.dismissal, role: .cancel) {}
            } message: { shown in
                Text(confirmation(shown).message)
            }
            .tint(nil)
        }
        .sheet(isPresented: Binding { item != nil && typing } set: { if !$0 { item = nil } }) {
            if let shown = item {
                ConfirmationView(confirmation: confirmation(shown))
                    .environment(\.closeModal, CloseModal { item = nil })
                    .sheetSurface()
            }
        }
    }
}
#endif

private struct Presented: Identifiable {
    var id: Int { 0 }
}
