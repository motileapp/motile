import MotileShared
import UserNotifications

/// Shows a push as `PushedNotification` opens it.
final class NotificationService: UNNotificationServiceExtension {
    override func didReceive(_ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void) {
        PushedNotification.content(of: request.content, done: contentHandler)
    }
}
