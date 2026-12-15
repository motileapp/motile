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

    init(_ bot: WidgetBot?) {
        date = .now
        self.bot = bot
        face = bot.flatMap { SharedState.botFace($0.shape) }
    }
}

/// The chosen bot as the app last left it. The app reloads the timelines when a bot changes.
struct BotProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> BotEntry {
        BotEntry(SharedState.bots.first)
    }

    func snapshot(for configuration: ChooseBot, in context: Context) async -> BotEntry {
        let bots = SharedState.bots
        let chosen = bots.first { $0.id == configuration.bot?.id }
        return BotEntry(chosen ?? (context.isPreview ? bots.first : nil))
    }

    func timeline(for configuration: ChooseBot, in context: Context) async -> Timeline<BotEntry> {
        let chosen = SharedState.bots.first { $0.id == configuration.bot?.id }
        return Timeline(entries: [BotEntry(chosen)], policy: .never)
    }
}

struct BotWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: WidgetKind.bot, intent: ChooseBot.self, provider: BotProvider()) { entry in
            BotWidgetView(bot: entry.bot, face: entry.face)
                .containerBackground(WidgetTheme.background, for: .widget)
                .widgetURL(entry.bot?.link)
        }
        .configurationDisplayName("Bot")
        .description("Opens a bot's chat.")
        .supportedFamilies([.systemSmall, .accessoryCircular, .accessoryRectangular])
        .promptsForUserConfiguration()
    }
}

struct BotWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let bot: WidgetBot?
    let face: FaceDrawing?

    var body: some View {
        if let bot {
            switch family {
            case .accessoryCircular: circular(bot)
            case .accessoryRectangular: rectangular(bot)
            default: system(bot)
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

    private func system(_ bot: WidgetBot) -> some View {
        VStack(spacing: 10) {
            WidgetFace(face: face, side: 64)
                .foregroundStyle(WidgetTheme.bot(bot.color))
                .widgetAccentable()
                .frame(maxHeight: .infinity)
            VStack(spacing: 2) {
                Text(bot.name)
                    .font(.widget(.md, weight: .semibold))
                    .foregroundStyle(WidgetTheme.foreground)
                if !bot.serverName.isEmpty {
                    Text(bot.serverName)
                        .font(.widget(.xs))
                        .foregroundStyle(WidgetTheme.mutedForeground)
                }
            }
            .lineLimit(1)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func circular(_ bot: WidgetBot) -> some View {
        ZStack {
            AccessoryWidgetBackground()
            WidgetFace(face: face, side: 30)
                .widgetAccentable()
        }
    }

    private func rectangular(_ bot: WidgetBot) -> some View {
        HStack(spacing: 8) {
            WidgetFace(face: face, side: 28)
                .widgetAccentable()
            Text(bot.name)
                .font(.widget(.md, weight: .semibold))
                .lineLimit(2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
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
