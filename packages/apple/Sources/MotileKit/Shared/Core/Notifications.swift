import MotileShared
import SwiftUI

/// How alerts reach the user on this device.
enum NotificationMode: String, CaseIterable, Identifiable, Codable {
    case off, notifications, sound
    case notificationsAndSound = "notifications_and_sound"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .off: "Off"
        case .notifications: "Notifications Only"
        case .sound: "Sound Only"
        case .notificationsAndSound: "Notifications with Sound"
        }
    }

    /// Whether it posts the system's notifications, which the system has to allow.
    var notifies: Bool { self == .notifications || self == .notificationsAndSound }
}

/// Which alerts the user wants: those of threads, then those of bots and group chats.
struct AlertChoices: Codable, Equatable {
    var finished = true
    var failed = true
    var approval = true
    var question = true
    var plan = true
    var dialog = true
    var limit = true
    var highlight = true
    var botReplied = true
    var botRoutine = true
    var groupReplied = true
    var botFailed = true
    var botWaits = true
    var botLimit = true
    var botHighlight = true

    enum CodingKeys: String, CodingKey {
        case finished, failed, approval, question, plan, dialog, limit, highlight
        case botReplied = "bot_replied", botRoutine = "bot_routine", groupReplied = "group_replied"
        case botFailed = "bot_failed", botWaits = "bot_waits", botLimit = "bot_limit", botHighlight = "bot_highlight"
    }

    struct Row {
        let title: String
        let choice: WritableKeyPath<AlertChoices, Bool>
    }

    static let threads: [Row] = [
        Row(title: AlertKind.finished.label, choice: \.finished),
        Row(title: AlertKind.failed.label, choice: \.failed),
        Row(title: AlertKind.approval.label, choice: \.approval),
        Row(title: AlertKind.question.label, choice: \.question),
        Row(title: AlertKind.plan.label, choice: \.plan),
        Row(title: AlertKind.dialog.label, choice: \.dialog),
        Row(title: AlertKind.limit.label, choice: \.limit),
        Row(title: AlertKind.highlight.label, choice: \.highlight),
    ]

    static let bots: [Row] = [
        Row(title: AlertKind.replied.label, choice: \.botReplied),
        Row(title: AlertKind.routine.label, choice: \.botRoutine),
        Row(title: "Group chat replies", choice: \.groupReplied),
        Row(title: AlertKind.failed.label, choice: \.botFailed),
        Row(title: AlertKind.other.label, choice: \.botWaits),
        Row(title: AlertKind.limit.label, choice: \.botLimit),
        Row(title: AlertKind.highlight.label, choice: \.botHighlight),
    ]
}

/// This device's notification settings, which the core keeps.
struct NotificationSettings: Codable, Equatable {
    var mode = NotificationMode.notificationsAndSound
    /// While Motile is in front on another thread, an alert shows inside it.
    var toasts = false
    var choices = AlertChoices()
    /// A phone shows what the agents do while they work.
    var live = false

    init() {}

    init(json: JSON) {
        guard let data = try? JSONSerialization.data(withJSONObject: json),
            let settings = try? JSONDecoder().decode(NotificationSettings.self, from: data)
        else { return }
        self = settings
    }

    var json: JSON {
        guard let data = try? JSONEncoder().encode(self), let json = try? JSONSerialization.jsonObject(with: data) as? JSON else { return [:] }
        return json
    }
}

/// What the settings say of notifications, on every client.
enum NotificationsText {
    static let delivery = "Delivery"
    static let mode = "Alerts from your agents, bots and group chats."
    static let refusedOnMac = "Allow notifications for Motile in System Settings."
    static let refusedOnPhone = "Allow notifications for Motile in Settings."
    static let toasts = "When you're looking at another thread."
    static let threads = "Threads"
    static let bots = "Bots"
    static let live = "Show what your agents are doing on the Lock Screen while they work."
    static let widget = "Add the Agents widget to your Home Screen or Lock Screen to see them at a glance."
}

extension AlertKind {
    /// What the thread did, as its sidebar row says it.
    var label: String {
        switch self {
        case .finished: "Finished"
        case .failed: "Failed"
        case .approval: "Needs approval"
        case .question: "Has a question"
        case .plan: "Has a plan"
        case .limit: "Usage limit reached"
        case .dialog: "Waits on a dialog"
        case .replied: "Replied"
        case .routine: "Ran a routine"
        case .highlight: "Highlighted for you"
        case .other: "Needs you"
        }
    }

    /// The symbol its sidebar row shows for it.
    var symbol: Symbol {
        switch self {
        case .finished: .flag
        case .failed: .circleAlert
        case .approval: .shield
        case .question: .messageCircleQuestionMark
        case .plan: .clipboardList
        case .limit: .clock
        case .dialog: .appWindow
        case .replied: .messageSquare
        case .routine: .repeat
        case .highlight: .highlighter
        case .other: .bell
        }
    }

    var color: Color {
        switch self {
        case .finished, .replied, .routine, .highlight: .themeSuccess
        case .failed: .themeDestructive
        case .approval, .question, .plan, .limit, .dialog, .other: .themeWarning
        }
    }
}

/// How an alert shows, as the core decided from the settings and where the user is.
struct AlertShown: Equatable {
    /// A notification of the system.
    let system: Bool
    let sound: Bool
    /// A toast inside the client, which opens the thread.
    let toast: Bool
}

/// The core's `alert` event.
struct AlertEvent: Equatable {
    let alert: PushedAlert
    let serverName: String
    let shown: AlertShown

    init?(json: JSON) {
        guard let data = json.object("alert").flatMap({ try? JSONSerialization.data(withJSONObject: $0) }),
            let alert = try? Pushed.decoder.decode(PushedAlert.self, from: data)
        else { return nil }
        let shown = json.object("shown") ?? [:]
        self.alert = alert
        serverName = json.string("server_name")
        self.shown = AlertShown(system: shown.bool("system"), sound: shown.bool("sound"), toast: shown.bool("toast"))
    }
}

/// What shows the alerts the system shows on this platform. The store shows the toasts itself.
protocol AlertPresenting: AnyObject {
    func present(_ alert: AlertEvent)
    func threadOpened(serverId: String, threadId: String)
}

/// Where a phone's pushes come from.
enum PushService: Equatable {
    case apns(topic: String, sandbox: Bool)
    case fcm

    var json: JSON {
        switch self {
        case .apns(let topic, let sandbox): ["kind": "apns", "topic": topic, "sandbox": sandbox]
        case .fcm: ["kind": "fcm"]
        }
    }
}

extension ServerWork {
    /// The core's `work` event's servers.
    static func list(_ json: [JSON]) -> [ServerWork] {
        guard let data = try? JSONSerialization.data(withJSONObject: json) else { return [] }
        return (try? Pushed.decoder.decode([ServerWork].self, from: data)) ?? []
    }
}

extension AppStore {
    /// Has the auth server push the servers' alerts to this phone, sealed to this device's key.
    func registerPush(service: PushService, token: String, liveStartToken: String?, liveToken: String?) {
        var fields: JSON = ["service": service.json, "token": token]
        fields["live_start_token"] = liveStartToken
        fields["live_token"] = liveToken
        core.send("register_push", fields)
    }

    func unregisterPush() {
        core.send("unregister_push")
    }

    /// This device's key as an X25519 secret, in base64, for what opens pushes without the core.
    @MainActor
    func pushSecret() async -> String? {
        await withCheckedContinuation { continuation in
            core.send("push_secret") { result in
                continuation.resume(returning: try? result.get().optionalString("secret"))
            }
        }
    }
}
