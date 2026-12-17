import AppIntents
import MotileShared
import SwiftUI
import WidgetKit

struct BotEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Bot"
    static let defaultQuery = BotQuery()

    let id: String
    let name: String
    let serverName: String

    init(_ bot: WidgetBot) {
        id = bot.id
        name = bot.name
        serverName = bot.serverName
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", subtitle: serverName.isEmpty ? nil : "\(serverName)")
    }
}

/// The bots the app last left, which the widget's settings offer.
struct BotQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [BotEntity] {
        SharedState.bots.filter { identifiers.contains($0.id) }.map(BotEntity.init)
    }

    func suggestedEntities() async throws -> [BotEntity] {
        SharedState.bots.map(BotEntity.init)
    }
}

struct ChooseBot: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Choose a Bot"
    static let description = IntentDescription("The bot whose chat the widget opens.")

    @Parameter(title: "Bot")
    var bot: BotEntity?
}

struct BotEntry: TimelineEntry {
    let date: Date
    /// Nil until a bot is chosen, or once the chosen one is gone.
    let bot: WidgetBot?
    /// Its face, once the app has left the faces.
    let face: FaceDrawing?

    init(_ bot: WidgetBot?, date: Date = .now) {
        self.date = date
        self.bot = bot
        face = bot.flatMap { SharedState.botFace($0.shape) }
    }

    /// What the widget gallery shows before any bot is chosen.
    static var sample: BotEntry {
        let sample = WidgetBot(
            serverId: "", serverName: "", botId: "", chatId: "", name: "Scout", shape: "cloud", color: "blue",
            preview: "The deploys went out fine. All three services answer, and the error rate is back to where it was.",
            lastAt: Date.now.timeIntervalSince1970
        )
        return BotEntry(SharedState.bots.first ?? sample)
    }
}

/// The chosen bot as the app or a push last left it, which reload the timelines when it changes.
/// It is read again at midnight, when "9:41 AM" becomes "Yesterday".
struct BotProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> BotEntry {
        .sample
    }

    func snapshot(for configuration: ChooseBot, in context: Context) async -> BotEntry {
        let chosen = SharedState.bots.first { $0.id == configuration.bot?.id }
        guard let chosen else { return context.isPreview ? .sample : BotEntry(nil) }
        return BotEntry(chosen)
    }

    func timeline(for configuration: ChooseBot, in context: Context) async -> Timeline<BotEntry> {
        let chosen = SharedState.bots.first { $0.id == configuration.bot?.id }
        let midnight = Calendar.current.startOfDay(for: .now.addingTimeInterval(24 * 60 * 60))
        return Timeline(entries: [BotEntry(chosen)], policy: .after(midnight))
    }
}

struct BotWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: WidgetKind.bot, intent: ChooseBot.self, provider: BotProvider()) { entry in
            BotWidgetView(entry: entry)
                .containerBackground(WidgetTheme.background, for: .widget)
        }
        .configurationDisplayName("Bot")
        .description("Talk to a bot from your Home Screen.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryCircular, .accessoryRectangular])
        .promptsForUserConfiguration()
    }
}

struct BotWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: BotEntry

    var body: some View {
        if let bot = entry.bot {
            switch family {
            case .accessoryCircular: circular.widgetURL(bot.link)
            case .accessoryRectangular: rectangular(bot).widgetURL(bot.link)
            // A small widget is one place to tap: its box to write in.
            case .systemSmall: system(bot).widgetURL(bot.composeLink)
            default: system(bot).widgetURL(bot.link)
            }
        } else {
            unchosen
        }
    }

    /// No bot chosen, or the chosen one is gone. On the Lock Screen a tap while customizing it
    /// edits the widget; on the Home Screen a hold does.
    @ViewBuilder private var unchosen: some View {
        switch family {
        case .accessoryCircular:
            ZStack {
                AccessoryWidgetBackground()
                Text("Bot").font(.widget(.sm, weight: .medium))
            }
        case .accessoryRectangular:
            Text("Choose a bot")
                .font(.widget(.md, weight: .semibold))
                .frame(maxWidth: .infinity, alignment: .leading)
        default:
            Text("Hold to choose a bot")
                .font(.widget(.sm, weight: .medium))
                .foregroundStyle(WidgetTheme.mutedForeground)
                .multilineTextAlignment(.center)
        }
    }

    /// The bot's face beside its name and what it is up to, what it said last, and a box to write to it.
    private func system(_ bot: WidgetBot) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                WidgetFace(face: entry.face, side: 34)
                    .foregroundStyle(WidgetTheme.bot(bot.color))
                    .widgetAccentable()
                VStack(alignment: .leading, spacing: 1) {
                    Text(bot.name)
                        .font(.widget(.md, weight: .semibold))
                        .foregroundStyle(WidgetTheme.foreground)
                    Text(bot.status(now: entry.date))
                        .font(.widget(.xs, weight: .medium))
                        .foregroundStyle(statusColor(bot.state))
                }
                .lineLimit(1)
            }
            Text(bot.preview)
                .font(.widget(.sm))
                .foregroundStyle(WidgetTheme.foreground)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            if family == .systemSmall {
                ChatBox(name: bot.name)
            } else {
                Link(destination: bot.composeLink) { ChatBox(name: bot.name) }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func statusColor(_ state: WidgetBot.State) -> Color {
        switch state {
        case .needsYou: WidgetTheme.warning
        case .working: WidgetTheme.process
        case .idle, .resting: WidgetTheme.mutedForeground
        }
    }

    private var circular: some View {
        ZStack {
            AccessoryWidgetBackground()
            WidgetFace(face: entry.face, side: 30)
                .widgetAccentable()
        }
    }

    private func rectangular(_ bot: WidgetBot) -> some View {
        HStack(spacing: 8) {
            WidgetFace(face: entry.face, side: 28)
                .widgetAccentable()
            VStack(alignment: .leading, spacing: 0) {
                Text(bot.name)
                    .font(.widget(.md, weight: .semibold))
                    .lineLimit(1)
                Text(bot.preview.isEmpty ? bot.status(now: entry.date) : bot.preview)
                    .font(.widget(.sm))
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A box as the composer is, which opens the chat with the keyboard up.
struct ChatBox: View {
    let name: String

    var body: some View {
        HStack(spacing: 4) {
            Text("Message \(name)")
                .font(.widget(.sm))
                .foregroundStyle(WidgetTheme.mutedForeground)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            ZStack {
                Circle().fill(WidgetTheme.primary)
                ArrowUp()
                    .stroke(WidgetTheme.primaryForeground, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                    .frame(width: 14, height: 14)
            }
            .frame(width: 28, height: 28)
        }
        .padding(.leading, 12)
        .padding(.trailing, 5)
        .frame(height: 38)
        .background(WidgetTheme.input, in: Capsule())
    }
}

/// Lucide's arrow-up, as the composer's button that sends shows it.
private struct ArrowUp: Shape {
    func path(in rect: CGRect) -> Path {
        let unit = min(rect.width, rect.height) / 14
        func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * unit, y: rect.minY + y * unit) }
        var path = Path()
        path.move(to: at(0, 7))
        path.addLine(to: at(7, 0))
        path.addLine(to: at(14, 7))
        path.move(to: at(7, 0))
        path.addLine(to: at(7, 14))
        return path
    }
}

/// A bot's face, stroked in the foreground style; a circle until the faces come.
struct WidgetFace: View {
    let face: FaceDrawing?
    let side: CGFloat

    var body: some View {
        if let fitted = face?.fitted(side: side) {
            Path(fitted.path)
                .stroke(style: StrokeStyle(lineWidth: fitted.lineWidth, lineCap: .round, lineJoin: .round))
                .frame(width: side, height: side)
        } else {
            Circle()
                .stroke(lineWidth: side / 12)
                .frame(width: side, height: side)
        }
    }
}
