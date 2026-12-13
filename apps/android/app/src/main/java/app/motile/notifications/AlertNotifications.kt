package app.motile.notifications

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import androidx.core.net.toUri
import app.motile.MainActivity
import app.motile.R
import app.motile.core.AlertKind
import app.motile.core.PushedAlert
import app.motile.core.PushedFace
import app.motile.core.ThreadLink

/** What a notification of an alert says, and the channel it goes on. A bot's shows as a message from `bot`. */
data class AlertNotice(
    val link: ThreadLink,
    val title: String,
    val subtitle: String?,
    val body: String,
    val channel: String,
    val bot: Sender? = null,
    val at: Long = System.currentTimeMillis(),
) {
    /** The bot that sends it: its id on its server, its name and its face. */
    data class Sender(val id: String, val name: String, val face: PushedFace?)

    companion object {
        fun of(alert: PushedAlert) = AlertNotice(
            ThreadLink(alert.serverID, alert.threadID), alert.threadTitle, alert.project.ifEmpty { null }, alert.body, channelOf(alert.kind),
            alert.botID?.let { Sender(it, alert.threadTitle, alert.face) },
            if (alert.at > 0) (alert.at * 1000).toLong() else System.currentTimeMillis(),
        )

        /** What shows of an alert that couldn't be opened. */
        fun placeholder(threadID: String, kind: AlertKind) =
            AlertNotice(ThreadLink("", threadID), "Motile", null, kind.placeholder, channelOf(kind))

        fun channelOf(kind: AlertKind): String = if (kind.waitsForUser) AlertNotifications.NEEDS_YOU else AlertNotifications.UPDATES
    }
}

/**
 * The system's notifications of the servers' alerts: one per thread, a newer one in the older's place.
 * Every alert pops up, as a banner does on an iPhone; without sound it comes on a silent channel of its
 * own, as a notification silenced by itself wouldn't pop up. A channel's importance and sound are the
 * user's once it exists, so the channels that popped up too little before are new ones.
 */
object AlertNotifications {
    const val NEEDS_YOU = "alerts.needs_you"
    const val UPDATES = "alerts.updates"
    const val ONGOING = "ongoing"
    private const val SILENT = ".silent"
    private val OLD_CHANNELS = listOf("needs_you", "agent_updates")
    private const val ALERT_ID = 1

    /** Whether the system lets the client notify. */
    fun allowed(context: Context): Boolean {
        val asked = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        return asked && NotificationManagerCompat.from(context).areNotificationsEnabled()
    }

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        OLD_CHANNELS.forEach(manager::deleteNotificationChannel)
        manager.createNotificationChannels(
            listOf(
                alertChannel(NEEDS_YOU, "Needs you", sound = true),
                alertChannel(UPDATES, "Agent updates", sound = true),
                alertChannel(NEEDS_YOU + SILENT, "Needs you, silent", sound = false),
                alertChannel(UPDATES + SILENT, "Agent updates, silent", sound = false),
                NotificationChannel(ONGOING, "Ongoing activity", NotificationManager.IMPORTANCE_LOW),
            ),
        )
    }

    private fun alertChannel(id: String, name: String, sound: Boolean) =
        NotificationChannel(id, name, NotificationManager.IMPORTANCE_HIGH).apply {
            if (!sound) {
                setSound(null, null)
                enableVibration(false)
            }
        }

    @SuppressLint("MissingPermission")
    fun post(context: Context, notice: AlertNotice, sound: Boolean) {
        if (!allowed(context)) return
        createChannels(context)
        val channel = if (sound) notice.channel else notice.channel + SILENT
        val builder = NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(notice.title)
            .setSubText(notice.subtitle)
            .setContentText(notice.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.body))
            .setCategory(if (notice.channel == NEEDS_YOU) NotificationCompat.CATEGORY_REMINDER else NotificationCompat.CATEGORY_STATUS)
            .setContentIntent(opening(context, notice.link))
            .setAutoCancel(true)
        notice.bot?.let { asMessage(context, builder, notice, it) }
        NotificationManagerCompat.from(context).notify(notice.link.threadID, ALERT_ID, builder.build())
    }

    /**
     * Shows a bot's alert as a message the bot sent, with its face as the sender's picture. Its chat's
     * shortcut has the system list it among the conversations, with the app's icon on the face.
     */
    private fun asMessage(context: Context, builder: NotificationCompat.Builder, notice: AlertNotice, bot: AlertNotice.Sender) {
        val picture = bot.face?.let { BotPicture.bitmap(it) }
        val sender = Person.Builder()
            .setName(bot.name)
            .setKey("${notice.link.serverID}/${bot.id}")
            .setIcon(picture?.let(IconCompat::createWithBitmap))
            .setBot(true)
            .build()
        val shortcut = ShortcutInfoCompat.Builder(context, "bot/${notice.link.serverID}/${bot.id}")
            .setShortLabel(bot.name)
            .setLongLived(true)
            .setPerson(sender)
            .setIcon(bot.face?.let { BotPicture.bitmap(it, side = 432, faceShare = BotPicture.ADAPTIVE_FACE_SHARE) }?.let(IconCompat::createWithAdaptiveBitmap))
            .setIntent(Intent(Intent.ACTION_VIEW, notice.link.url.toUri(), context, MainActivity::class.java))
            .build()
        runCatching { ShortcutManagerCompat.pushDynamicShortcut(context, shortcut) }
        val you = Person.Builder().setName("You").build()
        builder
            .setStyle(NotificationCompat.MessagingStyle(you).addMessage(notice.body, notice.at, sender))
            .setShortcutInfo(shortcut)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
    }

    /** Takes away the notification of the thread, which has been opened. */
    fun cancel(context: Context, threadID: String) {
        NotificationManagerCompat.from(context).cancel(threadID, ALERT_ID)
    }

    /** Takes away every alert's notification: in front, what came while the client was away has been seen. */
    fun cancelAll(context: Context) {
        val manager = NotificationManagerCompat.from(context)
        for (shown in manager.activeNotifications) {
            if (shown.id == ALERT_ID) manager.cancel(shown.tag, ALERT_ID)
        }
    }

    /** Opens the thread in the client. */
    fun opening(context: Context, link: ThreadLink): PendingIntent {
        val intent = Intent(Intent.ACTION_VIEW, link.url.toUri(), context, MainActivity::class.java)
        return PendingIntent.getActivity(context, link.threadID.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    /** The system's settings of the client's notifications, where the user allows them. */
    fun openSystemSettings(context: Context) {
        val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
    }
}
