import QuartzCore
import SwiftUI

private let micSymbolSize = IconSize.md

/// The microphone beside the send button. Until dictation can record it says what it needs, and
/// while what it needs downloads it shows how far it is. While it records, the same button is the
/// way to stop and write it out: its microphone turns into a square. Held, it records until it is
/// let go, and the finger's height says whether that sends, stops or drops what it heard. While letting
/// go sends, it is blue and the send button takes its quiet colour.
struct ComposerMicButton: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    @GestureState private var touching = false
    @State private var rowTop: CGFloat = 0

    /// The width it takes in the row, its room before it included.
    static let room = ComposerView.sendGap + ControlSize.regular.height

    var body: some View {
        let dictation = store.dictation
        let phase = dictation.phase(in: scope)
        let margin = ComposerView.margin(leading: ComposerView.sendGap, trailing: 0)
        let button = Group {
            if phase == nil, case .downloading(let fraction) = dictation.need() {
                ActionButton(
                    "", picture: AnyView(ContextRing(usedPercent: fraction * 100, color: .themeForeground, size: micSymbolSize)),
                    help: "Downloading dictation", variant: .ghost, round: true, margin: margin
                ) { dictation.pressed(in: scope) }
            } else {
                ActionButton(
                    "", picture: AnyView(MicGlyph(stops: phase == .recording && dictation.hold == nil && !dictation.pressing)),
                    help: phase == nil ? store.shortcuts.help("Dictate", "dictation.toggle") : "Stop and write it out",
                    variant: phase == nil ? .ghost : dictation.hold == .send ? .primary : .stop, pending: phase == nil && dictation.need() == .preparing,
                    round: true, tint: .themeForeground, margin: margin
                ) {
                    phase == nil ? dictation.pressed(in: scope) : dictation.stop()
                }
                .disabled(phase != nil && phase != .recording)
                .highPriorityGesture(holding)
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(ComposerView.space)).minY } action: { rowTop = $0 }
                .onChange(of: touching) {
                    let touching = touching
                    DispatchQueue.main.async { touching ? dictation.micDrawnHeld() : dictation.micReleased(cancelled: true) }
                }
                #if os(iOS)
                // A light tap as the hold starts, as Telegram does, and a tick each time letting go would do another thing.
                .sensoryFeedback(trigger: dictation.hold) { before, now in
                    guard now != nil else { return nil }
                    return before == nil ? .impact(weight: .light) : .selection
                }
                #endif
            }
        }
        .accessibilityLabel(phase == nil ? "Dictate" : "Stop dictation")
        #if os(macOS)
        button
            .dropdown(dictation.offered == scope, inset: margin, trailing: true, close: { dictation.offered = nil }) {
                DictationOffer(scope: scope)
                    .environment(store)
                    .dropdownCard()
            }
        #else
        button
            .sheet(isPresented: offered) {
                DictationOffer(scope: scope)
                    .environment(store)
                    .sheetSurface()
            }
        #endif
    }

    /// The press that records, held or not, and the finger's height while it is held, up to where it
    /// lets go. The press and the release are taken from the gesture's own events, as a quick tap can
    /// go down and up before the view draws again, and done after them, in order, outside the
    /// gesture's update. A gesture the system cancels lets go when `touching` resets.
    private var holding: some Gesture {
        let dictation = store.dictation
        let scope = scope
        let rowTop = rowTop
        return DragGesture(minimumDistance: 0, coordinateSpace: .named(ComposerView.space))
            .updating($touching) { _, touching, _ in
                guard !touching else { return }
                touching = true
                DispatchQueue.main.async { dictation.micPressed(in: scope) }
            }
            .onChanged { drag in dictation.micMoved(to: DictationModel.holdZone(at: drag.location.y, rowTop: rowTop)) }
            .onEnded { drag in
                let zone = DictationModel.holdZone(at: drag.location.y, rowTop: rowTop)
                DispatchQueue.main.async {
                    dictation.micMoved(to: zone)
                    dictation.micReleased()
                }
            }
    }

    private var offered: Binding<Bool> {
        let dictation = store.dictation
        let scope = scope
        return Binding { dictation.offered == scope } set: { shown in
            if !shown, dictation.offered == scope { dictation.offered = nil }
        }
    }
}

/// What the offer says and the way on it gives.
struct DictationOfferContent {
    typealias Note = (symbol: Symbol, text: String)

    let title: String
    let notes: [Note]
    var progress: Double?
    var preparing = false
    var action: (title: String, run: () -> Void)?
    var cancel: (() -> Void)?

    init(title: String, notes: [Note], progress: Double? = nil, preparing: Bool = false, action: (title: String, run: () -> Void)? = nil, cancel: (() -> Void)? = nil) {
        self.title = title
        self.notes = notes
        self.progress = progress
        self.preparing = preparing
        self.action = action
        self.cancel = cancel
    }

    /// What dictation needs before it records to where its audio goes: a title, what runs where,
    /// and what it downloads.
    init(_ dictation: DictationModel, store: AppStore, scope: ComposerScope) {
        let settings = { (title: "Open Settings", run: { dictation.offered = nil; store.openSettings(.voice) }) }
        guard let target = dictation.target else {
            self.init(
                title: "Choose where dictation goes",
                notes: [(.server, "One of your servers can write out what you say."), (.cloud, "Or a cloud provider, with your key.")], action: settings()
            )
            return
        }
        let runs = Self.runs(target, dictation)
        switch dictation.need(target) {
        case .ready:
            self.init(title: "Dictate", notes: runs, action: ("Start Dictating", { dictation.choose(target, startIn: scope) }))
        case .download(let size):
            self.init(title: "Download dictation", notes: runs + [Self.download(target, size: size, dictation)], action: ("Download", { dictation.download(target) }))
        case .downloading(let fraction):
            self.init(title: "Downloading dictation", notes: runs, progress: fraction, cancel: { dictation.offered = nil; dictation.cancelDownload(target) })
        case .preparing:
            self.init(title: "Getting dictation ready", notes: [(.cpu, "Once, for this \(Platform.device). It takes a few minutes.")], preparing: true)
        case .failed(let error):
            self.init(title: "Dictation didn’t download", notes: [(.triangleAlert, error ?? "The download stopped.")], action: ("Try Again", { dictation.download(target) }))
        case .offline:
            self.init(
                title: "\(dictation.serverName(target.server ?? "")) isn’t connected", notes: [(.lock, "Dictation sends your audio there and nowhere else.")],
                action: settings()
            )
        case .unavailable:
            self.init(title: Self.unavailable(target, dictation), notes: runs, action: settings())
        case .unsupported:
            self.init(
                title: "No \(VoiceLanguage.name(dictation.settings.language)) dictation here",
                notes: [(.globe, "Choose another language, or where your audio goes.")], action: settings()
            )
        }
    }

    /// Where the audio goes, in a few words.
    static func place(_ target: VoiceTarget, _ dictation: DictationModel) -> String {
        switch target {
        case .device where DictationModel.systemRecognizer: "Apple’s speech model · On this \(Platform.device)"
        case .device: "Whisper · Runs on this \(Platform.device)"
        case .server(let server): "On \(dictation.serverName(server))"
        case .cloud(let server, let provider): "\(VoiceProvider.name(provider)) · With the key on \(dictation.serverName(server))"
        }
    }

    /// What writes out what is said, and where the audio goes.
    private static func runs(_ target: VoiceTarget, _ dictation: DictationModel) -> [Note] {
        switch target {
        case .device:
            let model = DictationModel.systemRecognizer ? "Apple’s speech model" : "Whisper"
            return [(.mic, "\(model) writes out what you say."), (.lock, "It runs on this \(Platform.device), so your audio never leaves it.")]
        case .server(let server):
            let name = dictation.serverName(server)
            return [(.server, "Whisper on \(name) writes out what you say."), (.lock, "Your audio goes to \(name) and nowhere else.")]
        case .cloud(let server, let provider):
            return [(.cloud, "\(VoiceProvider.name(provider)) writes out what you say."), (.keyRound, "With the key on \(dictation.serverName(server)).")]
        }
    }

    private static func download(_ target: VoiceTarget, size: String?, _ dictation: DictationModel) -> Note {
        if case .server(let server) = target {
            return (.download, "\(size.map { "\($0), downloaded" } ?? "Downloaded") once on \(dictation.serverName(server)).")
        }
        return (.download, "\(size.map { "\($0), downloaded" } ?? "Downloaded") once. Then it works offline.")
    }

    private static func unavailable(_ target: VoiceTarget, _ dictation: DictationModel) -> String {
        switch target {
        case .cloud(_, let provider): "Add a key for \(VoiceProvider.name(provider))"
        case .server(let server): "\(dictation.serverName(server)) can’t write out speech"
        case .device: "This \(Platform.device) can’t write out speech"
        }
    }
}

/// What dictation needs before it records: a title, what runs where and what it downloads, and the
/// way on, as a dropdown from the microphone on the Mac and a sheet with one full-width button on iOS.
struct DictationOffer: View {
    @Environment(AppStore.self) private var store
    let scope: ComposerScope
    #if os(iOS)
    @State private var height: CGFloat = 300
    #endif

    var body: some View {
        let content = DictationOfferContent(store.dictation, store: store, scope: scope)
        #if os(macOS)
        VStack(alignment: .leading, spacing: 12) {
            Text(content.title)
                .font(.ui(.sm, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
            notes(content)
            progress(content)
            buttons(content)
        }
        .padding(14)
        .frame(width: 300, alignment: .leading)
        #else
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) {
                notes(content)
                progress(content)
                    .padding(.top, 16)
                buttons(content)
                    .padding(.top, 22)
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 20)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height + $0.safeAreaInsets.top + $0.safeAreaInsets.bottom } action: { height = $0 }
            .frame(maxHeight: .infinity, alignment: .top)
            .navigationTitle(content.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() } }
        }
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        #endif
    }

    private func notes(_ content: DictationOfferContent) -> some View {
        VStack(alignment: .leading, spacing: Self.noteGap) {
            ForEach(Array(content.notes.enumerated()), id: \.offset) { index, note in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if content.preparing, index == 0 {
                        Spinner(size: .sm)
                            .levelWithFirstLine(Self.noteText)
                    } else {
                        Image(note.symbol, size: .sm)
                            .levelWithFirstLine(Self.noteText)
                    }
                    Text(note.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .font(.ui(Self.noteText))
        .foregroundStyle(Color.themeMutedForeground)
    }

    @ViewBuilder private func progress(_ content: DictationOfferContent) -> some View {
        if let fraction = content.progress {
            HStack(spacing: 8) {
                ProgressView(value: fraction)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .tint(Color.themeMutedForeground)
                Text("\(Int(fraction * 100))%")
                    .font(.ui(.xs))
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
        }
    }

    #if os(macOS)
    private static let noteText = TextSize.xs
    private static let noteGap: CGFloat = 8

    @ViewBuilder private func buttons(_ content: DictationOfferContent) -> some View {
        if content.action != nil || content.cancel != nil {
            HStack(spacing: 4) {
                Spacer()
                if let cancel = content.cancel {
                    ActionButton("Cancel Download", variant: .ghost, size: .small, action: cancel)
                } else {
                    ActionButton("Not Now", variant: .ghost, size: .small) { store.dictation.offered = nil }
                }
                if let action = content.action {
                    ActionButton(action.title, variant: .primary, size: .small, action: action.run)
                }
            }
        }
    }
    #else
    private static let noteText = TextSize.sm
    private static let noteGap: CGFloat = 12

    /// One full-width button, as iOS's sheets have; the sheet's close button is the way out.
    @ViewBuilder private func buttons(_ content: DictationOfferContent) -> some View {
        if let action = content.action {
            ActionButton(action.title, variant: .primary, size: .large, round: true, fills: true, glass: true, action: action.run)
        } else if let cancel = content.cancel {
            ActionButton("Cancel Download", variant: .secondary, size: .large, round: true, fills: true, glass: true, action: cancel)
        }
    }
    #endif
}

/// The microphone, or the square that stops what it records, each shrinking into the other.
private struct MicGlyph: View {
    let stops: Bool

    var body: some View {
        ZStack {
            Image(.mic, size: micSymbolSize)
                .swapped(in: !stops)
            StopMark()
                .swapped(in: stops)
        }
    }
}

extension View {
    /// Grows in from nothing while `shown`, and shrinks away as another symbol in its place grows in.
    fileprivate func swapped(in shown: Bool) -> some View {
        animation(.easeOut(duration: DictationBar.turn)) { $0.scaleEffect(shown ? 1 : 0.01) }
    }
}

/// The composer's first button while the microphone is held says what letting go does by its colour:
/// grey sends, blue stops and red drops what it heard.
extension DictationModel.Hold {
    var variant: ButtonVariant {
        switch self {
        case .send: .stop
        case .stop: .primary
        case .cancel: .danger
        }
    }

    var tint: Color? { self == .send ? .themeMutedForeground : nil }

    var release: String {
        switch self {
        case .send: "Release to send"
        case .stop: "Release to stop"
        case .cancel: "Release to cancel"
        }
    }
}

/// The composer's first button while it dictates: the plus turned into the cross that drops it, or
/// while the microphone is held, the square that stops it and the cross, each shrinking into the
/// next, on the colour of what letting go does.
struct DictationFirstGlyph: View {
    let turned: Bool
    let hold: DictationModel.Hold?
    let plusSize: IconSize

    var body: some View {
        ZStack {
            TurningPlus(turned: turned, size: plusSize)
                .swapped(in: hold == nil)
            StopMark()
                .swapped(in: hold == .send || hold == .stop)
            Image(.x, size: micSymbolSize)
                .swapped(in: hold == .cancel)
        }
    }
}

/// The composer's plus, turned into the cross that drops a dictation while `turned`. Only the
/// symbol turns, about its own middle, so the cross stands where the plus did.
struct TurningPlus: View {
    let turned: Bool
    let size: IconSize

    var body: some View {
        Image(.plus, size: size)
            .animation(.easeOut(duration: DictationBar.turn)) { $0.rotationEffect(.degrees(turned ? 45 : 0)) }
    }
}

/// What the composer's row shows between the plus and the microphone while it records: the voice as
/// it comes and how long it has gone. Once stopped, "Transcribing" in the wave's place.
struct DictationBar: View {
    /// How long the plus and the microphone take to turn into the cross and the square, and back.
    static let turn: TimeInterval = 0.2
    /// The room between the cross's light and the wave, beside the cross's own margin.
    static let afterCross: CGFloat = 1

    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope

    var body: some View {
        let dictation = store.dictation
        let phase = dictation.phase(in: scope)
        let stopped = phase != .recording
        HStack(spacing: 8) {
            if stopped {
                Group {
                    if phase == .cleaning {
                        CenteredBesideEnd {
                            ShimmerText(text: "Cleaning up")
                            ActionButton("Skip", help: "Insert it without the cleanup", variant: .ghost, size: .small) { dictation.skipCleanup() }
                        }
                    } else {
                        ShimmerText(text: "Transcribing")
                    }
                }
                .frame(maxWidth: .infinity)
            } else {
                if let hold = dictation.hold {
                    Text(dictation.keysHeld ? "\(hold.release) · Backspace to cancel" : hold.release)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(1)
                        .fixedSize()
                        .padding(.leading, 6)
                }
                DictationWave(levels: dictation.levels)
                    .padding(.vertical, DictationWave.inset)
            }
            TimelineView(.periodic(from: dictation.startedAt, by: 1)) { context in
                Text(Self.elapsed(since: dictation.startedAt, now: dictation.stoppedAt ?? context.date))
                    .font(.ui(.xs))
                    .monospacedDigit()
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .fixedSize()
            }
            .opacity(.disabled, when: stopped)
        }
        .frame(minWidth: 0, idealWidth: 0, maxWidth: .infinity)
        .frame(height: ControlSize.regular.height)
        .padding(.leading, Self.afterCross)
        .padding(.trailing, 6)
    }

    static func elapsed(since start: Date, now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(start)))
        return String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
}

/// Words in the middle and a button at the end, 4 points in. The words move over when they would
/// come closer to the button than `gap`, and are cut short when there is no room left for them.
struct CenteredBesideEnd: Layout {
    static let gap: CGFloat = 12
    static let inset: CGFloat = 4

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let natural = sizes.reduce(Self.gap + Self.inset) { $0 + $1.width }
        return CGSize(width: proposal.width ?? natural, height: proposal.height ?? sizes.map(\.height).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let button = subviews[1].sizeThatFits(.unspecified)
        let buttonX = bounds.maxX - Self.inset - button.width
        subviews[1].place(at: CGPoint(x: buttonX, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(button))
        let room = max(0, buttonX - Self.gap - bounds.minX)
        let words = subviews[0].sizeThatFits(ProposedViewSize(width: room, height: bounds.height))
        let x = max(bounds.minX, min(bounds.midX - words.width / 2, buttonX - Self.gap - words.width))
        subviews[0].place(at: CGPoint(x: x, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(words))
    }
}

/// Muted text with a band of light sweeping across it, for work under way, as `ShimmerLabel` is in the transcript.
struct ShimmerText: View {
    private static let stops = [
        (0, 0), (0.15, Opacity.shimmerBandEdge.fixed), (0.35, Opacity.shimmerBandMiddle.fixed), (0.5, 1),
        (0.65, Opacity.shimmerBandMiddle.fixed), (0.85, Opacity.shimmerBandEdge.fixed), (1, 0),
    ].map { Gradient.Stop(color: .black.opacity($0.1), location: $0.0) }

    let text: String
    var font = Font.ui(.sm)
    var color = Color.themeMutedForeground
    var bright = Color.themeForeground

    var body: some View {
        let label = Text(text).font(font).monospacedDigit().lineLimit(1)
        label
            .foregroundStyle(color)
            .overlay {
                if !Platform.reducesMotion {
                    TimelineView(.animation) { _ in
                        let phase = CACurrentMediaTime().truncatingRemainder(dividingBy: ShimmerLabel.period) / ShimmerLabel.period
                        label
                            .foregroundStyle(bright)
                            .mask {
                                GeometryReader { proxy in
                                    let band = ShimmerLabel.bandWidth
                                    LinearGradient(stops: Self.stops, startPoint: .leading, endPoint: .trailing)
                                        .frame(width: band)
                                        .offset(x: -band + (proxy.size.width + band) * phase)
                                }
                            }
                    }
                    .accessibilityHidden(true)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The levels the wave shows, each at its place: how many stretches after `startedAt` it comes in at
/// the right. The wave scrolls by the clock, so a level that comes late, as the microphone opens or
/// after it stalls, goes on a place still to come, with dots before it, rather than jumping in.
struct WaveLevels: Equatable {
    private(set) var startedAt: Date
    private(set) var levels: [Float] = []
    /// The place of the first of `levels`.
    private(set) var first = 0

    /// How many places past the next to come a late level goes, as the microphone's buffers come unevenly.
    static let ahead = 1
    /// The levels it keeps, newest last.
    static let count = 240

    init(startedAt: Date = Date()) {
        self.startedAt = startedAt
    }

    /// How many places the wave has scrolled by `date`.
    func scrolled(at date: Date) -> Double {
        date.timeIntervalSince(startedAt) / DictationWave.interval
    }

    /// The level at `place`, or nil where none came.
    func level(at place: Int) -> Float? {
        let index = place - first
        return levels.indices.contains(index) ? levels[index] : nil
    }

    /// Takes the next level, which came at `date`.
    mutating func append(_ level: Float, at date: Date = Date()) {
        let next = first + levels.count
        let soonest = Int(scrolled(at: date).rounded(.up))
        if levels.isEmpty || next + Self.count < soonest {
            levels = []
            first = soonest + Self.ahead
        } else if next < soonest {
            levels += Array(repeating: 0, count: soonest + Self.ahead - next)
        }
        levels.append(level)
        guard levels.count > Self.count else { return }
        let over = levels.count - Self.count
        levels.removeFirst(over)
        first += over
    }
}

/// The voice as it comes: a round bar for each stretch of it and a dot where it was quiet, entering
/// at the right and scrolling left at an even pace from the moment it starts, where the end
/// swallows them: bars shrink to dots, and dots to nothing.
struct DictationWave: View {
    let levels: WaveLevels

    static let pitch = scaled(6)
    static let bar = scaled(3)
    static let dot = scaled(2)
    /// How far the bars stay from the row's top and bottom, more on the Mac, whose row is shorter.
    static let inset: CGFloat = Platform.name == "macos" ? 6 : scaled(4)
    /// How long a stretch of the voice is, and how long the wave takes to scroll by one place.
    static let interval: TimeInterval = 0.06
    /// The bars shrink to dots over this many places at the left end, and the dots to nothing in the last.
    private static let shrinking: CGFloat = 3
    /// Quieter than this is a dot.
    static let quiet: Float = 0.02

    var body: some View {
        TimelineView(.animation) { context in
            Canvas { canvas, size in
                draw(in: &canvas, size: size, now: context.date)
            }
        }
        .accessibilityHidden(true)
    }

    private func draw(in canvas: inout GraphicsContext, size: CGSize, now: Date) {
        let places = Int(size.width / Self.pitch) + 2
        let scrolled = levels.scrolled(at: now)
        let newest = Int(scrolled.rounded(.down))
        let middle = size.height / 2
        for age in 0..<places {
            let place = newest - age
            let x = size.width - (CGFloat(scrolled) - CGFloat(place) + 0.5) * Self.pitch
            let fromLeft = x / Self.pitch
            guard fromLeft > 0 else { break }
            let level = levels.level(at: place) ?? 0
            let (width, height) = Self.shape(level: level, fromLeft: fromLeft, height: size.height)
            let rect = CGRect(x: x - width / 2, y: middle - height / 2, width: width, height: height)
            let color = level > Self.quiet ? Color.themeForeground : Color.themeMutedStrongestPlusForeground
            canvas.fill(Path(roundedRect: rect, cornerRadius: width / 2), with: .color(color))
        }
    }

    /// A bar's width and height `fromLeft` places from the left end, in a wave `height` tall.
    static func shape(level: Float, fromLeft: CGFloat, height: CGFloat) -> (CGFloat, CGFloat) {
        guard fromLeft >= 1 else { return (dot * max(0, fromLeft), dot * max(0, fromLeft)) }
        guard level > quiet else { return (dot, dot) }
        let full = max(dot, CGFloat(level) * height)
        let shrunk = dot + (full - dot) * min(1, (fromLeft - 1) / (shrinking - 1))
        return (shrunk > bar ? bar : dot, shrunk)
    }
}

/// What dictation needs downloading in the sidebar, above the servers: how far it is, the way to
/// stop it, then Core ML making Whisper ready, and that it is.
struct DictationRow: View {
    @Environment(AppStore.self) private var store

    static func shows(_ dictation: DictationModel) -> Bool {
        guard dictation.available else { return false }
        switch dictation.need() {
        case .downloading, .preparing: return true
        case .failed: return dictation.settings.target != nil
        default: return dictation.justReady
        }
    }

    var body: some View {
        let dictation = store.dictation
        VStack(spacing: 0) {
            ThemeDivider()
            Group {
                switch dictation.need() {
                case .downloading(let fraction):
                    VStack(alignment: .leading, spacing: 5) {
                        line("Downloading dictation", symbol: .mic, tint: .themeForeground) {
                            Text("\(Int(fraction * 100))%")
                                .font(.ui(.xs))
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                                .monospacedDigit()
                            ActionButton(icon: .x, help: "Cancel the download", size: .small) { dictation.cancelDownload() }
                        }
                        ProgressView(value: fraction)
                            .progressViewStyle(.linear)
                            .controlSize(.small)
                            .tint(Color.themeMutedForeground)
                    }
                case .failed(let error):
                    VStack(alignment: .leading, spacing: 4) {
                        line("Dictation didn’t download", symbol: .triangleAlert) {
                            ActionButton("Try Again", size: .small) { dictation.download() }
                        }
                        if let error {
                            Text(error)
                                .font(.ui(.xs))
                                .foregroundStyle(Color.themeMutedForeground)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                case .preparing:
                    line("Getting dictation ready", symbol: .mic, tint: .themeForeground) {
                        Spinner(size: ControlSize.small.symbol)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                default:
                    line("Dictation is ready", symbol: .circleCheck, tint: .themeSuccess) { EmptyView() }
                }
            }
            .padding(.horizontal, sidebarEdge)
            .padding(.vertical, 6)
        }
    }

    private func line<Trailing: View>(
        _ text: String, symbol: Symbol, tint: Color = .themeMutedForeground, @ViewBuilder trailing: () -> Trailing
    ) -> some View {
        HStack(spacing: 7) {
            UpdateLabel(text: text, symbol: symbol, tint: tint)
            Spacer(minLength: 4)
            trailing()
        }
        .frame(minHeight: ControlSize.small.height)
    }
}

/// What dictation hears, after the draft in the composer's text. New words come in the working
/// colour, and a soft sweep runs over them toward the newest, settling each into the muted colour
/// of what is pending. What the recognizer rewrites changes in place.
final class DictationPending {
    /// The colours a character goes between, as its view resolves them.
    struct Colors {
        let working: PlatformColor
        let settled: PlatformColor
        let dropped: PlatformColor
    }

    private(set) var shown = ""
    /// It is struck through and dimmer, as letting go of the microphone would drop it.
    private(set) var struck = false
    /// Where the sweep is, how far it goes and how fast, in characters from the pending text's start.
    private var front = 0.0
    private var target = 0.0
    private var speed = 0.0
    private var stepped: CFTimeInterval = 0
    private var colors: Colors?
    private var timer: Timer?

    /// How long the sweep takes to reach the newest words, and how many characters its edge is soft over.
    private static let sweep: CFTimeInterval = 0.9
    private static let edge = 6.0

    /// Puts `pending` in place of what was shown at the end of `storage`.
    func show(
        _ pending: String, in storage: NSTextStorage, font: PlatformFont, paragraph: NSParagraphStyle, colors: Colors, redraw: @escaping () -> Void
    ) {
        guard pending != shown else { return }
        let old = shown.utf16.count
        let base = max(0, storage.length - old)
        let new = pending.utf16.count
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: struck ? colors.dropped : colors.settled, .paragraphStyle: paragraph]
        if struck { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
        storage.replaceCharacters(in: NSRange(location: base, length: old), with: NSAttributedString(string: pending, attributes: attributes))
        shown = pending
        self.colors = colors
        let now = CACurrentMediaTime()
        front = min(front, Double(new))
        if new > old {
            target = Double(new) + Self.edge
            speed = (target - front) / Self.sweep
        }
        target = min(target, Double(new) + Self.edge)
        stepped = now
        step(storage)
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self, weak storage] timer in
            guard let self, let storage else { return timer.invalidate() }
            let going = self.step(storage)
            redraw()
            guard !going else { return }
            timer.invalidate()
            self.timer = nil
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// Strikes what it shows through and dims it, or no longer does.
    func strike(_ struck: Bool, in storage: NSTextStorage) {
        self.struck = struck
        let length = shown.utf16.count
        guard let colors, length > 0, length <= storage.length else { return }
        let range = NSRange(location: storage.length - length, length: length)
        guard struck else {
            storage.removeAttribute(.strikethroughStyle, range: range)
            storage.addAttribute(.foregroundColor, value: colors.settled, range: range)
            step(storage)
            return
        }
        storage.addAttributes([.strikethroughStyle: NSUnderlineStyle.single.rawValue, .foregroundColor: colors.dropped], range: range)
    }

    /// `text` without the pending text at its end.
    func committed(_ text: String) -> String {
        guard !shown.isEmpty, text.hasSuffix(shown) else { return text }
        return String(text.dropLast(shown.count))
    }

    /// Forgets the pending text, which the draft now holds or which was dropped.
    func clear() {
        timer?.invalidate()
        timer = nil
        front = 0
        target = 0
        shown = ""
        struck = false
    }

    /// Colours the characters the sweep is over for now; false once all have settled.
    @discardableResult
    private func step(_ storage: NSTextStorage) -> Bool {
        let length = shown.utf16.count
        guard let colors, length > 0, length <= storage.length else { return false }
        let now = CACurrentMediaTime()
        front = min(target, front + speed * (now - stepped))
        stepped = now
        let base = storage.length - length
        let from = struck ? 0 : max(0, Int(front - Self.edge) - 1)
        storage.beginEditing()
        for index in from..<length {
            let settled = min(1, max(0, (front - Double(index)) / Self.edge))
            let color = struck ? colors.dropped : Self.mix(colors.working, colors.settled, settled)
            storage.addAttribute(.foregroundColor, value: color, range: NSRange(location: base + index, length: 1))
        }
        storage.endEditing()
        return front < target
    }

    private static func components(_ color: PlatformColor) -> (CGFloat, CGFloat, CGFloat, CGFloat) {
        var (red, green, blue, alpha): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 1)
        #if os(macOS)
        (color.usingColorSpace(.sRGB) ?? color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        #else
        color.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        #endif
        return (red, green, blue, alpha)
    }

    /// `from` turned `amount` of the way into `to`.
    static func mix(_ from: PlatformColor, _ to: PlatformColor, _ amount: Double) -> PlatformColor {
        let a = components(from)
        let b = components(to)
        let t = CGFloat(amount)
        let alpha = a.3 + (b.3 - a.3) * t
        return PlatformColor(red: a.0 + (b.0 - a.0) * t, green: a.1 + (b.1 - a.1) * t, blue: a.2 + (b.2 - a.2) * t, alpha: alpha)
    }
}
