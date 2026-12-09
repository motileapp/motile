import Foundation

/// An issue tracker whose tab the right panel offers once the settings turn it on.
enum Integration: String, CaseIterable, Identifiable {
    case linear, ricrac

    var id: String { rawValue }

    var title: String {
        switch self {
        case .linear: "Linear"
        case .ricrac: "Ricrac"
        }
    }

    var summary: String {
        switch self {
        case .linear: "Browse, file and change Linear issues, and hand them to an agent."
        case .ricrac: "Browse, file and change Ricrac issues, and hand them to an agent."
        }
    }

    var symbol: Symbol {
        switch self {
        case .linear: .linear
        case .ricrac: .ricrac
        }
    }

    /// The shortcut's command that shows its tab.
    var command: String { "rightPanel.\(rawValue)" }

    var preference: String { "integration.\(rawValue)" }

    var onByDefault: Bool { self == .linear }
}

/// The workspace and team a tracker's tab lists for a project.
struct TrackerPick: Codable, Equatable {
    var workspace: String?
    var team: String?
}

extension TrackerPick {
    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        self.init(workspace: try? fields.decode(String.self, forKey: .workspace), team: try? fields.decode(String.self, forKey: .team))
    }
}

/// How a tracker's tab lists issues, the same in every project.
struct TrackerFilter: Codable, Equatable {
    var mine = true
    /// The kinds of status listed, or none for all of them.
    var states = ["unstarted", "started"]
    /// The statuses folded up, by id.
    var folded: Set<String> = []
}

extension TrackerFilter {
    /// A field that is missing or of another type keeps its default.
    init(from decoder: Decoder) throws {
        self.init()
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        if let mine = try? fields.decode(Bool.self, forKey: .mine) { self.mine = mine }
        if let states = try? fields.decode([String].self, forKey: .states) { self.states = states }
        if let folded = try? fields.decode(Set<String>.self, forKey: .folded) { self.folded = folded }
    }
}

extension PanelTab {
    /// The integration the tab is of, which hides it while it is off.
    var integration: Integration? {
        switch self {
        case .linear, .linearIssue: .linear
        case .ricrac, .ricracIssue: .ricrac
        default: nil
        }
    }
}
