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

    var url: URL? { address.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed).flatMap(URL.init(string:)) }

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

    /// The agent of the model a chip's address names.
    static func agent(in address: String) -> Agent? {
        ModelMention(address: address, written: "")?.agent
    }
}

extension NSAttributedString {
    /// The model whose chip is at the index.
    func modelMention(at index: Int) -> ModelMention? {
        guard index < length, let address = attribute(.motileModel, at: index, effectiveRange: nil) as? String else { return nil }
        return ModelMention(address: address, written: attribute(.motileSkill, at: index, effectiveRange: nil) as? String ?? "")
    }
}
