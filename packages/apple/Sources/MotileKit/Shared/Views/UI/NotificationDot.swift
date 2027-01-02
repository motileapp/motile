import SwiftUI

extension View {
    /// A dot in `color` over the picture's top right corner, cut out of the picture so that it stands
    /// apart. `center` is where it lies in the picture, a part of its width and height. Without a colour
    /// there is none.
    func notificationDot(_ color: Color?, center: UnitPoint) -> some View {
        modifier(NotificationDot(color: color, center: center))
    }
}

extension UnitPoint {
    /// Where a symbol has its dot: on the end of the menu symbol's top line.
    static let symbolCorner = UnitPoint(x: 20.0 / 24, y: 5.0 / 24)
    /// Where a round picture `side` points wide has its dot: 1 point in from its edge, halfway
    /// between its top and its right.
    static func circleCorner(side: CGFloat) -> UnitPoint {
        let reach = 0.5 - 1 / side
        return UnitPoint(x: 0.5 + reach * cos(.pi / 4), y: 0.5 - reach * sin(.pi / 4))
    }
}

private struct NotificationDot: ViewModifier {
    #if os(macOS)
    private static let side: CGFloat = 6
    private static let gap: CGFloat = 1.5
    #else
    private static let side: CGFloat = 8
    private static let gap: CGFloat = 2
    #endif

    let color: Color?
    let center: UnitPoint

    @ViewBuilder func body(content: Content) -> some View {
        if let color {
            content
                .mask {
                    Rectangle()
                        .overlay { dot(Self.side + 2 * Self.gap).blendMode(.destinationOut) }
                        .compositingGroup()
                }
                .overlay { dot(Self.side).foregroundStyle(color) }
        } else {
            content
        }
    }

    private func dot(_ side: CGFloat) -> some View {
        GeometryReader { picture in
            Circle()
                .frame(width: side, height: side)
                .position(x: picture.size.width * center.x, y: picture.size.height * center.y)
        }
    }
}
