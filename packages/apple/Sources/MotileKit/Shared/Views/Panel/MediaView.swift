import SwiftUI

/// The images and videos of the thread, the newest first, in squares that fill the panel's width.
/// The core loads them ahead of where the grid is scrolled to, first those kept on this device.
struct MediaSurface: View {
    @Environment(AppStore.self) private var store
    let threadID: String?

    var body: some View {
        if let threadID {
            let media = store.threadMedia[threadID]
            VStack(spacing: 0) {
                if let media, media.count > 0 {
                    PanelBar {
                        Text(Self.summary(media))
                            .font(.ui(.xs, weight: .medium))
                            .foregroundStyle(Color.themeMutedForeground)
                        Spacer()
                    }
                }
                GeometryReader { space in
                    MediaGrid(threadID: threadID, media: media, layout: MediaGridLayout(size: space.size))
                }
            }
            .id(threadID)
        } else {
            NoMedia()
        }
    }

    private static func summary(_ media: ThreadMedia) -> String {
        let parts = [(media.count - media.videos, "image"), (media.videos, "video")].filter { $0.0 > 0 }
        return parts.map { "\($0.0) \($0.1)\($0.0 == 1 ? "" : "s")" }.joined(separator: " · ")
    }
}

private struct NoMedia: View {
    var body: some View {
        PanelMessage(text: "The images and videos of the thread show up here.")
    }
}

/// Only the squares in sight and those close by are there, each at its place.
private struct MediaGrid: View {
    @Environment(AppStore.self) private var store
    @Environment(\.panelInView) private var inView
    let threadID: String
    let media: ThreadMedia?
    let layout: MediaGridLayout
    /// The row at the top of what is in sight.
    @State private var row = 0

    var body: some View {
        Group {
            if let media, media.count > 0 {
                ScrollView { squares(media) }
            } else if media != nil {
                NoMedia()
            } else {
                PanelLoading()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onChange(of: inView ? layout.wanted(from: row) : nil, initial: true) { _, wanted in
            if let wanted { store.listMedia(threadID, count: wanted) }
        }
    }

    private func squares(_ media: ThreadMedia) -> some View {
        let count = media.items.count
        let side = layout.side
        return VStack(spacing: 0) {
            ZStack(alignment: .topLeading) {
                ForEach(layout.drawn(from: row, of: count).map { Square(index: $0, media: media.items[count - 1 - $0]) }) { square in
                    let place = layout.place(of: square.index)
                    MediaSquare(threadID: threadID, media: square.media, side: side)
                        .equatable()
                        .offset(x: place.x, y: place.y)
                }
            }
            .frame(maxWidth: .infinity, minHeight: CGFloat(layout.rows(count)) * side, alignment: .topLeading)
            .onGeometryChange(for: Int.self) { Int((-$0.frame(in: .scrollView).minY / side).rounded(.down)) } action: { row = max($0, 0) }
            if media.older > 0 {
                Spinner(size: ControlSize.large.symbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .frame(maxWidth: .infinity)
                    .padding(.top, panelEndRoom)
            }
        }
        .padding(.bottom, panelEndRoom)
    }

    private struct Square: Identifiable {
        let index: Int
        let media: GalleryMedia
        var id: String { media.id }
    }
}

/// One image or video, cropped to a square. The gap around it is only drawn: the square takes
/// clicks up to its neighbours'. Equatable, so that only those that change are made again as the grid scrolls.
private struct MediaSquare: View, Equatable {
    static let gap: CGFloat = 2
    /// How long it is there before its picture is fetched, so that flying past thousands fetches none.
    private static let settles: Duration = .milliseconds(50)

    @Environment(AppStore.self) private var store
    let threadID: String
    let media: GalleryMedia
    let side: CGFloat
    @State private var decoded: CGImage?
    @State private var failed = false
    @State private var hovering = false

    static func == (one: Self, other: Self) -> Bool {
        one.threadID == other.threadID && one.media == other.media && one.side == other.side
    }

    var body: some View {
        let shown = side - Self.gap
        let image = decoded ?? kept
        ZStack {
            Color.themeBackgroundSecondary
            if let image {
                Image(decorative: image, scale: 1)
                    .resizable()
                    .interpolation(.high)
                    .scaledToFill()
                    .frame(width: shown, height: shown)
                    .clipped()
            } else if media.picture == nil || failed {
                Image(media.video ? .play : .image, size: .lg)
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .frame(width: shown, height: shown)
        .clipped()
        .mediaSource(media.viewed, picture: image, fills: true)
        .frame(width: side, height: side)
        .button(PictureButtonStyle(hovering: hovering), action: open)
        .overlay {
            if media.video, image != nil {
                // As a reply's video shows it.
                let size = ControlSize.large
                Image(.play, size: size.symbol)
                    .foregroundStyle(Color.themeForeground)
                    .frame(width: size.height, height: size.height)
                    .background(Circle().fill(Color.themeOverlayButton))
                    .overlay(Circle().strokeBorder(Color.themeBorderOverlayButton))
                    .allowsHitTesting(false)
            }
        }
        .onHover { hovering = $0 }
        .contextMenu {
            MenuItem("Show in Chat", symbol: .messageSquareText) { store.showInChat(media.viewed) }
            MenuItem("Add to Message", symbol: .paperclip) { store.addToMessage(media.media, name: media.name) }
        }
        .tooltip(media.name)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(media.name)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { open() }
        .task(id: decodedPixels) { await load() }
    }

    private func open() {
        store.view(threadMedia: threadID, media.id)
    }

    /// How large the picture is decoded on its longer side, for its shorter one to fill the
    /// square: in steps, so that resizing the panel doesn't decode it again at every size.
    private var decodedPixels: CGFloat {
        let step: CGFloat = 64
        let square = (side / step).rounded(.up) * step * Platform.pixelsPerPoint
        guard let pixels = media.pixels, pixels.width > 0, pixels.height > 0 else { return square * 2 }
        let ratio = max(pixels.width, pixels.height) / min(pixels.width, pixels.height)
        return (square * min(ratio, 4)).rounded()
    }

    private var key: String? { media.picture.map { "\($0)#square\(Int(decodedPixels))" } }

    /// The picture as a square that was here before decoded it, for this one to show at once.
    private var kept: CGImage? { key.flatMap(Pictures.cached) }

    /// Fetches and decodes the picture, unless the square is scrolled past at once.
    private func load() async {
        guard let picture = media.picture, let key else { return }
        let pixels = decodedPixels
        if let kept {
            decoded = kept
            return
        }
        guard (try? await Task.sleep(for: Self.settles)) != nil else { return }
        store.fetchMedia(picture) { fetched in
            guard case .success(let file) = fetched else { return failed = true }
            Pictures.decode(file, id: key, of: picture, maxPixels: pixels) { image in
                decoded = image
                failed = image == nil
            }
        }
    }
}

/// The square's picture at opacity lit-picture under the pointer and under a finger; the play mark over it stays.
private struct PictureButtonStyle: ButtonStyle {
    let hovering: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .opacity(.litPicture, when: hovering || configuration.isPressed)
            .lightsAtOnce(configuration)
    }
}
