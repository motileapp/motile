#if os(iOS)
import SwiftUI

/// The system's subtitle under a bar's title, which iOS draws from iOS 26.
enum BarSubtitle {
    static var shown: Bool {
        guard #available(iOS 26, *) else { return false }
        return true
    }
}

extension View {
    /// `subtitle` under the bar's title, where the system draws one; nothing for an empty one.
    @ViewBuilder func barSubtitle(_ subtitle: String) -> some View {
        if #available(iOS 26, *), !subtitle.isEmpty {
            navigationSubtitle(subtitle)
        } else {
            self
        }
    }
}
#endif
