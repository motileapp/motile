import SwiftUI

/// A confirmation as a modal on the Mac: its title and message, the words to type when it asks for
/// them, the button that lets it go, then its answers. On iOS it is a sheet, for one that asks for
/// words, whose words the system's alert can't set apart.
struct ConfirmationView: View {
    /// How wide its text is at least. Its buttons widen it when they need more.
    private static let textWidth: CGFloat = 360

    @Environment(\.closeModal) private var close
    let confirmation: Confirmation
    @State private var buttonsWidth: CGFloat = 0
    @State private var text = ""
    @FocusState private var typing: Bool

    #if os(iOS)
    /// The sheet's height, to fit what it shows below its bar.
    @State private var height: CGFloat = 320
    #endif

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            Text(confirmation.title)
                .font(.ui(.lg, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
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
        // As the app's other sheets that do one thing: its title in the bar with the x that lets it
        // go, as tall as what it shows, and its answers across its bottom.
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) {
                details
                VStack(spacing: 8) {
                    ForEach(Array(confirmation.answers.enumerated()), id: \.offset) { index, answer in
                        answerButton(answer, last: index == confirmation.answers.count - 1, fills: true)
                    }
                }
                .padding(.top, 22)
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 20)
            .fixedSize(horizontal: false, vertical: true)
            // Under its bar, without the room at its bottom: that is the keyboard's while the field
            // has it, which a taller sheet would take more of, without end. The sheet adds the
            // home indicator's room itself.
            .onGeometryChange(for: CGFloat.self) { $0.size.height + $0.safeAreaInsets.top } action: { height = $0 }
            .frame(maxHeight: .infinity, alignment: .top)
            .navigationTitle(confirmation.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() } }
        }
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        #endif
    }

    /// What it means, then the words to type when it asks for them.
    @ViewBuilder private var details: some View {
        if !confirmation.message.isEmpty {
            Text(confirmation.message)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .lineSpacing(2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, Platform.name == "macos" ? 6 : 0)
        }
        if let typed = confirmation.typed {
            // The words to type stand out from what asks for them.
            (Text("Type “") + Text(typed).foregroundColor(Color.themeDestructive).fontWeight(.semibold) + Text("” to confirm."))
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 14)
            InputField(typed, text: $text, focus: $typing)
                .padding(.top, 8)
                .onAppear { typing = true }
        }
    }

    private func answerButton(_ answer: Answer, last: Bool, fills: Bool = false, margin: EdgeInsets = EdgeInsets()) -> some View {
        let button = ActionButton(answer.title, variant: answer.variant, fills: fills, margin: margin) {
            close()
            answer.action()
        }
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
