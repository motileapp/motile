#if os(iOS)
import UserNotifications
import WidgetKit

/// What a phone shows of a push the auth server delivered, which the notification extension opens.
public enum PushedNotification {
    /// The alert a server sealed to this phone, opened, in place of the auth server's placeholder.
    /// What it can't open stays the placeholder. A bot's alert shows as a message from the bot,
    /// with its face as the sender's picture.
    public static func content(of delivered: UNNotificationContent, done: @escaping (UNNotificationContent) -> Void) {
        guard let content = delivered.mutableCopy() as? UNMutableNotificationContent,
              let sealed = content.userInfo["sealed"] as? String,
              case .alert(let alert) = PushOpener.open(sealed: sealed) else { return done(delivered) }
        content.title = alert.threadTitle
        content.subtitle = alert.project
        content.body = alert.body
        content.threadIdentifier = alert.threadId
        content.userInfo["server"] = alert.serverId
        content.userInfo["thread"] = alert.threadId
        content.badge = NSNumber(value: SharedState.badgeAfterAlert(threadId: alert.threadId))
        guard alert.botId != nil else { return done(content) }
        if SharedState.botHeard(alert) { WidgetCenter.shared.reloadTimelines(ofKind: WidgetKind.bot) }
        let picture = alert.face.flatMap { face in
            SharedState.botFace(face.shape).flatMap { BotPicture.png($0, color: face.color) }
        }
        let opened: UNNotificationContent = content
        Task {
            done(await BotMessage.content(opened, of: alert, picture: picture) ?? opened)
        }
    }
}
#endif
