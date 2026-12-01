import SwiftUI

/// The chevron of what opens and closes. It turns at once, even inside the press's fading light.
struct Chevron: View {
    let open: Bool
    var size: IconSize = .sm
    var trimmed = false

    var body: some View {
        Image(open ? .chevronDown : .chevronRight, size: size, trimmed: trimmed)
            .transaction { $0.animation = nil }
    }
}
