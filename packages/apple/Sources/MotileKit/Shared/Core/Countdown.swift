import Foundation

/// A wait that stops while it is held and goes on with what it had left, as a toast's does while
/// the pointer is over it.
final class Countdown {
    private var work: DispatchWorkItem?
    private var fire: (() -> Void)?
    private var left: TimeInterval = 0
    private var startedAt: DispatchTime?
    private var held = false

    func start(_ seconds: TimeInterval, then fire: @escaping () -> Void) {
        cancel()
        left = seconds
        self.fire = fire
        guard !held else { return }
        run()
    }

    func cancel() {
        work?.cancel()
        work = nil
        fire = nil
        startedAt = nil
    }

    func hold(_ hold: Bool) {
        guard hold != held else { return }
        held = hold
        guard hold else { return run() }
        guard let work, let startedAt else { return }
        work.cancel()
        self.work = nil
        left -= Double(DispatchTime.now().uptimeNanoseconds - startedAt.uptimeNanoseconds) / 1e9
        self.startedAt = nil
    }

    private func run() {
        guard let fire, work == nil else { return }
        let work = DispatchWorkItem { [weak self] in
            self?.work = nil
            self?.fire = nil
            fire()
        }
        self.work = work
        let now = DispatchTime.now()
        startedAt = now
        DispatchQueue.main.asyncAfter(deadline: now + max(left, 0), execute: work)
    }
}
