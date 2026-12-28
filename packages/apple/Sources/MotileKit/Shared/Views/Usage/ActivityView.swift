import Charts
import SwiftUI

/// What the user and the agents did on the servers counted, the Activity tab of the usage route:
/// the headline numbers, the work over time, the hours of the week, the clients the user worked
/// from, how the turns went and the features used.
struct ActivityView: View {
    enum Measure: String, CaseIterable, Identifiable {
        case messages, turns, engaged, time

        var id: Self { self }

        var label: String {
            switch self {
            case .messages: "Messages"
            case .turns: "Turns"
            case .engaged: "Your Time"
            case .time: "Agent Time"
            }
        }
    }

    private enum Breakdown: String, CaseIterable, Identifiable {
        case agents, models, projects

        var id: Self { self }

        var label: String {
            switch self {
            case .agents: "Providers"
            case .models: "Models"
            case .projects: "Projects"
            }
        }
    }

    /// What the chart's bars are split by: where the work came from, or its project.
    enum Split: String, CaseIterable, Identifiable {
        case source, project

        var id: Self { self }

        var label: String { self == .source ? "Source" : "Project" }
    }

    private enum Who: String, CaseIterable, Identifiable {
        case you, agents

        var id: Self { self }

        var label: String { self == .you ? "You" : "Agents" }
    }

    /// What the heatmap's cells are coloured by.
    enum HourMeasure: String, CaseIterable, Identifiable {
        case time, messages

        var id: Self { self }

        var label: String { self == .time ? "Time Spent" : "Messages Sent" }
    }

    /// Narrower than this, the tiles go two to a row and the turns' cards under each other.
    static let besideWidth: CGFloat = 640

    @Environment(\.usagePageHeight) private var pageHeight
    let report: ActivityReport
    let period: UsageModel.Period
    @AppStorage("activity.breakdown") private var breakdown = Breakdown.agents
    @AppStorage("activity.who") private var who = Who.you
    @AppStorage("activity.hours") private var hourMeasure = HourMeasure.time
    @State private var width: CGFloat = 0

    private var beside: Bool { width >= Self.besideWidth }

    /// The most a long list shows before it scrolls: half of what the page shows.
    private var listHeight: CGFloat { max(240, pageHeight / 2) }

    var body: some View {
        VStack(alignment: .leading, spacing: 36) {
            if report.empty {
                UsageNote(text: "Nothing was done in this time. Servers keep what is done from the version that shows this on.")
            } else {
                tiles
                ActivityOverTime(report: report, period: period, beside: beside)
                hours
                if !report.clients.isEmpty { clients }
                if !report.outcomes.isEmpty { turns }
                if !report.features.isEmpty || !report.agentFeatures.isEmpty { features }
            }
            UsageOutdated(below: 40) { "Update \($0) to see what was done on it." }
        }
        // The width given, not the content's, which would keep a wide layout wide once the page narrows.
        .frame(minWidth: 0, maxWidth: .infinity, alignment: .topLeading)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    // MARK: Tiles

    private var tiles: some View {
        ActivityStatGrid(
            stats: report.tiles.map { ActivityStat(label: $0.label, value: $0.value, detail: $0.detail) },
            columns: beside ? 4 : 2, valueSize: .xl, loading: report.loading)
            .padding(.top, beside ? 0 : 8)
    }

    // MARK: Clients

    private var clients: some View {
        VStack(alignment: .leading, spacing: 12) {
            ActivityHeading(title: "Clients", detail: "Where you worked from")
            FadingScroll(maxHeight: listHeight, onCard: true) {
                VStack(spacing: 0) {
                    ForEach(report.clients) { client in
                        ActivityClientRow(client: client, beside: beside)
                        if client.id != report.clients.last?.id {
                            ThemeDivider()
                        }
                    }
                }
            }
            .card(coversCorners: true)
        }
    }

    // MARK: Hours

    private var hours: some View {
        VStack(alignment: .leading, spacing: 12) {
            ActivityHeading(
                title: "When You Work", detail: hourMeasure == .time ? report.busiestTime : report.busiestMessages,
                loading: report.loading, stacked: true
            ) {
                Segmented(HourMeasure.allCases.map { ($0.label, $0) }, selection: $hourMeasure, fills: !beside)
            }
            ActivityHeatmap(heatmap: report.heatmap, measure: hourMeasure, loading: report.loading)
                .padding(.top, 2)
        }
    }

    // MARK: Turns

    private var turns: some View {
        VStack(alignment: .leading, spacing: 12) {
            ActivityHeading(title: "Turns")
            if beside {
                HStack(alignment: .top, spacing: 12) {
                    outcomes
                        .frame(maxHeight: .infinity, alignment: .top)
                        .card()
                    breakdownCard
                        .frame(maxHeight: .infinity, alignment: .top)
                        .card(coversCorners: true)
                }
                .fixedSize(horizontal: false, vertical: true)
            } else {
                outcomes.card()
                breakdownCard.card(coversCorners: true)
            }
            if !report.facts.isEmpty {
                ActivityStatGrid(
                    stats: report.facts.map { ActivityStat(label: $0.label, value: $0.value, detail: $0.detail) },
                    columns: beside ? 4 : 2, valueSize: .lg)
                    .padding(.top, 8)
            }
        }
    }

    private var outcomes: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("How They Ended")
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
                .padding(.horizontal, 14)
                .activityTableHeader(minHeight: Self.breakdownHeaderHeight)
            ThemeDivider()
            ForEach(report.outcomes) { line in
                ActivityLineRow(line: line, tint: Self.outcomeColor(line.name))
                if line.id != report.outcomes.last?.id {
                    ThemeDivider()
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private static let breakdownPadding: CGFloat = 4
    /// The breakdown's picker with its padding, which the outcomes' header beside it matches.
    private static var breakdownHeaderHeight: CGFloat {
        ControlSize.regular.height + 2 * (Segmented<Breakdown>.inset + Segmented<Breakdown>.border + breakdownPadding)
    }

    private var breakdownCard: some View {
        let offered = Breakdown.allCases.filter { $0 != .projects || report.projects.count > 1 }
        let current = offered.contains(breakdown) ? breakdown : .agents
        let shown: [ActivityReport.Line] =
            switch current {
            case .agents: report.agents
            case .models: report.models
            case .projects: report.projects
            }
        return VStack(alignment: .leading, spacing: 0) {
            Segmented(offered.map { ($0.label, $0) }, selection: Binding { current } set: { breakdown = $0 }, fills: true)
                .padding(Self.breakdownPadding)
            ThemeDivider()
            FadingScroll(maxHeight: listHeight, onCard: true) {
                VStack(spacing: 0) {
                    ForEach(shown) { line in
                        ActivityLineRow(line: line, tint: nil)
                        if line.id != shown.last?.id {
                            ThemeDivider()
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    // MARK: Features

    private var features: some View {
        let offered = Who.allCases.filter { $0 == .you ? !report.features.isEmpty : !report.agentFeatures.isEmpty }
        let current = offered.contains(who) ? who : (offered.first ?? .you)
        return VStack(alignment: .leading, spacing: 12) {
            ActivityHeading(title: "Features", stacked: !beside && offered.count > 1) {
                if offered.count > 1 {
                    Segmented(offered.map { ($0.label, $0) }, selection: Binding { current } set: { who = $0 }, fills: !beside)
                }
            }
            switch current {
            case .you:
                if beside {
                    HStack(alignment: .top, spacing: 12) {
                        featureColumn(report.features.filter { $0.column == 0 })
                        featureColumn(report.features.filter { $0.column == 1 })
                    }
                } else {
                    featureColumn(report.features)
                }
            case .agents:
                ActivityFeatureCard(title: "Motile Tools", count: report.agentFeatures.reduce(0) { $0 + $1.count }, features: report.agentFeatures, maxHeight: listHeight)
            }
        }
    }

    private func featureColumn(_ groups: [ActivityReport.FeatureGroup]) -> some View {
        VStack(spacing: 12) {
            ForEach(groups) { group in
                ActivityFeatureCard(title: group.name, count: group.count, features: group.features, maxHeight: listHeight)
            }
        }
        .frame(maxWidth: .infinity, alignment: .top)
    }

    // MARK: Colours and words

    /// A source's colour: one of the six chart colours, the agents' colour or its tint, or muted for
    /// clients that didn't say which they are.
    static func color(_ index: Int, in scheme: ColorScheme) -> Color {
        switch index {
        case 1: .themeChart1
        case 2: .themeChart2
        case 3: .themeChart3
        case 4: .themeChart4
        case 5: .themeChart5
        case 6: .themeChart6
        case 7: .themePending
        case 8: .themePending.opacity(Opacity.colorTintChartStronger.value(for: scheme))
        default: .themeMutedForeground
        }
    }

    static func outcomeColor(_ name: String) -> Color {
        switch name {
        case "Finished": .themeSuccess
        case "Stopped": .themeMutedForeground
        case "Hit the usage limit": .themeWarning
        default: .themeDestructive
        }
    }
}

/// The work over time by where it came from or its project, with its legend: a view of its own, so that what the
/// chart points at redraws only the chart.
private struct ActivityOverTime: View {
    typealias Measure = ActivityView.Measure
    typealias Split = ActivityView.Split

    @Environment(\.colorScheme) private var scheme
    @Environment(\.surface) private var surface
    let report: ActivityReport
    let period: UsageModel.Period
    let beside: Bool
    @AppStorage("activity.measure") private var measure = Measure.messages
    @AppStorage("activity.split") private var split = Split.source
    @State private var pointed: Date?

    var body: some View {
        overTime
            .onChange(of: period) { pointed = nil }
            .lettingGo { pointed = nil }
    }

    private var shownSources: [ActivityReport.Source] {
        let sources: [ActivityReport.Source] =
            switch (split, measure) {
            case (.source, _): report.sources
            case (.project, .messages): report.projectMessages
            case (.project, .turns): report.projectTurns
            case (.project, .engaged): report.projectEngaged
            case (.project, .time): report.projectTime
            }
        return sources.filter { total(of: $0) > 0 }
    }

    private func points(of source: ActivityReport.Source) -> [Double] {
        switch measure {
        case .messages: source.messagePoints
        case .turns: source.turnPoints
        case .engaged: source.engagedPoints
        case .time: source.secondPoints
        }
    }

    private func total(of source: ActivityReport.Source) -> Double {
        switch measure {
        case .messages: Double(source.messages)
        case .turns: Double(source.turns)
        case .engaged: source.engagedSeconds
        case .time: source.seconds
        }
    }

    private func legendLine(of source: ActivityReport.Source) -> ActivityReport.Legend {
        switch measure {
        case .messages: source.messageLegend
        case .turns: source.turnLegend
        case .engaged: source.engagedLegend
        case .time: source.secondLegend
        }
    }

    /// The lines of a chart of durations, where people count time; nil leaves a count's to the chart.
    private var durationTicks: [Double]? {
        switch measure {
        case .messages, .turns: nil
        case .engaged: report.engagedTicks
        case .time: report.secondTicks
        }
    }

    /// What a line of the chart says: the core's words for a duration's, the count otherwise.
    private func amount(_ value: Double) -> String {
        let labels: [String] =
            switch measure {
            case .messages, .turns: []
            case .engaged: report.engagedTickLabels
            case .time: report.secondTickLabels
            }
        guard let index = durationTicks?.firstIndex(of: value), let label = labels[safe: index] else {
            return Int(value.rounded()).formatted()
        }
        return label
    }

    private var overTime: some View {
        VStack(alignment: .leading, spacing: 12) {
            if beside {
                ActivityHeading(title: "Over Time", stacked: true) {
                    HStack(spacing: 12) {
                        measurePicker
                        Spacer(minLength: 0)
                        splitPicker
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    ActivityHeading(title: "Over Time", overhangs: false) { splitPicker }
                    measurePicker
                }
            }
            if report.loading {
                Pulsing { RoundedRectangle(cornerRadius: Radius.md, style: .continuous).fill(surface.color(.control)) }
                    .frame(height: Self.chartHeight)
                    .padding(.top, 2)
                PlaceholderBar(width: 180, size: .xs)
            } else {
                chart.padding(.top, 2)
                legend
            }
        }
    }

    private var measurePicker: some View {
        Segmented(Measure.allCases.map { ($0.label, $0) }, selection: $measure, fills: !beside)
    }

    private var splitPicker: some View {
        Segmented(Split.allCases.map { ($0.label, $0) }, selection: $split)
    }

    /// Each source with its total and its share, or those at the time the pointer is over. Every
    /// text holds the room of the widest it can show, so the legend never moves with the pointer.
    private var legend: some View {
        let index = pointedIndex
        let sources = shownSources
        return Group {
            if sources.isEmpty {
                EmptyView()
            } else if beside {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    FlowRow(spacing: 14, lineSpacing: 6) {
                        ForEach(sources) { legendItem($0, at: index) }
                    }
                    Spacer(minLength: 0)
                    pointedTime(at: index)
                }
            } else {
                VStack(spacing: 0) {
                    legendTotal(at: index)
                        .padding(.vertical, 8)
                    ForEach(sources) { source in
                        ThemeDivider()
                        legendItem(source, at: index, apart: true)
                            .padding(.vertical, 8)
                    }
                }
                .padding(.horizontal, 4)
            }
        }
    }

    private var totalLine: ActivityReport.Legend {
        switch measure {
        case .messages: report.totalMessages
        case .turns: report.totalTurns
        case .engaged: report.totalEngaged
        case .time: report.totalTime
        }
    }

    /// The time pointed at, or the whole period, with all the work in it.
    private func legendTotal(at index: Int?) -> some View {
        let line = totalLine
        return HStack(spacing: 6) {
            Text(index.flatMap { report.pointedLabels[safe: $0] } ?? "Total")
            Spacer(minLength: 8)
            ZStack(alignment: .trailing) {
                ForEach(line.shapes, id: \.self) { Text($0).hidden() }
                Text(index.flatMap { line.points[safe: $0] } ?? line.total)
            }
            .monospacedDigit()
            .layoutPriority(1)
        }
        .font(.ui(.xs))
        .foregroundStyle(Color.themeMutedForeground)
        .lineLimit(1)
    }

    /// The time pointed at, or the whole period, with all the work in it, as one line at the end of
    /// the room of the widest it can be. The amount is a text of its own, so that it stays put while
    /// the label before it changes width.
    private func pointedTime(at index: Int?) -> some View {
        let line = totalLine
        let dot = Text(verbatim: " · ").foregroundStyle(Color.themeMutedStrongerForeground)
        return ZStack(alignment: .trailing) {
            HStack(spacing: 0) {
                ZStack {
                    ForEach(report.pointedShapes + ["Total"], id: \.self) { Text($0) }
                }
                dot
                ZStack {
                    ForEach(line.shapes, id: \.self) { Text($0) }
                }
            }
            .hidden()
            HStack(spacing: 0) {
                Text(index.flatMap { report.pointedLabels[safe: $0] } ?? "Total") + dot
                Text(index.flatMap { line.points[safe: $0] } ?? line.total)
            }
        }
        .font(.ui(.xs))
        .monospacedDigit()
        .foregroundStyle(Color.themeMutedForeground)
        .lineLimit(1)
        .fixedSize()
    }

    /// A source with its total, or its amount at `index`, in the room of the widest it can show;
    /// `apart` puts the amount at the row's end.
    private func legendItem(_ source: ActivityReport.Source, at index: Int?, apart: Bool = false) -> some View {
        let line = legendLine(of: source)
        return HStack(spacing: 6) {
            Circle()
                .fill(ActivityView.color(source.color, in: scheme))
                .frame(width: 8, height: 8)
            if let symbol = source.symbol {
                Image(symbol, size: .xs)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            Text(source.label)
                .foregroundStyle(Color.themeForeground)
                .truncationMode(.middle)
            if apart { Spacer(minLength: 8) }
            ZStack(alignment: apart ? .trailing : .leading) {
                ForEach(line.shapes, id: \.self) { Text($0).hidden() }
                Text(index.flatMap { line.points[safe: $0] } ?? line.total)
            }
            .foregroundStyle(Color.themeMutedForeground)
            .monospacedDigit()
            .layoutPriority(1)
        }
        .font(.ui(.xs))
        .lineLimit(1)
    }

    private var chart: some View {
        let sources = shownSources
        let pointedIndex = pointedIndex
        let dimmed = Opacity.disabled.value(for: scheme)
        let series = sources.map { points(of: $0) }
        let value = { (order: Int, index: Int) in max(series[order][safe: index] ?? 0, 0) }
        return Chart {
            ForEach(Array(sources.enumerated()), id: \.element.id) { order, source in
                ForEach(Array(report.starts.enumerated()), id: \.offset) { index, start in
                    BarMark(
                        x: .value("Time", start, unit: period == .day ? .hour : .day),
                        y: .value(measure.label, series[order][safe: index] ?? 0)
                    )
                    .foregroundStyle(by: .value("Source", source.id))
                    .clipShape(StackSegment(value: value(order, index), above: (order + 1..<series.count).map { value($0, index) }))
                    .opacity(pointedIndex.map { $0 == index ? 1 : dimmed } ?? 1)
                }
            }
        }
        .chartForegroundStyleScale(domain: sources.map(\.id), range: sources.map { ActivityView.color($0.color, in: scheme) })
        .chartLegend(.hidden)
        .chartPointing($pointed, starts: report.starts, marks: .bars)
        .chartXAxis {
            AxisMarks(values: .automatic(desiredCount: 5)) { _ in
                AxisValueLabel(format: period == .day ? .dateTime.hour() : .dateTime.month(.abbreviated).day())
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .modifier(DurationScale(ticks: durationTicks))
        .chartYAxis {
            if let ticks = durationTicks {
                AxisMarks(values: ticks) { mark in yMark(mark) }
            } else {
                AxisMarks(values: .automatic(desiredCount: 4)) { mark in yMark(mark) }
            }
        }
        .frame(height: Self.chartHeight)
    }

    private static let chartHeight: CGFloat = 190

    @AxisMarkBuilder private func yMark(_ mark: AxisValue) -> some AxisMark {
        AxisGridLine().foregroundStyle(Color.themeBorder)
        AxisValueLabel {
            if let value = mark.as(Double.self) { Text(amount(value)) }
        }
        .foregroundStyle(Color.themeMutedForeground)
    }

    private var pointedIndex: Int? {
        pointed.flatMap { ChartMarks.bars.index(at: $0, in: report.starts) }
    }
}

struct ActivityStat: Identifiable {
    let label: String
    let value: String
    let detail: String

    var id: String { label }
}

/// Numbers `columns` to a row, on the page itself.
private struct ActivityStatGrid: View {
    let stats: [ActivityStat]
    let columns: Int
    let valueSize: TextSize
    var loading = false

    var body: some View {
        let rows = stride(from: 0, to: stats.count, by: columns).map { Array(stats[$0..<min($0 + columns, stats.count)]) }
        Grid(horizontalSpacing: 24, verticalSpacing: 20) {
            ForEach(rows, id: \.first?.id) { row in
                GridRow(alignment: .top) {
                    ForEach(row) { stat in cell(stat) }
                    ForEach(row.count..<columns, id: \.self) { _ in Color.clear.gridCellUnsizedAxes([.horizontal, .vertical]) }
                }
            }
        }
        .padding(.horizontal, 4)
    }

    private func cell(_ stat: ActivityStat) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(stat.label)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .lineLimit(1)
            if loading {
                PlaceholderBar(width: 72, size: valueSize, weight: .semibold)
                PlaceholderBar(width: 120, size: .xxs)
            } else {
                Text(stat.value)
                    .font(.ui(valueSize, weight: .semibold))
                    .foregroundStyle(Color.themeForeground)
                    .monospacedDigit()
                    .lineLimit(1)
                    .fixedSize(horizontal: false, vertical: true)
                Text(dotted: stat.detail, dot: .themeMutedStrongestForeground)
                    .font(.ui(.xxs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .monospacedDigit()
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// A bar's part, left out under a point tall. The top one drawn is rounded on top, at most into a
/// half circle; the others are a point short of the one above.
private struct StackSegment: Shape {
    let value: Double
    /// The values of the parts above it.
    let above: [Double]

    func path(in rect: CGRect) -> Path {
        guard value > 0, rect.height >= 1 else { return Path() }
        let points = rect.height / value
        guard above.contains(where: { $0 * points >= 1 }) else {
            let radius = min(2, rect.width / 2, rect.height)
            return UnevenRoundedRectangle(topLeadingRadius: radius, topTrailingRadius: radius, style: .circular).path(in: rect)
        }
        return Path(CGRect(x: rect.minX, y: rect.minY + 1, width: rect.width, height: rect.height - 1))
    }
}

/// A section's title, with what it says under it and a control on its right, or `stacked` across
/// the row under it, where a narrow page has no room beside the title.
private struct ActivityHeading<Trailing: View>: View {
    let title: String
    var detail: String?
    /// A bar where the detail will be.
    var loading = false
    var stacked = false
    /// The control beside the title reaches past the heading rather than make it taller.
    var overhangs = true
    @ViewBuilder var trailing: Trailing

    /// How far a picker beside the title reaches past the heading, which stays as tall as a small one would make it.
    private static var trailingOverhang: CGFloat { (ControlSize.regular.height - ControlSize.small.height) / 2 }

    var body: some View {
        if stacked {
            VStack(alignment: .leading, spacing: 10) {
                words.padding(.horizontal, 4)
                trailing
            }
        } else {
            HStack(alignment: .center, spacing: 12) {
                words.padding(.leading, 4)
                Spacer(minLength: 0)
                trailing.padding(.vertical, overhangs ? -Self.trailingOverhang : 0)
            }
        }
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.ui(.md, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            if loading {
                PlaceholderBar(width: 260, size: .xs)
            } else if let detail {
                Text(dotted: detail, dot: .themeMutedStrongerForeground)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

extension ActivityHeading where Trailing == EmptyView {
    init(title: String, detail: String? = nil) {
        self.init(title: title, detail: detail) { EmptyView() }
    }
}

/// A client: its device, what it is, how it reaches the servers, and its part of your time and messages.
private struct ActivityClientRow: View {
    @Environment(\.surface) private var surface
    @Environment(\.colorScheme) private var scheme
    let client: ActivityReport.Client
    let beside: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 12) {
                badge
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(verbatim: client.name)
                            .font(.ui(.sm, weight: .medium))
                            .foregroundStyle(Color.themeForeground)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if client.thisDevice {
                            Chip("This device", small: true)
                        }
                        if client.removed {
                            Chip("Removed", muted: true, small: true)
                        }
                    }
                    if beside {
                        Text(dotted: ([client.client] + (client.detail.isEmpty ? [] : [client.detail])).joined(separator: " · "), dot: .themeMutedStrongerForeground)
                            .lineLimit(1)
                    } else {
                        Text(dotted: client.client, dot: .themeMutedStrongerForeground)
                        if !client.detail.isEmpty {
                            Text(dotted: client.detail, dot: .themeMutedStrongerForeground)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .layoutPriority(1)
                Spacer(minLength: 8)
            }
            VStack(alignment: .leading, spacing: 6) {
                ActivityBar(share: client.share, color: ActivityView.color(client.color, in: scheme))
                HStack {
                    Text(dotted: client.summary, dot: .themeMutedForeground)
                        .foregroundStyle(Color.themeForeground)
                    Spacer(minLength: 8)
                    if let seen {
                        Text(seen)
                            .foregroundStyle(Color.themeMutedStrongerForeground)
                    }
                }
                .font(.ui(.xxs))
                .monospacedDigit()
                .lineLimit(1)
            }
            .padding(.leading, scaled(32) + 12)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
    }

    private var seen: String? {
        guard !client.active else { return "Active now" }
        guard let lastSeen = client.lastSeen else { return nil }
        let ago = Time.ago(lastSeen.timeIntervalSince1970)
        return ago == "now" ? "Seen just now" : "Seen \(ago) ago"
    }

    private var badge: some View {
        let color = ActivityView.color(client.color, in: scheme)
        return Image(client.symbol, size: .md)
            .foregroundStyle(color)
            .frame(width: scaled(32), height: scaled(32))
            .background(RoundedRectangle(cornerRadius: Radius.md, style: .continuous).fill(color.wash()))
    }
}

/// An outcome, an agent, a model, a project or a starter: its name, how long its turns took, and
/// its part of them.
private struct ActivityLineRow: View {
    let line: ActivityReport.Line
    let tint: Color?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                if let agent = line.agent {
                    Circle()
                        .fill(agent.color)
                        .frame(width: 8, height: 8)
                } else if let tint {
                    Circle()
                        .fill(tint)
                        .frame(width: 8, height: 8)
                }
                Text(verbatim: line.name)
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if let server = line.server {
                    Text(server)
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                Text(dotted: line.detail, dot: .themeMutedStrongerForeground)
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                Text(line.turns.formatted())
                    .foregroundStyle(Color.themeForeground)
                    .frame(minWidth: scaled(36), alignment: .trailing)
            }
            .font(.ui(.xs))
            .monospacedDigit()
            ActivityBar(share: line.share, color: tint ?? line.agent?.color ?? .themeMutedForeground)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
    }
}

/// The features of a group as a table under a header of its name and total, each with how often
/// it was used, scrolling past `maxHeight`.
private struct ActivityFeatureCard: View {
    let title: String
    let count: Int
    let features: [ActivityReport.Feature]
    let maxHeight: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(title)
                    .foregroundStyle(Color.themeForeground)
                Spacer(minLength: 8)
                Text(count.formatted())
                    .foregroundStyle(Color.themeMutedForeground)
                    .monospacedDigit()
            }
            .font(.ui(.sm, weight: .medium))
            .padding(.horizontal, 14)
            .activityTableHeader()
            ThemeDivider()
            FadingScroll(maxHeight: maxHeight, onCard: true) {
                VStack(spacing: 0) {
                    ForEach(features) { feature in
                        row(feature)
                        if feature.id != features.last?.id {
                            ThemeDivider()
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .card(coversCorners: true)
    }

    private func row(_ feature: ActivityReport.Feature) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(feature.label)
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(2)
                if !feature.detail.isEmpty {
                    Text(dotted: feature.detail, dot: .themeMutedStrongerForeground)
                        .font(.ui(.xxs))
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(1)
                }
            }
            .padding(.vertical, 8)
            Spacer(minLength: 8)
            ActivityBar(share: feature.share, color: .themeChart1)
                .frame(width: scaled(56))
            Text(feature.count.formatted())
                .foregroundStyle(Color.themeForeground)
                .frame(minWidth: scaled(32), alignment: .trailing)
        }
        .font(.ui(.xs))
        .monospacedDigit()
        .padding(.horizontal, 14)
        .frame(minHeight: scaled(40))
    }
}

/// The heatmap's slots of the cells that have come, so that a tap where none has yet goes to the page.
private struct FilledSlots: Shape {
    let cells: [ActivityReport.Heatmap.Cell?]
    let columns: Int
    let pitch: CGFloat
    let rowPitch: CGFloat

    func path(in rect: CGRect) -> Path {
        var path = Path()
        guard columns > 0 else { return path }
        for (index, cell) in cells.enumerated() where cell != nil {
            path.addRect(CGRect(x: CGFloat(index % columns) * pitch, y: CGFloat(index / columns) * rowPitch, width: pitch, height: rowPitch))
        }
        return path
    }
}

/// A part of the whole as a thin bar across what it is given.
private struct ActivityBar: View {
    @Environment(\.surface) private var surface
    let share: Double
    let color: Color

    var body: some View {
        ZStack {
            Capsule().fill(surface.color(.control))
            ShareCapsule(share: share).fill(color)
        }
        .frame(height: 4)
    }
}

/// A capsule from the leading edge across `share` of the width, never shorter than it is tall.
private struct ShareCapsule: Shape {
    let share: Double

    func path(in rect: CGRect) -> Path {
        guard share > 0 else { return Path() }
        let width = max(rect.width * min(share, 1), rect.height)
        return Capsule().path(in: CGRect(x: rect.minX, y: rect.minY, width: width, height: rect.height))
    }
}

/// When the work was done, each cell as busy as its colour is strong. The cell the pointer was over,
/// a finger slid onto or was tapped last says what was done in it, the cell of now to start with.
/// The gaps between the cells are only drawn: each cell's hit area reaches halfway into them.
private struct ActivityHeatmap: View {
    private static let gap: CGFloat = 3

    @Environment(\.surface) private var surface
    let heatmap: ActivityReport.Heatmap
    let measure: ActivityView.HourMeasure
    /// Only the cells' places, with nothing in them yet.
    let loading: Bool
    @State private var chosen: Int?
    @State private var width: CGFloat = 0

    private var shown: Int { chosen ?? heatmap.latest }

    /// A cell and the gap after it.
    private var pitch: CGFloat { (width + Self.gap) / CGFloat(max(heatmap.columns, 1)) }
    /// As tall as wide up to a limit, and never shorter than its row's name.
    private var cellHeight: CGFloat { max(min(max(pitch - Self.gap, 4), scaled(18)), Self.labelLine) }
    private static let labelLine = PlatformFont.ui(.xxs).textLineHeight.rounded(.up)
    /// Small cells round less, so that they stay squares and don't turn into dots.
    private var corner: CGFloat { max(min(Radius.xs, min(pitch - Self.gap, cellHeight) / 4), 0) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 8) {
                if !heatmap.rows.isEmpty {
                    VStack(alignment: .leading, spacing: Self.gap) {
                        ForEach(heatmap.rows.indices, id: \.self) { row in
                            Text(heatmap.rows[row])
                                .font(.ui(.xxs))
                                .foregroundStyle(Color.themeMutedForeground)
                                .lineLimit(1)
                                .frame(height: cellHeight)
                        }
                    }
                    .fixedSize()
                }
                VStack(alignment: .leading, spacing: 6) {
                    if loading {
                        Pulsing { cells }.allowsHitTesting(false)
                    } else {
                        cells
                    }
                    axis
                }
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            }
            caption
        }
        .onChange(of: [heatmap.columns, heatmap.cells.count, heatmap.latest]) { chosen = nil }
        .lettingGo { chosen = nil }
    }

    /// The cells drawn at once, each in a slot that reaches halfway into the gaps around it, which
    /// the pointer, a tap or a sliding finger picks.
    private var cells: some View {
        let rowPitch = cellHeight + Self.gap
        let fills = (0..<5).map(fill)
        let chosenIndex = loading ? nil : shown
        return Canvas { context, _ in
            guard width > 0, heatmap.columns > 0 else { return }
            for (index, cell) in heatmap.cells.enumerated() {
                guard let cell else { continue }
                let rect = CGRect(
                    x: CGFloat(index % heatmap.columns) * pitch + Self.gap / 2, y: CGFloat(index / heatmap.columns) * rowPitch + Self.gap / 2,
                    width: max(pitch - Self.gap, 0), height: cellHeight)
                let level = min(max(measure == .time ? cell.timeLevel : cell.messageLevel, 0), 4)
                context.fill(Path(roundedRect: rect, cornerRadius: corner, style: .continuous), with: .style(fills[level]))
                guard index == chosenIndex else { continue }
                let edge = Path(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), cornerRadius: max(corner - 0.5, 0), style: .continuous)
                context.stroke(edge, with: .color(.themeForeground), lineWidth: 1)
            }
        }
        .frame(width: width + Self.gap, height: CGFloat(heatmap.rowCount) * rowPitch)
        .contentShape(FilledSlots(cells: heatmap.cells, columns: heatmap.columns, pitch: pitch, rowPitch: rowPitch))
        .onTapGesture(coordinateSpace: .local) { slid(to: $0) }
        .onContinuousHover(coordinateSpace: .local) { phase in
            guard case .active(let location) = phase else { return }
            slid(to: location)
        }
        #if os(iOS)
        .gesture(ScrubPan { slid(to: $0) })
        .sensoryFeedback(.selection, trigger: chosen) { _, new in new != nil }
        #endif
        .padding(-Self.gap / 2)
    }

    private func slid(to location: CGPoint) {
        guard location.x >= 0, location.y >= 0 else { return }
        let column = Int(location.x / pitch)
        let row = Int(location.y / (cellHeight + Self.gap))
        guard column < heatmap.columns, row < heatmap.rowCount else { return }
        let index = row * heatmap.columns + column
        guard (heatmap.cells[safe: index] ?? nil) != nil, chosen != index else { return }
        chosen = index
    }

    /// Each label from the left edge of its column.
    private var axis: some View {
        ZStack(alignment: .topLeading) {
            Text(verbatim: " ").font(.ui(.xxs)).hidden()
            ForEach(heatmap.axis) { label in
                Text(label.label)
                    .font(.ui(.xxs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .fixedSize()
                    .offset(x: CGFloat(label.column) * pitch)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func fill(_ level: Int) -> AnyShapeStyle {
        switch level {
        case 0: AnyShapeStyle(surface.color(.control))
        case 1: AnyShapeStyle(Color.themeChart1.at(.colorTintChart))
        case 2: AnyShapeStyle(Color.themeChart1.at(.colorTintChartStronger))
        case 3: AnyShapeStyle(Color.themeChart1.at(.colorTintChartStrongest))
        default: AnyShapeStyle(Color.themeChart1)
        }
    }

    /// What the chosen cell holds and the key to the colours: beside each other, or the key under it
    /// where they don't fit. Each part of what the cell says holds the room of the widest it can be,
    /// so neither the parts nor the key move as the cell changes.
    private var caption: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                said
                Spacer(minLength: 8)
                key
            }
            VStack(alignment: .leading, spacing: 8) {
                said
                key
            }
        }
        .font(.ui(.xxs))
        .monospacedDigit()
    }

    @ViewBuilder private var said: some View {
        if loading {
            PlaceholderBar(width: 220, size: .xxs)
        } else if let cell = heatmap.cells[safe: shown] ?? nil {
            HStack(spacing: 0) {
                ForEach(heatmap.saidShapes.indices, id: \.self) { part in
                    if part > 0 {
                        Text(verbatim: " · ").foregroundStyle(Color.themeMutedStrongerForeground)
                    }
                    ZStack(alignment: .leading) {
                        ForEach(heatmap.saidShapes[part], id: \.self) { Text(verbatim: $0).hidden() }
                        Text(verbatim: cell.said[safe: part] ?? "")
                    }
                }
            }
            .foregroundStyle(Color.themeMutedForeground)
            .lineLimit(1)
            .fixedSize()
            .accessibilityRepresentation { Text(verbatim: cell.said.joined(separator: " · ")) }
        }
    }

    private var key: some View {
        HStack(spacing: Self.gap) {
            Text("Less")
                .foregroundStyle(Color.themeMutedForeground)
                .padding(.trailing, 3)
            ForEach(0..<5, id: \.self) { level in
                RoundedRectangle(cornerRadius: min(Radius.xs, 10 / 4), style: .continuous)
                    .fill(fill(level))
                    .frame(width: 10, height: 10)
            }
            Text("More")
                .foregroundStyle(Color.themeMutedForeground)
                .padding(.leading, 3)
        }
        .fixedSize()
    }
}

private extension View {
    /// The header row of a card that is a table, filled as a table's header is.
    func activityTableHeader(minHeight: CGFloat = scaled(40)) -> some View {
        frame(maxWidth: .infinity, minHeight: minHeight, alignment: .leading)
            .background(
                Color.themeCardAccent,
                in: UnevenRoundedRectangle(topLeadingRadius: Radius.lg, topTrailingRadius: Radius.lg, style: .continuous))
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}

/// A chart of durations ends at its last line, so that its lines fall where people count time.
private struct DurationScale: ViewModifier {
    let ticks: [Double]?

    func body(content: Content) -> some View {
        if let top = ticks?.last, top > 0 {
            content.chartYScale(domain: 0...top)
        } else {
            content
        }
    }
}
