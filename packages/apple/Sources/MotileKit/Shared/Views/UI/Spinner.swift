import SwiftUI

/// What is under way: Lucide's loader, turning, in the colour of the text around it.
struct Spinner: View {
    /// The loader reaches every side of its square, so it is drawn smaller in it to look as
    /// large as the symbols it stands in for.
    static let fill: CGFloat = 0.85
    static let turn = 1.2
    /// A turn of a `slow` one, for something that works for minutes, as a run of GitHub Actions.
    static let slowTurn = 2.4

    var size: IconSize = ControlSize.regular.symbol
    var slow = false
    @State private var turned = false

    var body: some View {
        let side = PlatformImage.symbolSide(size)
        Image(.loader, side: side * Self.fill)
            .frame(width: side, height: side)
            .animation(.linear(duration: slow ? Self.slowTurn : Self.turn).repeatForever(autoreverses: false)) { loader in
                loader.rotationEffect(.degrees(turned ? 360 : 0))
            }
            .onAppear { turned = true }
            .accessibilityLabel("Working")
    }
}

/// A symbol that turns while `turning`, and finishes the turn it is on once that ends. A press or a
/// start while it rests turns it once, so a press is always seen; one while it turns only lets it
/// finish. Its angle comes from the time since it began, so it always turns at one speed.
struct TurningSymbol: View {
    let symbol: Symbol
    var size: IconSize = ControlSize.regular.symbol
    let turning: Bool
    var presses = 0
    @State private var began: Date?
    /// When it comes to rest, unless it still turns.
    @State private var ends: Date?

    var body: some View {
        TimelineView(.animation(paused: began == nil)) { context in
            Image(symbol, size: size)
                .rotationEffect(.degrees(angle(at: context.date)))
                .transaction { $0.animation = nil }
        }
        .onChange(of: turning, initial: true) { _, turning in turning ? start() : finishTurn() }
        .onChange(of: presses) { pressed() }
        .task(id: ends) { await rest(at: ends) }
    }

    private func angle(at date: Date) -> Double {
        guard let began else { return 0 }
        let turned = min(date, ends ?? date).timeIntervalSince(began) / Spinner.turn
        return turned.truncatingRemainder(dividingBy: 1) * 360
    }

    /// It has come to rest, though the task that says so may not have run yet.
    private func rests(at now: Date) -> Bool {
        guard began != nil else { return true }
        return ends.map { $0 <= now } ?? false
    }

    private func start() {
        let now = Date.now
        if rests(at: now) { began = now }
        ends = nil
    }

    private func pressed() {
        let now = Date.now
        guard rests(at: now) else { return }
        began = now
        ends = now + Spinner.turn
    }

    /// Ends on the next whole turn, and not before a whole one has gone round.
    private func finishTurn() {
        guard let began, ends == nil else { return }
        let turns = max(1, (Date.now.timeIntervalSince(began) / Spinner.turn).rounded(.up))
        ends = began + turns * Spinner.turn
    }

    private func rest(at end: Date?) async {
        guard let end else { return }
        try? await Task.sleep(for: .seconds(max(0, end.timeIntervalSinceNow)))
        guard !Task.isCancelled, ends == end else { return }
        began = nil
        ends = nil
    }
}
