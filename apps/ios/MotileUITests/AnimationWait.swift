import XCTest

/// Before and after every tap, XCTest waits up to a minute for the app's animations to end, paused ones
/// too, and has no public way to turn that off. Without the method below, the tests only take longer.
enum AnimationWait {
    private static var skipping = false

    /// Runs `steps`, which only wait for the app's event loop to be idle.
    static func skipped(_ steps: () -> Void) {
        _ = installed
        skipping = true
        defer { skipping = false }
        steps()
    }

    /// Waits for animations again, after a test that failed among the `steps`, which are then never left.
    static func reset() {
        skipping = false
    }

    private static let installed: Void = {
        typealias Wait = @convention(c) (AnyObject, Selector, Bool, Bool) -> Void
        let selector = NSSelectorFromString("waitForQuiescenceIncludingAnimationsIdle:isPreEvent:")
        guard let process = NSClassFromString("XCUIApplicationProcess"), let method = class_getInstanceMethod(process, selector) else { return }
        let original = unsafeBitCast(method_getImplementation(method), to: Wait.self)
        let wait: @convention(block) (AnyObject, Bool, Bool) -> Void = { process, animations, beforeEvent in
            original(process, selector, animations && !skipping, beforeEvent)
        }
        method_setImplementation(method, imp_implementationWithBlock(wait))
    }()
}
