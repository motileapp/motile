import SwiftUI

#if os(macOS)
import AppKit

typealias PlatformColor = NSColor
typealias PlatformFont = NSFont
typealias PlatformImage = NSImage
typealias PlatformView = NSView
typealias PlatformWindow = NSWindow
typealias PlatformEdgeInsets = NSEdgeInsets
#else
import UIKit

typealias PlatformColor = UIColor
typealias PlatformFont = UIFont
typealias PlatformImage = UIImage
typealias PlatformView = UIView
typealias PlatformWindow = UIWindow
typealias PlatformEdgeInsets = UIEdgeInsets
#endif

/// What the Mac and iOS do differently, behind one name each.
enum Platform {
    #if os(macOS)
    static let name = "macos"
    /// How much larger than on the Mac text and the controls around it are.
    static let scale: CGFloat = 1
    /// What only matters under the pointer is hidden until the pointer is over it.
    static let hoverReveals = true
    /// The least a control is tall and wide for a finger to press it.
    static let minimumPress: CGFloat = 0
    #else
    static let name = "ios"
    static let scale: CGFloat = 1.14
    static let hoverReveals = false
    static let minimumPress: CGFloat = 44
    #endif

    /// What the device is called in what the user reads.
    static var device: String {
        #if os(macOS)
        "Mac"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #endif
    }

    /// Which client this is and where it runs, as every server is told.
    static var client: JSON {
        #if os(macOS)
        ["kind": "mac", "system": "macos", "form": "desktop"]
        #else
        let pad = UIDevice.current.userInterfaceIdiom == .pad
        return ["kind": "ios", "system": pad ? "ipados" : "ios", "form": pad ? "tablet" : "phone"]
        #endif
    }

    /// The right panel is a screen of its own over the thread, as on a phone.
    static var panelCoversThread: Bool {
        #if os(macOS)
        false
        #else
        UIDevice.current.userInterfaceIdiom == .phone
        #endif
    }

    /// How much of the bottom of the window the keyboard takes under `frame`.
    static func keyboardHeight(under frame: CGRect) -> CGFloat {
        #if os(macOS)
        0
        #else
        let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        guard let window else { return 0 }
        return max(0, window.bounds.maxY - frame.maxY - window.safeAreaInsets.bottom)
        #endif
    }

    static func open(_ url: URL) {
        #if os(macOS)
        NSWorkspace.shared.open(url)
        #else
        UIApplication.shared.open(url)
        #endif
    }

    static func copy(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #else
        UIPasteboard.general.string = text
        #endif
    }

    /// The text copied on this device, if any.
    static var copiedText: String? {
        #if os(macOS)
        NSPasteboard.general.string(forType: .string)
        #else
        UIPasteboard.general.string
        #endif
    }

    /// Changes each time something is copied on this device.
    static var clipboardChange: Int {
        #if os(macOS)
        NSPasteboard.general.changeCount
        #else
        UIPasteboard.general.changeCount
        #endif
    }

    /// Posted on `NotificationCenter.reduceMotion` when the system's "reduce motion" changes.
    static var reduceMotionChanged: Notification.Name {
        #if os(macOS)
        NSWorkspace.accessibilityDisplayOptionsDidChangeNotification
        #else
        UIAccessibility.reduceMotionStatusDidChangeNotification
        #endif
    }

    static var reducesMotion: Bool {
        #if os(macOS)
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        #else
        UIAccessibility.isReduceMotionEnabled
        #endif
    }

    /// How many pixels a point of the main screen has.
    static var pixelsPerPoint: CGFloat {
        #if os(macOS)
        NSScreen.main?.backingScaleFactor ?? 2
        #else
        UITraitCollection.current.displayScale
        #endif
    }

    /// Whether the client is in its dark appearance.
    static var isDark: Bool {
        #if os(macOS)
        NSApp.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        #else
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        return (windows.first?.traitCollection ?? UITraitCollection.current).userInterfaceStyle == .dark
        #endif
    }

    /// Whether the client is in front, which is when a reply counts as seen.
    static var isActive: Bool {
        #if os(macOS)
        NSApp.isActive
        #else
        UIApplication.shared.applicationState == .active
        #endif
    }

    static var becameActive: Notification.Name {
        #if os(macOS)
        NSApplication.didBecomeActiveNotification
        #else
        UIApplication.didBecomeActiveNotification
        #endif
    }

    static var resignsActive: Notification.Name {
        #if os(macOS)
        NSApplication.didResignActiveNotification
        #else
        UIApplication.willResignActiveNotification
        #endif
    }

    /// The client quits, or goes to the background where the system may end it.
    static var goesAway: Notification.Name {
        #if os(macOS)
        NSApplication.willTerminateNotification
        #else
        UIApplication.didEnterBackgroundNotification
        #endif
    }

    static var deviceName: String {
        #if os(macOS)
        Foundation.Host.current().localizedName ?? "Mac"
        #else
        UIDevice.current.name
        #endif
    }

    /// Takes the keyboard away from whatever has it.
    static func endEditing() {
        #if os(macOS)
        NSApp.keyWindow?.makeFirstResponder(nil)
        #else
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        #endif
    }

    /// The view that has the keyboard lies in `rect`, in the key window's coordinates with the
    /// origin at its top left.
    static func keyboardFocus(in rect: CGRect) -> Bool {
        guard !rect.isEmpty else { return false }
        #if os(macOS)
        guard let window = NSApp.keyWindow, let content = window.contentView else { return false }
        var responder = window.firstResponder
        if let editor = responder as? NSTextView, editor.isFieldEditor, let field = editor.delegate as? NSView { responder = field }
        guard let view = responder as? NSView, view.window === window else { return false }
        let frame = view.convert(view.bounds, to: nil)
        let center = CGPoint(x: frame.midX, y: content.bounds.height - frame.midY)
        #else
        guard let view = firstResponder as? UIView, let window = view.window else { return false }
        let frame = view.convert(view.bounds, to: window)
        let center = CGPoint(x: frame.midX, y: frame.midY)
        #endif
        return rect.contains(center)
    }

    #if os(iOS)
    static var firstResponder: UIResponder? {
        KeyboardResponder.found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.motileReportFirstResponder), to: nil, from: nil, for: nil)
        guard let found = KeyboardResponder.found, found.isFirstResponder else { return nil }
        return found
    }

    /// Takes the keyboard away once the tapped view has had its tap: the views move as the keyboard
    /// goes, and one that moves from under the finger misses it. A field the tap gives the keyboard
    /// to keeps it.
    static func endEditingAfterTap() {
        let editing = firstResponder
        DispatchQueue.main.async {
            guard editing === firstResponder else { return }
            endEditing()
        }
    }
    #endif

    /// The context that is being drawn into.
    static var drawing: CGContext? {
        #if os(macOS)
        NSGraphicsContext.current?.cgContext
        #else
        UIGraphicsGetCurrentContext()
        #endif
    }
}

/// A size as it is on the Mac, larger on iOS, where text is read from further and hit by fingers.
func scaled(_ value: CGFloat) -> CGFloat {
    (value * Platform.scale).rounded()
}

extension TextSize {
    /// Its size on this system: as on the Mac, larger on iOS.
    var points: CGFloat { rawValue * Platform.scale }
}

extension Font {
    static func ui(_ size: TextSize, weight: Font.Weight = .regular, design: Font.Design = .default) -> Font {
        .system(size: size.points, weight: weight, design: design)
    }
}

extension PlatformFont {
    static func ui(_ size: TextSize, weight: PlatformFont.Weight = .regular) -> PlatformFont {
        .systemFont(ofSize: size.points, weight: weight)
    }

    static func uiMono(_ size: TextSize, weight: PlatformFont.Weight = .regular) -> PlatformFont {
        .monospacedSystemFont(ofSize: size.points, weight: weight)
    }

    static func uiDigits(_ size: TextSize, weight: PlatformFont.Weight = .regular) -> PlatformFont {
        .monospacedDigitSystemFont(ofSize: size.points, weight: weight)
    }

    var italicised: PlatformFont {
        #if os(macOS)
        let descriptor = fontDescriptor.withSymbolicTraits(fontDescriptor.symbolicTraits.union(.italic))
        return NSFont(descriptor: descriptor, size: pointSize) ?? self
        #else
        guard let descriptor = fontDescriptor.withSymbolicTraits(fontDescriptor.symbolicTraits.union(.traitItalic)) else { return self }
        return UIFont(descriptor: descriptor, size: pointSize)
        #endif
    }

    /// How wide a letter of a monospaced font is.
    var letterWidth: CGFloat {
        #if os(macOS)
        maximumAdvancement.width
        #else
        ("M" as NSString).size(withAttributes: [.font: self]).width
        #endif
    }

    /// How tall a line of text in it is laid out.
    var textLineHeight: CGFloat {
        #if os(macOS)
        NSLayoutManager().defaultLineHeight(for: self)
        #else
        lineHeight
        #endif
    }
}

extension PlatformColor {
    /// A colour that is one thing in the light and another in the dark.
    static func dynamic(_ light: PlatformColor, _ dark: PlatformColor) -> PlatformColor {
        #if os(macOS)
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
        }
        #else
        UIColor { traits in traits.userInterfaceStyle == .dark ? dark : light }
        #endif
    }

    /// Its red, green and blue in sRGB, from 0 to 1.
    private var srgb: (red: Double, green: Double, blue: Double) {
        #if os(macOS)
        let color = usingColorSpace(.sRGB) ?? self
        return (Double(color.redComponent), Double(color.greenComponent), Double(color.blueComponent))
        #else
        var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return (Double(red), Double(green), Double(blue))
        #endif
    }

    var luminance: Double {
        let (red, green, blue) = srgb
        return Pictures.relativeLuminance(red, green, blue)
    }

    /// As `#rrggbb`.
    var hex: String {
        let (red, green, blue) = srgb
        let byte = { (value: Double) in Int((min(max(value, 0), 1) * 255).rounded()) }
        return String(format: "#%02x%02x%02x", byte(red), byte(green), byte(blue))
    }
}

extension Color {
    init(platform color: PlatformColor) {
        #if os(macOS)
        self.init(nsColor: color)
        #else
        self.init(uiColor: color)
        #endif
    }
}

extension Image {
    init(platform image: PlatformImage) {
        #if os(macOS)
        self.init(nsImage: image)
        #else
        self.init(uiImage: image)
        #endif
    }
}

extension PlatformImage {
    /// The image of a file's bytes, or nothing when they aren't an image.
    static func decoded(_ data: Data) -> PlatformImage? {
        #if os(macOS)
        NSImage(data: data)
        #else
        UIImage(data: data)
        #endif
    }
}

extension CGRect {
    /// Fills the rectangle with the fill colour that is set.
    func fillCurrent() {
        Platform.drawing?.fill(self)
    }
}

/// A rounded rectangle, filled or outlined in the colours that are set.
enum RoundedBox {
    static func path(_ rect: CGRect, radius: CGFloat) -> CGPath {
        CGPath(roundedRect: rect, cornerWidth: min(radius, rect.width / 2), cornerHeight: min(radius, rect.height / 2), transform: nil)
    }

    static func fill(_ rect: CGRect, radius: CGFloat) {
        guard let context = Platform.drawing, rect.width > 0, rect.height > 0 else { return }
        context.addPath(path(rect, radius: radius))
        context.fillPath()
    }

    /// Fills the box with the side a line break cuts left square.
    static func fill(_ rect: CGRect, radius: CGFloat, cutLeft: Bool, cutRight: Bool) {
        guard let context = Platform.drawing, rect.width > 0, rect.height > 0 else { return }
        let left = cutLeft ? rect.minX - radius : rect.minX
        let right = cutRight ? rect.maxX + radius : rect.maxX
        context.saveGState()
        context.clip(to: rect)
        fill(CGRect(x: left, y: rect.minY, width: right - left, height: rect.height), radius: radius)
        context.restoreGState()
    }

    static func stroke(_ rect: CGRect, radius: CGFloat) {
        guard let context = Platform.drawing, rect.width > 0, rect.height > 0 else { return }
        context.setLineWidth(1)
        context.addPath(path(rect, radius: radius))
        context.strokePath()
    }
}

#if os(iOS)
/// The responder that has the keyboard, which answers the action sent to whoever has it.
enum KeyboardResponder {
    static weak var found: UIResponder?
}

extension UIResponder {
    @objc func motileReportFirstResponder() {
        KeyboardResponder.found = self
    }
}
#endif

extension NotificationCenter {
    /// Where `Platform.reduceMotionChanged` is posted: the workspace's centre on the Mac.
    static var reduceMotion: NotificationCenter {
        #if os(macOS)
        NSWorkspace.shared.notificationCenter
        #else
        NotificationCenter.default
        #endif
    }
}
