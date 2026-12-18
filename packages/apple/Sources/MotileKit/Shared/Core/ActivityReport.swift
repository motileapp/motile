import Foundation

/// What the user and the agents did on the servers counted, as the core lays it out for the
/// Activity tab of the usage route.
struct ActivityReport {
    struct Tile: Identifiable {
        let label: String
        let value: String
        let detail: String

        var id: String { label }
    }

    /// Where work came from: a kind of client of the user's, the agents or the servers, or a project.
    struct Source: Identifiable {
        let id: String
        let label: String
        /// None for a project.
        let symbol: Symbol?
        let color: Int
        let messages: Int
        let turns: Int
        let seconds: Double
        let messagePoints: [Double]
        let turnPoints: [Double]
        let secondPoints: [Double]
        /// The user's time on its devices.
        let engagedSeconds: Double
        let engagedPoints: [Double]
        let messageLegend: Legend
        let turnLegend: Legend
        let secondLegend: Legend
        let engagedLegend: Legend
    }

    /// What the chart's legend says of a source in one measure.
    struct Legend {
        /// "3h 24m (5%)": its total and its share of all the sources'.
        let total: String
        /// Each point's, with its share of that point.
        let points: [String]
        /// Every shape these take, their digits as zeros, to hold the widest's room.
        let shapes: [String]

        init(json: JSON) {
            total = json.string("total")
            points = json["points"] as? [String] ?? []
            shapes = json["shapes"] as? [String] ?? []
        }
    }

    struct Client: Identifiable {
        let device: String
        let name: String
        let client: String
        let detail: String
        let symbol: Symbol
        let color: Int
        let messages: Int
        let turns: Int
        let engagedSeconds: Double
        /// The user's time on it and its messages: "2h 10m · 31 messages".
        let summary: String
        let share: Double
        let lastSeen: Date?
        let active: Bool
        let thisDevice: Bool
        let removed: Bool

        var id: String { device }
    }

    /// When the work was done: the hours of a day in a row, the hours of a week a row a day, or the
    /// days of weeks a row a weekday, split into four hours for up to thirty days.
    struct Heatmap {
        struct Cell {
            /// What it says when chosen, part by part: "Wed, Nov 11, 17:00–18:00", "42m", "12 messages", "3 turns".
            let said: [String]
            /// From 0, nothing, to 4, by the user's time in it next to the cell with the most.
            let timeLevel: Int
            /// From 0 to 4, by its messages next to the cell with the most.
            let messageLevel: Int
        }

        struct AxisLabel: Identifiable {
            let column: Int
            let label: String

            var id: Int { column }
        }

        /// The rows' names, or none for a single row.
        let rows: [String]
        let columns: Int
        let axis: [AxisLabel]
        /// Row by row; one yet to come is nil.
        let cells: [Cell?]
        /// The cell of now, which the heatmap starts on.
        let latest: Int
        /// What a cell is: "an hour", "four hours" or "a day".
        let unit: String
        /// Every shape each part of the cells' `said` takes, which the caption keeps the room of.
        let saidShapes: [[String]]

        var rowCount: Int { columns == 0 ? 0 : cells.count / columns }

        init(json: JSON) {
            rows = json.strings("rows")
            columns = json.int("columns")
            axis = json.objects("axis").map { AxisLabel(column: $0.int("column"), label: $0.string("label")) }
            cells = (json["cells"] as? [Any] ?? []).map { cell in
                guard let cell = cell as? JSON else { return nil }
                return Cell(said: cell.strings("said"), timeLevel: cell.int("time_level"), messageLevel: cell.int("message_level"))
            }
            latest = json.int("latest")
            unit = json.string("unit")
            saidShapes = (json["said_shapes"] as? [[String]]) ?? []
        }
    }

    struct Line: Identifiable {
        let name: String
        let agent: Agent?
        let serverID: String?
        let server: String?
        let turns: Int
        let detail: String
        let share: Double

        var id: String { "\(agent?.rawValue ?? "")/\(serverID ?? "")/\(name)" }
    }

    struct Fact: Identifiable {
        let label: String
        let value: String
        let detail: String

        var id: String { label }
    }

    struct Feature: Identifiable {
        let id: String
        let label: String
        let count: Int
        let share: Double
        let detail: String
    }

    struct FeatureGroup: Identifiable {
        let name: String
        let count: Int
        let features: [Feature]
        /// Which of two columns side by side it goes in, 0 or 1.
        let column: Int

        var id: String { name }
    }

    let empty: Bool
    /// Only the period's shape, while the servers are asked.
    let loading: Bool
    let starts: [Date]
    /// The time of each start as the chart says it when pointed at: "Wed 5 PM" or "Wed, Nov 11".
    let pointedLabels: [String]
    /// Every shape those take, their digits as zeros, which the label keeps the room of.
    let pointedShapes: [String]
    let tiles: [Tile]
    let sources: [Source]
    /// The same work by project in each measure: the biggest five, then the rest as one.
    let projectMessages: [Source]
    let projectTurns: [Source]
    let projectEngaged: [Source]
    let projectTime: [Source]
    /// All the work in each measure, the user's time on several devices at once counted once.
    let totalMessages: Legend
    let totalTurns: Legend
    let totalEngaged: Legend
    let totalTime: Legend
    /// Where the chart of the user's time, and of the agents', draws its lines.
    let engagedTicks: [Double]
    let secondTicks: [Double]
    /// What each of those lines says: "1h 30m".
    let engagedTickLabels: [String]
    let secondTickLabels: [String]
    let clients: [Client]
    let heatmap: Heatmap
    let busiestTime: String?
    let busiestMessages: String?
    let outcomes: [Line]
    let agents: [Line]
    let models: [Line]
    let projects: [Line]
    let facts: [Fact]
    let features: [FeatureGroup]
    let agentFeatures: [Feature]

    init(json: JSON) {
        empty = json.bool("empty")
        loading = json.bool("loading")
        starts = (json["starts"] as? [NSNumber] ?? []).map { Date(timeIntervalSince1970: $0.doubleValue) }
        let hourly = starts.count > 1 && starts[1].timeIntervalSince(starts[0]) < 86_400
        pointedLabels = starts.map {
            hourly ? $0.formatted(.dateTime.weekday().hour()) : $0.formatted(.dateTime.weekday().month(.abbreviated).day())
        }
        pointedShapes = pointedLabels.shapes
        tiles = json.objects("tiles").map { Tile(label: $0.string("label"), value: $0.string("value"), detail: $0.string("detail")) }
        sources = json.objects("sources").map(Self.source)
        let byProject = json.object("project_sources") ?? [:]
        projectMessages = byProject.objects("messages").map(Self.source)
        projectTurns = byProject.objects("turns").map(Self.source)
        projectEngaged = byProject.objects("engaged").map(Self.source)
        projectTime = byProject.objects("time").map(Self.source)
        let totals = json.object("totals") ?? [:]
        totalMessages = Legend(json: totals.object("messages") ?? [:])
        totalTurns = Legend(json: totals.object("turns") ?? [:])
        totalEngaged = Legend(json: totals.object("engaged") ?? [:])
        totalTime = Legend(json: totals.object("time") ?? [:])
        engagedTicks = (json["engaged_ticks"] as? [NSNumber] ?? []).map(\.doubleValue)
        secondTicks = (json["second_ticks"] as? [NSNumber] ?? []).map(\.doubleValue)
        engagedTickLabels = json["engaged_tick_labels"] as? [String] ?? []
        secondTickLabels = json["second_tick_labels"] as? [String] ?? []
        clients = json.objects("clients").map { client in
            Client(
                device: client.string("device"), name: client.string("name"), client: client.string("client"),
                detail: client.string("detail"), symbol: Self.symbol(client.string("symbol")), color: client.int("color"),
                messages: client.int("messages"), turns: client.int("turns"),
                engagedSeconds: client.double("engaged_seconds"), summary: client.string("summary"), share: client.double("share"),
                lastSeen: client.optionalDouble("last_seen").map(Date.init(timeIntervalSince1970:)),
                active: client.bool("active"), thisDevice: client.bool("this_device"), removed: client.bool("removed"))
        }
        heatmap = Heatmap(json: json.object("heatmap") ?? [:])
        busiestTime = json.optionalString("busiest_time")
        busiestMessages = json.optionalString("busiest_messages")
        let lines = { (key: String) in
            json.objects(key).map { line in
                Line(
                    name: line.string("name"), agent: line.optionalString("agent").flatMap(Agent.init(rawValue:)),
                    serverID: line.optionalString("server_id"), server: line.optionalString("server"), turns: line.int("turns"),
                    detail: line.string("detail"),
                    share: line.double("share"))
            }
        }
        outcomes = lines("outcomes")
        agents = lines("agents")
        models = lines("models")
        projects = lines("projects")
        facts = json.objects("facts").map { Fact(label: $0.string("label"), value: $0.string("value"), detail: $0.string("detail")) }
        let feature = { (line: JSON) in
            Feature(
                id: line.string("id"), label: line.string("label"), count: line.int("count"), share: line.double("share"),
                detail: line.string("detail"))
        }
        features = json.objects("features").map { group in
            FeatureGroup(
                name: group.string("name"), count: group.int("count"), features: group.objects("features").map(feature),
                column: group.int("column"))
        }
        agentFeatures = json.objects("agent_features").map(feature)
    }

    private static func source(_ source: JSON) -> Source {
        let points = { (key: String) in (source[key] as? [NSNumber] ?? []).map(\.doubleValue) }
        let symbol = source.string("symbol")
        return Source(
            id: source.string("id"), label: source.string("label"), symbol: symbol.isEmpty ? nil : Self.symbol(symbol),
            color: source.int("color"), messages: source.int("messages"), turns: source.int("turns"),
            seconds: source.double("seconds"), messagePoints: points("message_points"), turnPoints: points("turn_points"),
            secondPoints: points("second_points"), engagedSeconds: source.double("engaged_seconds"),
            engagedPoints: points("engaged_points"), messageLegend: Legend(json: source.object("message_legend") ?? [:]),
            turnLegend: Legend(json: source.object("turn_legend") ?? [:]), secondLegend: Legend(json: source.object("second_legend") ?? [:]),
            engagedLegend: Legend(json: source.object("engaged_legend") ?? [:]))
    }

    /// The symbol the core names, by its case's name.
    private static func symbol(_ name: String) -> Symbol {
        switch name {
        case "laptop": .laptop
        case "smartphone": .smartphone
        case "tablet": .tablet
        case "monitor": .monitor
        case "bot": .bot
        default: .monitorSmartphone
        }
    }
}

extension Sequence<String> {
    /// Every shape these take, their digits as zeros.
    var shapes: [String] {
        Array(Set(map { String($0.map { $0.isASCII && $0.isNumber ? "0" : $0 }) })).sorted()
    }
}
