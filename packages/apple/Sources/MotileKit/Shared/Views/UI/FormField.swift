import SwiftUI

/// A field of a form on the Mac: its name above it, and what it is for, or why it failed, below it.
struct FormField<Content: View>: View {
    let title: String
    var caption: String?
    var failure: String?
    let content: Content

    init(_ title: String, caption: String? = nil, failure: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.caption = caption
        self.failure = failure
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.ui(.xs, weight: .medium))
                .padding(.horizontal, 4)
            content
            if let caption = failure ?? caption {
                Text(caption)
                    .font(.ui(.xs))
                    .foregroundStyle(failure == nil ? Color.themeMutedStrongerForeground : Color.themeDestructive)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
            }
        }
    }
}
