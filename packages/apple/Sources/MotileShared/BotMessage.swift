import Intents
import UserNotifications

/// A bot's alert as a message the bot sent in its chat, which the system shows with the bot's face
/// as the sender's picture and the app's icon beside it. It takes the communication notifications
/// entitlement, which a provisioning profile grants.
public enum BotMessage {
    /// The alert's content as a message from its bot, or nil when it isn't a bot's alert or the app
    /// isn't allowed to show messages. `picture` is the bot's face as a PNG.
    public static func content(_ content: UNNotificationContent, of alert: PushedAlert, picture: Data?) async -> UNNotificationContent? {
        guard let botId = alert.botId else { return nil }
        let image = picture.map { INImage(imageData: $0) }
        let bot = INPerson(
            personHandle: INPersonHandle(value: "\(alert.serverId)/\(botId)", type: .unknown), nameComponents: nil,
            displayName: alert.threadTitle, image: image, contactIdentifier: nil, customIdentifier: botId
        )
        let message = INSendMessageIntent(
            recipients: nil, outgoingMessageType: .outgoingMessageText, content: alert.body, speakableGroupName: nil,
            conversationIdentifier: alert.threadId, serviceName: nil, sender: bot, attachments: nil
        )
        #if os(iOS)
        // A Mac takes the picture from the sender alone.
        message.setImage(image, forParameterNamed: \.sender)
        #endif
        // The system shows a message as one only once its interaction was donated.
        let interaction = INInteraction(intent: message, response: nil)
        interaction.direction = .incoming
        try? await interaction.donate()
        return try? content.updating(from: message)
    }
}
