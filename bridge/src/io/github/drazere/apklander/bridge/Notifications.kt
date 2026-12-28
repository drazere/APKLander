// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Bundle
import android.os.Handler
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

/** RGBA, without padding. */
internal class Picture(val width: Int, val height: Int, val pixels: ByteArray) {
    override fun equals(other: Any?) = other is Picture && width == other.width && pixels.contentEquals(other.pixels)
    override fun hashCode() = pixels.contentHashCode()
}

/** What happens after a click. */
internal enum class Effect { NONE, OPENS_SCREEN, IN_BACKGROUND, TAKES_REPLY }

internal data class Button(val label: String, val effect: Effect)

internal enum class Kind { OTHER, MESSAGE, EMAIL, CALL }

internal enum class Urgency { LOW, NORMAL, CRITICAL }

internal data class DesktopNotification(
    val packageName: String, val appName: String, val title: String, val text: String, val kind: Kind,
    val urgency: Urgency, val click: Effect, val buttons: List<Button>, val picture: Picture?,
)

/**
 * Passes Android's notifications on to the desktop, and clicks back. Only used from the main thread. The desktop's side
 * knows each one by a number.
 */
internal class Notifications(
    private val system: AndroidSystem, private val handler: Handler,
    private val onShow: (id: Int, isQuiet: Boolean, DesktopNotification) -> Unit, private val onGone: (id: Int) -> Unit,
) {
    private class Shown(val id: Int, var source: StatusBarNotification, var content: DesktopNotification)

    /** By Android's name for each. */
    private val shown = HashMap<String, Shown>()
    private val changed = HashSet<String>()
    private var nextId = 1

    private val listener: NotificationListenerService = object : NotificationListenerService() {
        override fun onListenerConnected() = updateHints()
        override fun onNotificationPosted(source: StatusBarNotification) =
            if (source.packageName in mutedApps) cancelNotification(source.key) else changed(source)

        override fun onNotificationRemoved(source: StatusBarNotification) = changed(source)
    }

    /** Whether the desktop gets them. */
    var isOn = false
        set(on) {
            field = on
            updateHints()
            if (!on) shown.values.map { it.id }.also { forget() }.forEach(onGone)
        }

    /** Whether Android plays their sounds, because the desktop doesn't. */
    var hasSound = true
        set(on) {
            field = on
            updateHints()
        }

    /**
     * Theirs are dismissed right away, which also ends the sound. Android's own switch for this would close the app if
     * it's open.
     */
    var mutedApps = emptySet<String>()
        set(apps) {
            field = apps
            shown.filterValues { it.source.packageName in apps }.keys.forEach(listener::cancelNotification)
        }

    init {
        system.listen(listener)
    }

    private fun updateHints() {
        val silence = NotificationListenerService.HINT_HOST_DISABLE_NOTIFICATION_EFFECTS
        listener.requestListenerHints(if (isOn && hasSound) 0 else silence)
    }

    /** For a new daemon, which only hears about what comes from now on. */
    fun forget() {
        shown.clear()
        changed.clear()
    }

    private fun changed(source: StatusBarNotification) {
        if (!isOn) return
        changed += source.key
        // A group comes one by one, and some apps change theirs many times per second.
        if (!handler.hasCallbacks(update)) handler.postDelayed(update, DELAY_MS)
    }

    private val update = Runnable {
        val active = listener.activeNotifications.orEmpty().associateBy { it.key }
        // One that's already shown can become redundant when others of its group arrive.
        for (key in changed + shown.keys) {
            val old = shown[key]
            val source = active[key]?.takeIf { isForDesktop(it, active.values) }
            if (source == null) {
                shown.remove(key)?.let { onGone(it.id) }
                continue
            }
            val content = try {
                describe(source)
            } catch (e: Exception) {
                log("can't read a notification of ${source.packageName}: ${e.stackTraceToString()}")
                continue
            }
            val alertsOnce = source.notification.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0
            val isNews = old == null || key in changed && !alertsOnce
            if (old != null) {
                old.source = source
                if (!isNews && old.content == content) continue
                old.content = content
            }
            val id = old?.id ?: nextId++.also { shown[key] = Shown(it, source, content) }
            onShow(id, !isNews || content.urgency == Urgency.LOW, content)
        }
        changed.clear()
    }

    private fun isForDesktop(source: StatusBarNotification, all: Collection<StatusBarNotification>): Boolean {
        val notification = source.notification
        return when {
            source.packageName in ANDROID_ITSELF || source.packageName in mutedApps -> false
            importance(source) <= NotificationManager.IMPORTANCE_MIN -> false
            // Their app is doing something, like playing music, and only shows that it is.
            notification.flags and ONGOING != 0 && !isUrgent(notification) -> false
            notification.extras.containsKey(Notification.EXTRA_MEDIA_SESSION) -> false
            // It only sums up the others.
            notification.flags and Notification.FLAG_GROUP_SUMMARY != 0 ->
                all.none { it.groupKey == source.groupKey && it.key != source.key }
            else -> true
        }
    }

    private fun importance(source: StatusBarNotification): Int {
        val ranking = NotificationListenerService.Ranking()
        return if (listener.currentRanking.getRanking(source.key, ranking)) ranking.importance else NotificationManager.IMPORTANCE_DEFAULT
    }

    private fun isUrgent(notification: Notification) = notification.fullScreenIntent != null ||
        notification.category in setOf(Notification.CATEGORY_CALL, Notification.CATEGORY_ALARM)

    private fun describe(source: StatusBarNotification): DesktopNotification {
        val notification = source.notification
        val text = { key: String -> notification.extras.getCharSequence(key)?.toString()?.trim().orEmpty() }
        val appName = system.label(source.packageName)
        val title = text(Notification.EXTRA_TITLE_BIG).ifEmpty { text(Notification.EXTRA_TITLE) }
        return DesktopNotification(
            source.packageName, appName,
            // Desktops need a title.
            title.ifEmpty { appName },
            text(Notification.EXTRA_BIG_TEXT).ifEmpty { text(Notification.EXTRA_TEXT) }.ifEmpty { lines(notification) },
            when (notification.category) {
                Notification.CATEGORY_MESSAGE -> Kind.MESSAGE
                Notification.CATEGORY_EMAIL -> Kind.EMAIL
                Notification.CATEGORY_CALL -> Kind.CALL
                else -> Kind.OTHER
            },
            when {
                isUrgent(notification) -> Urgency.CRITICAL
                importance(source) <= NotificationManager.IMPORTANCE_LOW -> Urgency.LOW
                else -> Urgency.NORMAL
            },
            effect(notification.contentIntent),
            actions(notification).map { Button(it.title?.toString().orEmpty(), if (replyField(it) != null) Effect.TAKES_REPLY else effect(it.actionIntent)) },
            icon(notification)?.let { runCatching { system.picture(it, PICTURE_SIZE) }.getOrNull() },
        )
    }

    private fun lines(notification: Notification) =
        notification.extras.getCharSequenceArray(Notification.EXTRA_TEXT_LINES).orEmpty().joinToString("\n")

    private fun effect(intent: PendingIntent?) = when {
        intent == null -> Effect.NONE
        intent.isActivity -> Effect.OPENS_SCREEN
        else -> Effect.IN_BACKGROUND
    }

    private fun actions(notification: Notification) =
        notification.actions.orEmpty().filter { it.actionIntent != null && !it.isContextual }.take(MAX_BUTTONS)

    private fun replyField(action: Notification.Action): RemoteInput? = action.remoteInputs.orEmpty().find { it.allowFreeFormInput }

    /** Of the person who wrote, for example. */
    private fun icon(notification: Notification): Icon? = notification.getLargeIcon() ?: run {
        @Suppress("DEPRECATION") val messages = notification.extras.getParcelableArray(Notification.EXTRA_MESSAGES)
        Notification.MessagingStyle.Message.getMessagesFromBundleArray(messages).lastOrNull()?.senderPerson?.icon
    }

    /** The user has dismissed it on the desktop. */
    fun dismiss(id: Int) {
        val key = shown.entries.find { it.value.id == id }?.key ?: return
        shown.remove(key)
        listener.cancelNotification(key)
    }

    /**
     * Does what a click does on a phone. [button] counts from 1, and 0 is the notification itself. A screen opens on
     * the [display], if there is one. Returns what went wrong, or null.
     */
    fun click(id: Int, button: Int, reply: String, display: Int?): String? {
        val source = shown.values.find { it.id == id }?.source ?: return "the notification is gone"
        val action = if (button == 0) null else actions(source.notification).getOrNull(button - 1) ?: return "the button is gone"
        val intent = (if (action == null) source.notification.contentIntent else action.actionIntent) ?: return "it does nothing"
        val answer = action?.let(::replyField)?.takeIf { reply.isNotEmpty() }?.let { field ->
            Intent().also {
                RemoteInput.addResultsToIntent(action.remoteInputs, it, Bundle().apply { putCharSequence(field.resultKey, reply) })
                RemoteInput.setResultsSource(it, RemoteInput.SOURCE_FREE_FORM_INPUT)
            }
        }
        try {
            system.send(intent, answer, display)
        } catch (e: PendingIntent.CanceledException) {
            return "the app doesn't accept it anymore"
        }
        if (action == null && source.notification.flags and Notification.FLAG_AUTO_CANCEL != 0) listener.cancelNotification(source.key)
        return null
    }

    private companion object {
        const val DELAY_MS = 200L
        const val ONGOING = Notification.FLAG_ONGOING_EVENT or Notification.FLAG_FOREGROUND_SERVICE
        const val MAX_BUTTONS = 3
        const val PICTURE_SIZE = 96

        /** It talks about things like USB and the keyboard, which the desktop takes care of. */
        val ANDROID_ITSELF = setOf("android", "com.android.systemui")
    }
}
