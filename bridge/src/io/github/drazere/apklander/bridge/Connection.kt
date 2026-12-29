// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.hardware.HardwareBuffer
import android.system.OsConstants
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val PROTOCOL_VERSION = 14

/** Sends messages to the daemon. See docs/protocol.md. Only used from the main thread. */
internal class Connection(private val fd: Int) {
    private val buffer = ByteBuffer.allocateDirect(4096).order(ByteOrder.LITTLE_ENDIAN)

    fun hello() = send(1) { putInt(PROTOCOL_VERSION) }

    fun opened(window: Int, display: Int, label: String) = send(2) { putInt(window).putInt(display).putText(label) }

    /** Returns false if that failed. */
    fun announce(window: Int, buffer: HardwareBuffer): Boolean {
        val result = Native.announceBuffer(fd, window, buffer)
        // Then every other buffer has the same problem.
        if (result == -OsConstants.EOPNOTSUPP) failed(window, NO_GPU) else report(result)
        return result >= 0
    }

    fun show(window: Int, buffer: Long) = send(4) { putInt(window).putLong(buffer) }

    fun closed(window: Int) = send(5) { putInt(window) }

    fun failed(window: Int, message: String) = send(6) { putInt(window).putText(message) }

    fun app(app: InstalledApp) = send(7, app.icon) {
        putInt(if (app.isSystem) 1 else 0)
        for (text in listOf(app.packageName, app.abi)) {
            val bytes = text.toByteArray()
            putInt(bytes.size).put(bytes)
        }
        putText(app.label)
    }

    fun appsListed() = send(8) {}

    fun done(request: Int, error: String?, answer: String = "") = send(9) {
        putInt(request).putInt(if (error == null) 1 else 0).putText(error ?: answer)
    }

    fun described(request: Int, file: AppFile) = send(10, file.icon) {
        putInt(request).putInt(if (file.isArm) 1 else 0).putInt(file.installed.ordinal)
        for (text in listOf(file.packageName, file.version)) {
            putShortText(text)
        }
        putText(file.label)
    }

    fun progress(request: Int, percent: Int) = send(11) { putInt(request).putInt(percent) }

    fun google(google: Google) = send(12) { putInt(google.ordinal) }

    /** Null if the clipboard was cleared. */
    fun copied(text: String?, isSecret: Boolean) = send(13, text?.toByteArray()) {
        putInt(if (text == null) 2 else if (isSecret) 1 else 0)
    }

    /** [isQuiet] is for changes that nobody has to look at right away. */
    fun notification(id: Int, isQuiet: Boolean, content: DesktopNotification) = send(14, content.picture?.pixels) {
        putInt(id).putInt(if (isQuiet) 1 else 0).putInt(content.kind.ordinal).putInt(content.urgency.ordinal)
        putInt(content.click.ordinal).putInt(content.picture?.width ?: 0).putInt(content.picture?.height ?: 0)
        putInt(content.buttons.size)
        for (button in content.buttons) {
            putInt(button.effect.ordinal)
            putShortText(button.label)
        }
        for (text in listOf(content.packageName, content.appName, content.title)) putShortText(text)
        putText(content.text)
    }

    fun notificationGone(id: Int) = send(15) { putInt(id) }

    fun connected(connected: Connected) = send(16) { putInt(connected.ordinal) }

    fun player(player: Player, cover: Cover, picture: ByteArray?) = send(17, picture) {
        val abilities = listOf(player.hasNext, player.hasPrevious, player.canSeek)
        putInt(if (player.isPlaying) 1 else 0).putInt(abilities.withIndex().sumOf { (bit, can) -> if (can) 1 shl bit else 0 })
        putInt(cover.ordinal).putLong(player.position).putLong(player.length).putFloat(player.speed)
        for (text in listOf(player.packageName, player.appName, player.title, player.artist)) putShortText(text)
        putText(player.album)
    }

    fun playerGone(packageName: String) = send(18) { putText(packageName) }

    fun packages(packages: List<InstalledPackage>) {
        val lines = packages.joinToString("") {
            val flags = (if (it.isSystem) 1 else 0) or (if (it.hasScreen) 2 else 0)
            "${it.uid}\t$flags\t${it.packageName}\t${it.label.replace('\n', ' ')}\n"
        }
        send(19, lines.toByteArray()) {}
    }

    private fun send(type: Int, file: ByteArray? = null, fields: ByteBuffer.() -> Unit) {
        buffer.clear()
        buffer.putInt(type).fields()
        val length = buffer.position()
        report(if (file == null) Native.send(fd, buffer, length) else Native.sendWithFile(fd, buffer, length, file))
    }

    private fun ByteBuffer.putShortText(text: String) {
        val bytes = text.toByteArray().let { it.copyOf(minOf(it.size, MAX_TEXT)) }
        putInt(bytes.size).put(bytes)
    }

    private fun ByteBuffer.putText(text: String) {
        val bytes = text.toByteArray()
        put(bytes, 0, minOf(bytes.size, remaining()))
    }

    // The reading thread notices a disconnect, so failures only need to be logged.
    private fun report(result: Int) {
        if (result < 0) log("send failed: errno ${-result}")
    }

    private companion object {
        const val MAX_TEXT = 255
        const val NO_GPU = "Android can't use this computer's GPU, and APKLander can't show apps without it yet"
    }
}
