import Foundation

/// A model a message names, `model:claude-code/claude-opus-5-5`, which the core finds and the
/// composer and the transcript show as a chip with the agent's logo. In the transcript it opens
/// the model's card.
struct ModelMention: Equatable {
    let agent: Agent
    let id: String
    /// The mention as the text writes it.
    let written: String

    private static let prefix = "motile://model/"

    /// What a chip's text keeps to say which model it names, as the core writes it.
    var address: String { Self.prefix + agent.rawValue + "/" + id }

    init(agent: Agent, id: String, written: String) {
        self.agent = agent
        self.id = id
        self.written = written
    }

    init?(json: JSON?) {
        guard let json, let agent = Agent(rawValue: json.string("agent")) else { return nil }
        self.init(agent: agent, id: json.string("id"), written: json.string("written"))
    }

    /// The model a chip's address names, written as `written`.
    init?(address: String, written: String) {
        guard address.hasPrefix(Self.prefix) else { return nil }
        let parts = address.dropFirst(Self.prefix.count).split(separator: "/", maxSplits: 1)
        guard parts.count == 2, let agent = Agent(rawValue: String(parts[0])) else { return nil }
        self.init(agent: agent, id: String(parts[1]), written: written)
    }
}

/// One of the account's servers a message names, `[studio](motile://server/<key>)`, which the core
/// finds and the composer and the transcript show as a chip with the server's icon. In the
/// transcript it opens the server's card.
struct ServerMention: Equatable {
    let id: String
    let icon: ServerIcon
    /// The mention as the text writes it.
    let written: String

    fileprivate static let prefix = "motile://server/"

    init(id: String, icon: ServerIcon, written: String) {
        self.id = id
        self.icon = icon
        self.written = written
    }

    init?(json: JSON?) {
        guard let json, !json.string("id").isEmpty else { return nil }
        self.init(id: json.string("id"), icon: ServerIcon(name: json.string("icon")), written: json.string("written"))
    }
}

/// A model or a server a message names, whose chip shows the agent's logo or the server's icon and
/// opens its card.
enum ChipMention: Equatable {
    case model(ModelMention)
    case server(ServerMention)

    var kind: SkillChip.Kind {
        switch self {
        case .model: .model
        case .server: .server
        }
    }

    var written: String {
        switch self {
        case .model(let model): model.written
        case .server(let server): server.written
        }
    }

    /// What a chip's text keeps to say what it names: the model's address, or the server's with its icon.
    var address: String {
        switch self {
        case .model(let model): model.address
        case .server(let server): ServerMention.prefix + server.id + "/" + server.icon.rawValue
        }
    }

    var url: URL? { address.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed).flatMap(URL.init(string:)) }

    /// What the chip shows before its name.
    var icon: SkillChip.Icon {
        switch self {
        case .model(let model): .picture(model.agent.logo(size: .sm))
        case .server(let server): .symbol(server.icon.symbol)
        }
    }

    /// The mention a menu row or a chip of the core names.
    init?(json: JSON) {
        if let model = ModelMention(json: json.object("model")) {
            self = .model(model)
        } else if let server = ServerMention(json: json.object("server")) {
            self = .server(server)
        } else {
            return nil
        }
    }

    /// The mention a chip's address names, written as `written`.
    init?(address: String, written: String) {
        if let model = ModelMention(address: address, written: written) {
            self = .model(model)
            return
        }
        guard address.hasPrefix(ServerMention.prefix) else { return nil }
        let parts = address.dropFirst(ServerMention.prefix.count).split(separator: "/", maxSplits: 1)
        guard parts.count == 2 else { return nil }
        self = .server(ServerMention(id: String(parts[0]), icon: ServerIcon(name: String(parts[1])), written: written))
    }
}

extension NSAttributedString {
    /// The model or the server whose chip is at the index.
    func chipMention(at index: Int) -> ChipMention? {
        guard index < length, let address = attribute(.motileMention, at: index, effectiveRange: nil) as? String else { return nil }
        return ChipMention(address: address, written: attribute(.motileSkill, at: index, effectiveRange: nil) as? String ?? "")
    }
}
