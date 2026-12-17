import Foundation

/// What the app leaves in the App Group for its extensions: what the agents do and the bots, for
/// the widgets, and the badge, which the notification extension counts on from.
public enum SharedState {
    private static let workKey = "work"
    private static let badgeKey = "badge"
    private static let badgeThreadsKey = "badgeThreads"
    private static let botFacesKey = "botFaces"
    private static let botsKey = "bots"

    static var defaults: UserDefaults = UserDefaults(suiteName: SharedKeys.appGroup) ?? .standard

    public static var work: [ServerWork] {
        guard let data = defaults.data(forKey: workKey) else { return [] }
        return (try? Pushed.decoder.decode([ServerWork].self, from: data)) ?? []
    }

    /// Keeps the work; whether it changed, so the widget's timeline is reloaded only then.
    @discardableResult
    public static func setWork(_ work: [ServerWork]) -> Bool {
        guard work != self.work, let data = try? Pushed.encoder.encode(work) else { return false }
        defaults.set(data, forKey: workKey)
        return true
    }

    /// Every server's bots, for the Bot widget to pick one of and draw it.
    public static var bots: [WidgetBot] {
        guard let data = defaults.data(forKey: botsKey) else { return [] }
        return (try? Pushed.decoder.decode([WidgetBot].self, from: data)) ?? []
    }

    /// Keeps the bots; whether they changed, so the widget's timelines are reloaded only then.
    @discardableResult
    public static func setBots(_ bots: [WidgetBot]) -> Bool {
        guard bots != self.bots, let data = try? Pushed.encoder.encode(bots) else { return false }
        defaults.set(data, forKey: botsKey)
        return true
    }

    /// What an alert of a bot's chat says of the bot, for while the app isn't running; whether it changed.
    @discardableResult
    public static func botHeard(_ alert: PushedAlert) -> Bool {
        guard let botId = alert.botId else { return false }
        return setBots(bots.map { $0.serverId == alert.serverId && $0.botId == botId ? $0.hearing(alert) : $0 })
    }

    /// The core's count, as the app last heard it.
    public static var badge: Int {
        get { defaults.integer(forKey: badgeKey) }
        set { defaults.set(newValue, forKey: badgeKey) }
    }

    /// The threads alerted while the app was away, which the badge counts on top of `badge`.
    public static var badgeThreads: [String] {
        get { defaults.stringArray(forKey: badgeThreadsKey) ?? [] }
        set { defaults.set(newValue, forKey: badgeThreadsKey) }
    }

    /// The app heard the core's count: what was counted while it was away is in it now.
    public static func setBadge(_ count: Int) {
        badge = count
        badgeThreads = []
    }

    /// Counts the thread of an alert that came while the app was away; the badge to show.
    public static func badgeAfterAlert(threadId: String) -> Int {
        var threads = badgeThreads
        if !threads.contains(threadId) {
            threads.append(threadId)
            badgeThreads = threads
        }
        return badge + threads.count
    }

    /// Keeps the core's faces, `[{"shape": "cloud", "drawing": {…}}]`, which the notification
    /// extension and the Bot widget draw a bot's face with; whether they changed.
    @discardableResult
    public static func setBotFaces(_ faces: [[String: Any]]) -> Bool {
        let drawings = Dictionary(faces.compactMap { face in (face["shape"] as? String).map { ($0, face["drawing"] ?? [:]) } }, uniquingKeysWith: { first, _ in first })
        guard let data = try? JSONSerialization.data(withJSONObject: drawings), data != defaults.data(forKey: botFacesKey) else { return false }
        defaults.set(data, forKey: botFacesKey)
        return true
    }

    /// The face of `shape` as the app last heard it from the core.
    public static func botFace(_ shape: String) -> FaceDrawing? {
        guard let data = defaults.data(forKey: botFacesKey),
              let drawings = try? JSONSerialization.jsonObject(with: data) as? [String: [String: Any]],
              let drawing = drawings[shape] else { return nil }
        return FaceDrawing(json: drawing)
    }
}
