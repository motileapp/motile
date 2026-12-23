import SwiftUI

/// The line in place of a list that has nothing to show.
struct EmptyNote: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedStrongerForeground)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 24)
            #if os(iOS)
            .padding(.vertical, 28)
            #endif
    }
}
