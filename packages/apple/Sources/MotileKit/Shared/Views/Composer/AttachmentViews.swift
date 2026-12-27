import SwiftUI

/// An image or a video in the composer: its picture, how far it is on its way to the server, and
/// the button that removes it. A click opens it in the viewer.
struct AttachmentTile: View {
    static let side: CGFloat = 96

    @Environment(AppStore.self) private var store
    let attachment: Attachment
    /// What its marks in the text call it by: `#1`.
    let number: String
    let open: () -> Void
    @State private var picture: CGImage?
    /// The checkerboard the picture lies on, when it has parts that are seen through.
    @State private var checker: Pictures.Checker?

    var body: some View {
        ZStack {
            if picture != nil, let checker {
                CheckerBoard(checker: checker)
            }
            if let picture {
                Image(decorative: picture, scale: 1)
                    .resizable()
                    .scaledToFit()
                    .frame(width: Self.side, height: Self.side)
            }
            if attachment.state == .preparing {
                Spinner(size: .lg)
                    .foregroundStyle(Color.themeMutedForeground)
            } else if attachment.video {
                ActionButton(icon: .play, help: "Play", variant: .secondary, round: true, action: open)
            }
        }
        .modifier(TileLook(attachment: attachment, number: failed ? nil : number, open: open))
        .mediaSource(attachment.viewed, picture: picture, fills: false, radius: tileRadius)
        .task(id: attachment.file) { loadPicture() }
    }

    /// The button that tries again takes the number's place.
    private var failed: Bool {
        guard case .failed = attachment.state else { return false }
        return true
    }

    private func loadPicture() {
        let key = "tile:\(attachment.id)"
        let show = { (image: CGImage?) in
            picture = image
            checker = Pictures.isSeenThrough(key) ? Pictures.checker(behind: key) : nil
        }
        show(Pictures.cached(key))
        guard picture == nil else { return }
        let maxPixels = Self.side * 2 * Platform.pixelsPerPoint
        let decode = { (file: URL) in
            guard attachment.video, attachment.file != nil else {
                return Pictures.decode(file, id: key, maxPixels: maxPixels, done: show)
            }
            Pictures.firstFrame(file, id: key, maxPixels: maxPixels, done: show)
        }
        if let file = attachment.file { return decode(file) }
        guard let id = attachment.attached.picture else { return }
        store.media(id) { file in
            guard let file else { return }
            decode(file)
        }
    }
}

/// The checkerboard a see-through picture lies on, in squares of `Pictures.Checker.square`.
private struct CheckerBoard: View {
    let checker: Pictures.Checker

    var body: some View {
        Canvas { context, size in
            let (one, other) = checker.colors
            let square = Pictures.Checker.square
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Color(platform: one)))
            var squares = Path()
            for row in 0..<Int((size.height / square).rounded(.up)) {
                for column in 0..<Int((size.width / square).rounded(.up)) where (row + column) % 2 == 1 {
                    squares.addRect(CGRect(x: CGFloat(column) * square, y: CGFloat(row) * square, width: square, height: square))
                }
            }
            context.fill(squares, with: .color(Color(platform: other)))
        }
    }
}

/// A file in the composer that isn't shown as a picture, as a tile beside the pictures: its kind and
/// the number its marks call it by, its name, and how far it is on its way to the server.
struct AttachmentFileTile: View {
    let attachment: Attachment
    let number: String

    var body: some View {
        Text(attachment.name)
            .font(.ui(.xxs, weight: .medium))
            .foregroundStyle(Color.themeForeground)
            .lineLimit(3)
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(width: AttachmentTile.side, height: AttachmentTile.side, alignment: .bottomLeading)
            .overlay(alignment: .topLeading) {
                Chip(attachment.kind.map { "\($0) \(number)" } ?? number, small: true)
                    .frame(maxWidth: kindWidth, alignment: .leading)
                    .padding(kindInset)
            }
            .modifier(TileLook(attachment: attachment, number: nil, open: nil))
    }
}

private let removeInset: CGFloat = 4
/// The tile's corner is concentric with the remove button.
private let tileRadius = removeInset + ControlSize.small.height / 2
/// A file's kind sits level with the remove button.
private let kindInset = removeInset + (ControlSize.small.height - Chip.compactHeight) / 2
/// A file's kind is cut short before the remove button.
private let kindWidth = AttachmentTile.side - kindInset - 4 - ControlSize.small.height - removeInset

/// The square of an attachment, a box on the composer: its edge, how far its upload is along its
/// bottom, and the button that removes it.
private struct TileLook: ViewModifier {
    @Environment(AppStore.self) private var store
    @Environment(\.surface) private var composer
    let attachment: Attachment
    /// Over a picture's corner. A file's stands beside its kind.
    let number: String?
    let open: (() -> Void)?

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: tileRadius, style: .continuous)
        let box = composer.tile
        let tile = content
            .frame(width: AttachmentTile.side, height: AttachmentTile.side)
            .background(box.color)
            .overlay(alignment: .bottom) { AttachmentProgress(attachment: attachment) }
            .overlay(alignment: .bottomLeading) {
                if let number { Chip(number, compact: true, small: true).padding(kindInset) }
            }
            .clipShape(shape)
            .overlay(shape.strokeBorder(box.border, lineWidth: 1))
        Group {
            if let open {
                tile.button(DimButtonStyle(), action: open)
            } else {
                tile
            }
        }
        .overlay(alignment: .topTrailing) {
            ActionButton(icon: .x, help: "Remove", variant: .secondary, size: .small, round: true) {
                store.removeAttachment(attachment.id)
            }
            .padding(removeInset)
        }
        .tooltip(attachment.summary)
        .accessibilityLabel(attachment.summary)
        .environment(\.surface, box)
    }
}

/// The thread of a removed server that a new thread goes on from, and the button that starts it
/// without it.
struct ContinuedThreadChip: View {
    @Environment(AppStore.self) private var store
    let from: ContinuedThread

    var body: some View {
        HStack(spacing: 5) {
            Image(.messageSquareText, size: .sm)
            Text("Continues “\(from.title)”")
                .lineLimit(1)
            ActionButton(icon: .x, help: "Start without it", size: .small, round: true) { store.dropContinuation() }
                .environment(\.row, .chip)
        }
        .modifier(ComposerChipLook())
        .tooltip("The new thread starts with everything that happened in “\(from.title)”")
    }
}

/// The capsule of the thread a message continues in the composer.
private struct ComposerChipLook: ViewModifier {
    @Environment(\.surface) private var surface

    func body(content: Content) -> some View {
        content
            .font(.ui(.xs))
            .padding(.leading, 9)
            .padding([.vertical, .trailing], 2)
            .background(surface.color(.chip), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.themeBorderAccent, lineWidth: 1))
    }
}

/// How far an attachment is on its way to the server, along its tile's bottom edge, or the button
/// that tries again when it didn't get there. Nothing once it is there.
private struct AttachmentProgress: View {
    @Environment(AppStore.self) private var store
    let attachment: Attachment

    var body: some View {
        switch attachment.state {
        case .ready, .preparing:
            EmptyView()
        case .uploading(let fraction):
            Text("\(Int(fraction * 100))%")
                .monospacedDigit()
                .font(.ui(.xxs, weight: .medium))
                .foregroundStyle(Color.themeForegroundOverPicture)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 2)
                .background(Color.themeScrimStronger)
        case .failed(let reason):
            Label("Retry", symbol: .rotateCw, size: .xs)
                .font(.ui(.xxs, weight: .medium))
                .foregroundStyle(Color.themeDestructiveForeground)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 2)
                .background(Color.themeDestructive)
                .button(DimButtonStyle()) { store.retryAttachment(attachment.id) }
                .tooltip("\(reason) Click to try again.")
        }
    }
}
