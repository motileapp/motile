package app.motile.core

import app.motile.platform.Symbol
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** What the user and the agents did on the servers counted, as the core lays it out for the Activity tab of the usage view. */
data class ActivityReport(
    val empty: Boolean,
    /** Only the period's shape, while the servers are asked. */
    val loading: Boolean,
    /** When each bucket starts, in seconds since 1970. */
    val starts: List<Double>,
    val tiles: List<Tile>,
    val sources: List<Source>,
    /** The same work by project in each measure: the biggest five, then the rest as one. */
    val projectMessages: List<Source>,
    val projectTurns: List<Source>,
    val projectEngaged: List<Source>,
    val projectTime: List<Source>,
    /** All the work in each measure, the user's time on several devices at once counted once. */
    val totalMessages: Legend,
    val totalTurns: Legend,
    val totalEngaged: Legend,
    val totalTime: Legend,
    /** Where the chart of the user's time, and of the agents', draws its lines. */
    val engagedTicks: List<Double>,
    val secondTicks: List<Double>,
    /** What each of those lines says: "1h 30m". */
    val engagedTickLabels: List<String>,
    val secondTickLabels: List<String>,
    val clients: List<Client>,
    val heatmap: Heatmap,
    val busiestTime: String?,
    val busiestMessages: String?,
    val outcomes: List<Line>,
    val agents: List<Line>,
    val models: List<Line>,
    val projects: List<Line>,
    val facts: List<Fact>,
    val features: List<FeatureGroup>,
    val agentFeatures: List<Feature>,
) {
    data class Tile(val label: String, val value: String, val detail: String)

    /** Where work came from: a kind of client of the user's, the agents or the servers; or a project, which has no symbol. */
    data class Source(
        val id: String,
        val label: String,
        val symbol: Symbol?,
        val color: Int,
        val messages: Int,
        val turns: Int,
        val seconds: Double,
        val messagePoints: List<Double>,
        val turnPoints: List<Double>,
        val secondPoints: List<Double>,
        /** The user's time on its devices. */
        val engagedSeconds: Double,
        val engagedPoints: List<Double>,
        val messageLegend: Legend,
        val turnLegend: Legend,
        val secondLegend: Legend,
        val engagedLegend: Legend,
    )

    /** What the chart's legend says of a source in one measure. */
    data class Legend(
        /** "3h 24m (5%)": its total and its share of all the sources'. */
        val total: String,
        /** Each point's, with its share of that point. */
        val points: List<String>,
        /** Every shape these take, their digits as zeros, to hold the widest's room. */
        val shapes: List<String>,
    )

    data class Client(
        val device: String,
        val name: String,
        val client: String,
        val detail: String,
        val symbol: Symbol,
        val color: Int,
        val messages: Int,
        val turns: Int,
        val engagedSeconds: Double,
        /** The user's time on it and its messages: "2h 10m · 31 messages". */
        val summary: String,
        val share: Double,
        /** In seconds since 1970. */
        val lastSeen: Double?,
        val active: Boolean,
        val thisDevice: Boolean,
        val removed: Boolean,
    )

    /** When the work was done: the hours of a day in a row, the hours of a week a row a day, or the days of weeks a row a weekday, split into four hours for up to thirty days. */
    data class Heatmap(
        /** The rows' names, or none for a single row. */
        val rows: List<String>,
        val columns: Int,
        val axis: List<AxisLabel>,
        /** Row by row; one yet to come is null. */
        val cells: List<Cell?>,
        /** The cell of now, which the heatmap starts on. */
        val latest: Int,
        /** What a cell is: "an hour", "four hours" or "a day". */
        val unit: String,
        /** Every shape each part of the cells' `said` takes, which the caption keeps the room of. */
        val saidShapes: List<List<String>>,
    ) {
        /** `said` is what it says when chosen, part by part: "Wed, Nov 11, 17:00–18:00", "42m", "12 messages", "3 turns". */
        data class Cell(val said: List<String>, val timeLevel: Int, val messageLevel: Int)

        data class AxisLabel(val column: Int, val label: String)

        val rowCount: Int get() = if (columns == 0) 0 else cells.size / columns

        companion object {
            operator fun invoke(json: JSON) = Heatmap(
                rows = json.strings("rows"),
                columns = json.int("columns"),
                axis = json.objects("axis").map { AxisLabel(it.int("column"), it.string("label")) },
                cells = (json["cells"] as? JsonArray)?.map { cell ->
                    (cell as? JsonObject)?.let {
                        Cell(it.strings("said"), it.int("time_level"), it.int("message_level"))
                    }
                } ?: emptyList(),
                latest = json.int("latest"),
                unit = json.string("unit"),
                saidShapes = json.stringLists("said_shapes"),
            )
        }
    }

    data class Line(val name: String, val agent: Agent?, val serverID: String?, val server: String?, val turns: Int, val detail: String, val share: Double) {
        val id: String get() = "${agent?.raw ?: ""}/${serverID ?: ""}/$name"
    }

    data class Fact(val label: String, val value: String, val detail: String)

    data class Feature(val id: String, val label: String, val count: Int, val share: Double, val detail: String)

    /** A group of features, and which of two columns side by side it goes in, 0 or 1. */
    data class FeatureGroup(val name: String, val count: Int, val features: List<Feature>, val column: Int)

    companion object {
        operator fun invoke(json: JSON): ActivityReport {
            fun lines(key: String) = json.objects(key).map { line ->
                Line(
                    line.string("name"), Agent.of(line.optionalString("agent")), line.optionalString("server_id"), line.optionalString("server"),
                    line.int("turns"), line.string("detail"), line.double("share"),
                )
            }
            fun legend(json: JSON?) = Legend(json?.string("total") ?: "", json?.strings("points") ?: emptyList(), json?.strings("shapes") ?: emptyList())
            fun source(source: JSON) = Source(
                source.string("id"), source.string("label"), source.string("symbol").takeIf { it.isNotEmpty() }?.let(::symbol), source.int("color"),
                source.int("messages"), source.int("turns"), source.double("seconds"), source.numbers("message_points"),
                source.numbers("turn_points"), source.numbers("second_points"), source.double("engaged_seconds"),
                source.numbers("engaged_points"), legend(source.obj("message_legend")), legend(source.obj("turn_legend")),
                legend(source.obj("second_legend")), legend(source.obj("engaged_legend")),
            )
            val byProject = json.obj("project_sources")
            val totals = json.obj("totals")
            fun feature(line: JSON) = Feature(line.string("id"), line.string("label"), line.int("count"), line.double("share"), line.string("detail"))
            return ActivityReport(
                empty = json.bool("empty"),
                loading = json.bool("loading"),
                starts = json.numbers("starts"),
                tiles = json.objects("tiles").map { Tile(it.string("label"), it.string("value"), it.string("detail")) },
                sources = json.objects("sources").map(::source),
                projectMessages = byProject?.objects("messages")?.map(::source) ?: emptyList(),
                projectTurns = byProject?.objects("turns")?.map(::source) ?: emptyList(),
                projectEngaged = byProject?.objects("engaged")?.map(::source) ?: emptyList(),
                projectTime = byProject?.objects("time")?.map(::source) ?: emptyList(),
                totalMessages = legend(totals?.obj("messages")),
                totalTurns = legend(totals?.obj("turns")),
                totalEngaged = legend(totals?.obj("engaged")),
                totalTime = legend(totals?.obj("time")),
                engagedTicks = json.numbers("engaged_ticks"),
                secondTicks = json.numbers("second_ticks"),
                engagedTickLabels = json.strings("engaged_tick_labels"),
                secondTickLabels = json.strings("second_tick_labels"),
                clients = json.objects("clients").map { client ->
                    Client(
                        client.string("device"), client.string("name"), client.string("client"), client.string("detail"),
                        symbol(client.string("symbol")), client.int("color"), client.int("messages"), client.int("turns"),
                        client.double("engaged_seconds"), client.string("summary"), client.double("share"),
                        client.optionalDouble("last_seen"), client.bool("active"), client.bool("this_device"), client.bool("removed"),
                    )
                },
                heatmap = Heatmap(json.obj("heatmap") ?: JsonObject(emptyMap())),
                busiestTime = json.optionalString("busiest_time"),
                busiestMessages = json.optionalString("busiest_messages"),
                outcomes = lines("outcomes"),
                agents = lines("agents"),
                models = lines("models"),
                projects = lines("projects"),
                facts = json.objects("facts").map { Fact(it.string("label"), it.string("value"), it.string("detail")) },
                features = json.objects("features").map { group ->
                    FeatureGroup(group.string("name"), group.int("count"), group.objects("features").map(::feature), group.int("column"))
                },
                agentFeatures = json.objects("agent_features").map(::feature),
            )
        }

        /** The symbol the core names, by its name in Symbol.swift. */
        private fun symbol(name: String): Symbol = when (name) {
            "laptop" -> Symbol.Laptop
            "smartphone" -> Symbol.Smartphone
            "tablet" -> Symbol.Tablet
            "monitor" -> Symbol.Monitor
            "bot" -> Symbol.Bot
            else -> Symbol.MonitorSmartphone
        }
    }
}
