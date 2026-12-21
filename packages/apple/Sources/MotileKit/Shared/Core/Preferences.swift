import Foundation
import Observation

/// The settings alike on every device of the account, by name, as the core last sent them. A name
/// that is missing, or whose value is of another type, has its default.
@Observable
final class Preferences {
    @ObservationIgnored weak var store: AppStore?
    private(set) var values: JSON
    @ObservationIgnored private let defaults: UserDefaults
    /// How many of this device's changes of each name the core hasn't answered yet. Until it has,
    /// what it sends was made before them, and this device's value stands.
    @ObservationIgnored private var unanswered: [String: Int] = [:]

    /// Starts from what the core sent last time, or this device's own before it ever sent them.
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let kept = defaults.data(forKey: Self.cacheKey).flatMap { try? JSONSerialization.jsonObject(with: $0) as? JSON }
        values = kept ?? Self.seeds(from: defaults)
    }

    func bool(_ name: String, or fallback: Bool) -> Bool {
        guard let number = values[name] as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else { return fallback }
        return number.boolValue
    }

    func int(_ name: String) -> Int? {
        guard let number = values[name] as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        return number.intValue
    }

    func string(_ name: String) -> String? {
        values[name] as? String
    }

    func strings(_ name: String) -> [String] {
        (values[name] as? [Any])?.compactMap { $0 as? String } ?? []
    }

    func decoded<Value: Decodable>(_ name: String, as type: Value.Type = Value.self) -> Value? {
        guard let value = values[name], !(value is NSNull) else { return nil }
        return Self.decode(value, as: type)
    }

    /// An object's entries that decode as `Value`, leaving out the others.
    func entries<Value: Decodable>(_ name: String, as type: Value.Type = Value.self) -> [String: Value] {
        guard let object = values[name] as? JSON else { return [:] }
        return object.compactMapValues { Self.decode($0, as: type) }
    }

    /// Sets it on every device, and shows it here at once. Nil unsets it.
    func set(_ name: String, _ value: Any?) {
        values[name] = value
        keep()
        unanswered[name, default: 0] += 1
        store?.core.send("set_preferences", ["preferences": [name: value ?? NSNull()]]) { [weak self] result in
            self?.answered(name)
            if case .failure(let error) = result { self?.store?.alert(error) }
        }
    }

    func answered(_ name: String) {
        let left = (unanswered[name] ?? 0) - 1
        unanswered[name] = left > 0 ? left : nil
    }

    func set(_ name: String, encoding value: some Encodable) {
        guard let data = try? JSONEncoder().encode(value),
              let json = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed) else { return }
        set(name, json)
    }

    /// Takes the account's preferences from the core, and says whether they changed.
    func received(_ account: JSON) -> Bool {
        var account = account.filter { !($0.value is NSNull) }
        for name in unanswered.keys { account[name] = values[name] }
        guard !NSDictionary(dictionary: account).isEqual(to: values) else { return false }
        values = account
        keep()
        return true
    }

    private func keep() {
        defaults.set(try? JSONSerialization.data(withJSONObject: values), forKey: Self.cacheKey)
    }

    private static let cacheKey = "accountPreferences"

    private static func decode<Value: Decodable>(_ value: Any, as type: Value.Type) -> Value? {
        guard let data = try? JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    /// What this device kept itself before the preferences were the account's, for the core to
    /// take as its values from before.
    static func seeds(from defaults: UserDefaults) -> JSON {
        var seeds: JSON = [:]
        let bools = [
            "send.steers", "providerLimits.manageNewThreads", "sidebar.workingShelf", "transcript.turnChanges",
            "integration.linear", "integration.ricrac", "new.worktree",
        ]
        for name in bools {
            if let value = defaults.object(forKey: name) as? Bool { seeds[name] = value }
        }
        let perServer = ["new.model-", "new.effort-", "new.agentAccount-", "new.server-"]
        let named = defaults.dictionaryRepresentation().keys.filter { key in perServer.contains { key.hasPrefix($0) } }
        for name in ["new.access", "new.project"] + named {
            if let value = defaults.string(forKey: name) { seeds[name] = value }
        }
        if let launcher = defaults.stringArray(forKey: "panel.launcher") { seeds["panel.launcher"] = launcher }
        if let methods = defaults.dictionary(forKey: "pullRequest.methods") { seeds["pullRequest.methods"] = methods }
        for name in ["linear.filter", "linear.choices", "linear.last", "ricrac.filter", "ricrac.choices", "ricrac.last"] {
            if let data = defaults.data(forKey: name), let value = try? JSONSerialization.jsonObject(with: data) { seeds[name] = value }
        }
        return seeds.filter { JSONSerialization.isValidJSONObject([$0.key: $0.value]) }
    }
}
