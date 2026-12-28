// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.hardware.HardwareBuffer
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val PROTOCOL_VERSION = 1

/** Sends messages to the daemon. See docs/protocol.md. Only used from the main thread. */
internal class Connection(private val fd: Int) {
    private val buffer = ByteBuffer.allocateDirect(4096).order(ByteOrder.LITTLE_ENDIAN)

    fun hello() = send(1) { putInt(PROTOCOL_VERSION) }

    fun opened(window: Int, display: Int, label: String) = send(2) { putInt(window).putInt(display).putText(label) }

    fun announce(window: Int, buffer: HardwareBuffer): Boolean = report(Native.announceBuffer(fd, window, buffer))

    fun show(window: Int, buffer: Long) = send(4) { putInt(window).putLong(buffer) }

    fun closed(window: Int) = send(5) { putInt(window) }

    fun failed(window: Int, message: String) = send(6) { putInt(window).putText(message) }

    private fun send(type: Int, fields: ByteBuffer.() -> Unit) {
        buffer.clear()
        buffer.putInt(type).fields()
        report(Native.send(fd, buffer, buffer.position()))
    }

    private fun ByteBuffer.putText(text: String) {
        val bytes = text.toByteArray()
        put(bytes, 0, minOf(bytes.size, remaining()))
    }

    // The reading thread notices a disconnect, so failures only need to be logged.
    private fun report(result: Int): Boolean {
        if (result < 0) log("send failed: errno ${-result}")
        return result >= 0
    }
}
