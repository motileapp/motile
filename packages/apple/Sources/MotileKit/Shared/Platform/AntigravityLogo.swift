import CoreGraphics

/// Antigravity's logo in its own colours: Google's "A", in which blurred shapes of colour blend,
/// drawn from its SVG at whatever size and resolution it is asked for.
enum AntigravityLogo {
    private struct Shape {
        let path: String
        let color: PlatformColor
        /// The SVG's standard deviation, in its units of 24 to the side.
        let blur: CGFloat
        /// Where the SVG's filter stops the blur.
        let region: CGRect
    }

    /// Google's "A", which the colours blend in, and which is the logo's mark in one colour.
    static let outlineData = "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"
    private static let outline = SVGPath.path(outlineData)

    private static let shapes = [
        Shape(path: "M-1.018-3.992c-.408 3.591 2.686 6.89 6.91 7.37 4.225.48 7.98-2.043 8.387-5.633.408-3.59-2.686-6.89-6.91-7.37-4.225-.479-7.98 2.043-8.387 5.633z", color: Theme.antigravityYellow, blur: 1.117, region: CGRect(x: -3.288, y: -11.917, width: 19.838, height: 17.587)),
        Shape(path: "M15.269 7.747c1.058 4.557 5.691 7.374 10.348 6.293 4.657-1.082 7.575-5.653 6.516-10.21-1.058-4.556-5.691-7.374-10.348-6.292-4.657 1.082-7.575 5.653-6.516 10.21z", color: Theme.antigravityRed, blur: 5.4, region: CGRect(x: 4.251, y: -13.493, width: 38.9, height: 38.565)),
        Shape(path: "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", color: Theme.antigravityGreen, blur: 4.591, region: CGRect(x: -21.889, y: -10.592, width: 40.955, height: 36.517)),
        Shape(path: "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", color: Theme.antigravityGreen, blur: 4.591, region: CGRect(x: -21.889, y: -10.592, width: 40.955, height: 36.517)),
        Shape(path: "M-7.608 14.703c3.352 3.424 9.126 3.208 12.896-.483 3.77-3.69 4.108-9.459.756-12.883C2.69-2.087-3.083-1.871-6.853 1.82c-3.77 3.69-4.108 9.458-.755 12.883z", color: Theme.antigravityGreen, blur: 4.591, region: CGRect(x: -19.099, y: -10.278, width: 36.632, height: 36.595)),
        Shape(path: "M9.932 27.617c1.04 4.482 5.384 7.303 9.7 6.3 4.316-1.002 6.971-5.448 5.93-9.93-1.04-4.483-5.384-7.304-9.7-6.301-4.316 1.002-6.971 5.448-5.93 9.93z", color: Theme.antigravity, blur: 4.363, region: CGRect(x: 0.981, y: 8.758, width: 33.533, height: 34.087)),
        Shape(path: "M2.572-8.185C.392-3.329 2.778 2.472 7.9 4.771c5.122 2.3 11.042.227 13.222-4.63 2.18-4.855-.205-10.656-5.327-12.955-5.122-2.3-11.042-.227-13.222 4.63z", color: Theme.antigravityAmber, blur: 3.954, region: CGRect(x: -6.143, y: -21.659, width: 35.978, height: 35.276)),
        Shape(path: "M-3.267 38.686c-5.277-2.072 3.742-19.117 5.984-24.83 2.243-5.712 8.34-8.664 13.616-6.592 5.278 2.071 11.533 13.482 9.29 19.195-2.242 5.713-23.613 14.298-28.89 12.227z", color: Theme.antigravity, blur: 3.531, region: CGRect(x: -11.96, y: -0.46, width: 45.114, height: 46.523)),
        Shape(path: "M28.71 17.471c-1.413 1.649-5.1.808-8.236-1.878-3.135-2.687-4.531-6.201-3.118-7.85 1.412-1.649 5.1-.808 8.235 1.878s4.532 6.2 3.119 7.85z", color: Theme.antigravityPeriwinkle, blur: 3.159, region: CGRect(x: 10.485, y: 0.58, width: 25.094, height: 24.054)),
        Shape(path: "M18.163 9.077c5.81 3.93 12.502 4.19 14.946.577 2.443-3.612-.287-9.727-6.098-13.658-5.81-3.931-12.502-4.19-14.946-.577-2.443 3.612.287 9.727 6.098 13.658z", color: Theme.antigravityRed, blur: 2.669, region: CGRect(x: 5.833, y: -12.467, width: 33.508, height: 30.007)),
        Shape(path: "M-.915 2.684c-1.44 3.473-.97 6.967 1.05 7.804 2.02.837 4.824-1.3 6.264-4.772 1.44-3.473.97-6.967-1.05-7.804-2.02-.837-4.824 1.3-6.264 4.772z", color: Theme.antigravityLemon, blur: 3.303, region: CGRect(x: -8.355, y: -8.876, width: 22.194, height: 26.151)),
    ]

    private static let paths = shapes.map { SVGPath.path($0.path) }

    /// The logo in a square `side` points wide at `pixelsPerPoint`, as far from the edges as the
    /// other logos. It is drawn only in a bitmap of its own, whose shadows are measured in its
    /// pixels: in a context of someone else's they may be in points, and the colours fall outside.
    static func image(side: CGFloat, pixelsPerPoint: CGFloat) -> CGImage? {
        let pixels = Int((side * pixelsPerPoint).rounded(.up))
        guard pixels > 0, let space = CGColorSpace(name: CGColorSpace.sRGB),
            let context = CGContext(
                data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
        else { return nil }
        context.translateBy(x: 0, y: CGFloat(pixels))
        context.scaleBy(x: pixelsPerPoint, y: -pixelsPerPoint)
        draw(in: context, side: side)
        return context.makeImage()
    }

    private static func draw(in context: CGContext, side: CGFloat) {
        let scale = side / 24 * (22 / 24)
        context.translateBy(x: side / 2, y: side / 2)
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: -12, y: -12)
        context.addPath(outline)
        context.clip()
        // A shadow blurs as a Gaussian of half its blur: each shape is drawn out of
        // sight and only its shadow falls inside.
        let pixels = hypot(context.ctm.a, context.ctm.b)
        let away: CGFloat = 1000
        for (shape, path) in zip(shapes, paths) {
            let color = shape.color.cgColor
            context.saveGState()
            context.clip(to: shape.region)
            context.setShadow(offset: CGSize(width: away * pixels, height: 0), blur: shape.blur * 2 * pixels, color: color)
            context.translateBy(x: -away, y: 0)
            context.setFillColor(color)
            context.addPath(path)
            context.fillPath()
            context.restoreGState()
        }
    }
}
