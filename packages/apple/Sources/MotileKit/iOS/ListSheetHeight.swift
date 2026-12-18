#if os(iOS)
import SwiftUI

extension View {
    /// Keeps `height` at how tall this list is once laid out: its rows, its margins and the bar over
    /// it, so that a sheet as tall as its list cuts off no row whatever height the system gives one.
    /// The safe area under it is left out, as a sheet's detent adds it, and so is a list not yet laid out.
    func measuresListHeight(_ height: Binding<CGFloat?>) -> some View {
        onScrollGeometryChange(for: CGFloat?.self) { geometry in
            guard geometry.contentSize.height > 0 else { return nil }
            let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            let safe = window?.safeAreaInsets.bottom ?? 0
            return geometry.contentSize.height + geometry.contentInsets.top + max(0, geometry.contentInsets.bottom - safe)
        } action: { _, new in
            guard let new else { return }
            height.wrappedValue = new
        }
    }
}
#endif
