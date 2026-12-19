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

/// One of the account's servers a message names, `[studio](motile://server/<key>)`, or one of its
/// server groups, `[Minis](motile://server-group/<id>)`, which the core finds and the composer and
/// the transcript show as a chip with the server's or the group's icon. In the transcript it opens
/// the server's or the group's card.
struct ServerMention: Equatable {
    /// The server's key, or the group's id.
    let id: String
    /// One of `ServerIcon`'s, or the group's own.
    let icon: String
    /// The mention as the text writes it.
    let written: String
    let group: Bool

    fileprivate static let prefix = "motile://server/"
    fileprivate static let groupPrefix = "motile://server-group/"

    init(id: String, icon: String, written: String, group: Bool) {
        self.id = id
        self.icon = icon
        self.written = written
        self.group = group
    }

    init?(json: JSON?) {
        guard let json, !json.string("id").isEmpty else { return nil }
        self.init(id: json.string("id"), icon: json.string("icon"), written: json.string("written"), group: json.bool("group"))
    }

    var symbol: Symbol { ServerIcon(rawValue: icon)?.symbol ?? (group ? .group : .server) }

    fileprivate var address: String { (group ? Self.groupPrefix : Self.prefix) + id + "/" + icon }

    /// The server or the group a chip's address names, written as `written`.
    fileprivate init?(address: String, written: String) {
        let group = address.hasPrefix(Self.groupPrefix)
        guard group || address.hasPrefix(Self.prefix) else { return nil }
        let parts = address.dropFirst((group ? Self.groupPrefix : Self.prefix).count).split(separator: "/", maxSplits: 1)
        guard parts.count == 2 else { return nil }
        self.init(id: String(parts[0]), icon: String(parts[1]), written: written, group: group)
    }
}

/// A bot a message names: a group chat's member, `@Scout`, or any bot by its link,
/// `[Scout](motile://bot/<server>/<bot>)`, which the core finds and the composer and the transcript
/// show as a chip in its bot's colour, with its face. It opens the bot's card.
struct MemberMention: Equatable {
    let botID: String
    let name: String
    /// The bot's colour, as the chip came with it.
    let color: BotColor?
    /// The link that names a bot outside a group chat, as the text writes it.
    let link: String?

    fileprivate static let prefix = "motile://bot/"

    var written: String { link ?? "@" + name }

    init(botID: String, name: String, color: BotColor? = nil, link: String? = nil) {
        self.botID = botID
        self.name = name
        self.color = color
        self.link = link
    }

    init?(json: JSON?) {
        guard let json, !json.string("bot_id").isEmpty else { return nil }
        let color = BotColor(rawValue: json.string("color").replacingOccurrences(of: "bot-", with: ""))
        self.init(botID: json.string("bot_id"), name: json.string("name"), color: color, link: json.optionalString("written"))
    }

    /// The bot a chip names, written as `written`: `@` and its name, or its link.
    init(botID: String, written: String) {
        guard !written.hasPrefix("@") else {
            self.init(botID: botID, name: String(written.dropFirst()))
            return
        }
        let name = written.dropFirst().prefix { $0 != "]" }
        self.init(botID: botID, name: String(name), link: written)
    }

    init(face: GroupFace) {
        self.init(botID: face.botID, name: face.name, color: face.color)
    }
}

/// A model, a server or a bot a message names, whose chip shows the agent's logo, the server's
/// icon or the bot's face and opens its card.
enum ChipMention: Equatable {
    case model(ModelMention)
    case server(ServerMention)
    case member(MemberMention)

    var kind: SkillChip.Kind {
        switch self {
        case .model: .model
        case .server: .server
        case .member: .member
        }
    }

    var written: String {
        switch self {
        case .model(let model): model.written
        case .server(let server): server.written
        case .member(let member): member.written
        }
    }

    /// What a chip's text keeps to say what it names: the model's address, the server's with its
    /// icon, or the member's bot's.
    var address: String {
        switch self {
        case .model(let model): model.address
        case .server(let server): server.address
        case .member(let member): MemberMention.prefix + member.botID
        }
    }

    /// A link's chip, which is one as soon as the link is whole.
    var isLink: Bool {
        switch self {
        case .model: false
        case .server: true
        case .member(let member): member.link != nil
        }
    }

    var url: URL? { address.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed).flatMap(URL.init(string:)) }

    /// What the chip shows before its name.
    var icon: SkillChip.Icon {
        switch self {
        case .model(let model): .picture(model.agent.logo(size: .sm))
        case .server(let server): .symbol(server.symbol)
        case .member: .symbol(.botFace)
        }
    }

    /// The mention a menu row or a chip of the core names.
    init?(json: JSON) {
        if let model = ModelMention(json: json.object("model")) {
            self = .model(model)
        } else if let server = ServerMention(json: json.object("server")) {
            self = .server(server)
        } else if let member = MemberMention(json: json.object("member")) {
            self = .member(member)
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
        if address.hasPrefix(MemberMention.prefix) {
            self = .member(MemberMention(botID: String(address.dropFirst(MemberMention.prefix.count)), written: written))
            return
        }
        guard let server = ServerMention(address: address, written: written) else { return nil }
        self = .server(server)
    }
}

extension NSAttributedString {
    /// The model, the server or the member whose chip is at the index.
    func chipMention(at index: Int) -> ChipMention? {
        guard index < length, let address = attribute(.motileMention, at: index, effectiveRange: nil) as? String else { return nil }
        return ChipMention(address: address, written: attribute(.motileSkill, at: index, effectiveRange: nil) as? String ?? "")
    }
}
