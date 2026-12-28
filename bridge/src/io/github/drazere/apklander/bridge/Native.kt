// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.hardware.HardwareBuffer
import java.nio.ByteBuffer

/** Implemented in native/bridge.cpp. Failures are returned as negative errno values. */
internal object Native {
    @JvmStatic external fun listen(path: String): Int

    /** Waits for a client that runs as [uid]. Anyone else is disconnected. */
    @JvmStatic external fun accept(server: Int, uid: Int): Int

    /**
     * Reads one packet into [buffer], which must be direct. Returns its length, or 0 at the end. If a file came with
     * it, [file] then holds its descriptor, which has to be closed. Otherwise it holds -1.
     */
    @JvmStatic external fun receive(fd: Int, buffer: ByteBuffer, file: IntArray): Int

    @JvmStatic external fun send(fd: Int, buffer: ByteBuffer, length: Int): Int

    /** Like [send], with a file attached that holds [contents]. */
    @JvmStatic external fun sendWithFile(fd: Int, buffer: ByteBuffer, length: Int, contents: ByteArray): Int

    /** Stays the same for as long as the buffer exists. */
    @JvmStatic external fun bufferId(buffer: HardwareBuffer): Long

    /** Sends the "New buffer" message. */
    @JvmStatic external fun announceBuffer(fd: Int, window: Int, buffer: HardwareBuffer): Int

    @JvmStatic external fun close(fd: Int)
}
