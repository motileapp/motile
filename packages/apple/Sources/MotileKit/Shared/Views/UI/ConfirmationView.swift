import SwiftUI

/// A confirmation as a modal on the Mac: its title and message, the words to type when it asks for
/// them, the button that lets it go, then its answers. On iOS it is a sheet, for one that asks for
/// words, whose words the system's alert can't set apart, and which wouldn't take the keyboard on
/// opening.
struct ConfirmationView: View {
    /// How wide its text is at least. Its buttons widen it when they need more.
    private static let textWidth: CGFloat = 360

    @Environment(\.closeModal) private var close
    let confirmation: Confirmation
    @State private var buttonsWidth: CGFloat = 0
    @State private var text = ""
    @FocusState private var typing: Bool

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            Text(confirmation.title)
                .font(.ui(.lg, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            details
            buttons
                .fixedSize()
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { buttonsWidth = $0 }
                .frame(maxWidth: .infinity, alignment: .trailing)
                .padding(.top, 22)
        }
        .frame(width: max(Self.textWidth, buttonsWidth), alignment: .leading)
        .padding(20)
        #else
        // As the app's other sheets that edit something: the system's list with the field as a row,
        // the x that lets it go and the check that answers in the bar. Nothing takes the keyboard
        // until the field is tapped.
        let last = confirmation.answers.last
        NavigationStack {
            SettingsList(endsOnFooter: true) {
                Section {
                    if let typed = confirmation.typed {
                        TextField(typed, text: $text)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .submitLabel(.done)
                            .onSubmit { if let last, confirmation.matches(text) { answer(last) } }
                    }
                    ForEach(Array(confirmation.answers.dropLast().enumerated()), id: \.offset) { _, other in
                        Button(other.title, role: other.variant == .danger ? .destructive : nil) { answer(other) }
                    }
                } footer: {
                    VStack(alignment: .leading, spacing: 8) {
                        if !confirmation.message.isEmpty { Text(confirmation.message) }
                        if let typed = confirmation.typed { typingPrompt(typed) }
                    }
                    .textSelection(.enabled)
                }
            }
            .navigationTitle(confirmation.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
                if let last {
                    ToolbarItem(placement: .confirmationAction) {
                        let deletes = last.variant == .danger
                        SheetConfirmButton(last.title, symbol: deletes ? .trash2 : .check, destructive: deletes) { answer(last) }
                            .disabled(!confirmation.matches(text))
                    }
                }
            }
        }
        .presentationDetents([.medium])
        .presentationDragIndicator(.visible)
        #endif
    }

    /// What it means, then the words to type when it asks for them, which take the keyboard at once
    /// on the Mac.
    @ViewBuilder private var details: some View {
        if !confirmation.message.isEmpty {
            Text(confirmation.message)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .lineSpacing(2)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
                .padding(.top, 6)
        }
        if let typed = confirmation.typed {
            typingPrompt(typed)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
                .padding(.top, 14)
            InputField(typed, text: $text, focus: $typing)
                .padding(.top, 8)
                .onAppear { typing = true }
        }
    }

    /// The words to type stand out from what asks for them.
    private func typingPrompt(_ typed: String) -> Text {
        Text("Type “") + Text(typed).foregroundColor(Color.themeDestructive).fontWeight(.semibold) + Text("” to confirm.")
    }

    private func answer(_ answer: Answer) {
        close()
        answer.action()
    }

    private func answerButton(_ answer: Answer, last: Bool, fills: Bool = false, margin: EdgeInsets = EdgeInsets()) -> some View {
        let button = ActionButton(answer.title, variant: answer.variant, fills: fills, margin: margin) { self.answer(answer) }
        return Group {
            if last {
                button.keyboardShortcut(.defaultAction)
                    .disabled(!confirmation.matches(text))
            } else {
                button
            }
        }
    }

    private var buttons: some View {
        let count = confirmation.answers.count + 1
        return HStack(spacing: 0) {
            ActionButton(
                confirmation.dismissal, variant: confirmation.answers.isEmpty ? .primary : .ghost, margin: .sharing(8, at: 0, of: count)
            ) { close() }
            .keyboardShortcut(confirmation.answers.isEmpty ? .defaultAction : .cancelAction)
            ForEach(Array(confirmation.answers.enumerated()), id: \.offset) { index, answer in
                answerButton(answer, last: index == confirmation.answers.count - 1, margin: .sharing(8, at: index + 1, of: count))
            }
        }
    }
}
