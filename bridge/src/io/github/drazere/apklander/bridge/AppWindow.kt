// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.graphics.PixelFormat
import android.hardware.HardwareBuffer
import android.media.Image
import android.media.ImageReader
import android.os.Handler

/** One app on its own virtual display. Only used from the main thread. */
internal class AppWindow(
    private val id: Int,
    private val connection: Connection,
    private val system: AndroidSystem,
    private val handler: Handler,
    width: Int,
    height: Int,
    dpi: Int,
) {
    private val announced = HashSet<Long>()
    private val onHost = HashMap<Long, Image>()
    private var reader = newReader(width, height)
    private val display = system.createDisplay("apklander-$id", width, height, dpi, reader.surface)

    /** Set once Android has started the app. Until then, having no screens is normal. */
    var started = false

    @Volatile var isClosed = false
        private set

    /** Its pictures can't be sent, so it only waits to be closed. */
    private var hasFailed = false

    val displayId: Int = display.display.displayId
    val input = Input(system, displayId, handler)

    /** True once the app has closed its last screen. */
    val hasEnded: Boolean
        get() = started && system.tasks(displayId).isEmpty()

    fun resize(width: Int, height: Int, dpi: Int) {
        val old = reader
        reader = newReader(width, height)
        display.resize(width, height, dpi)
        display.surface = reader.surface
        // The daemon holds its own references to the old buffers, so it can keep showing the last one.
        old.close()
        onHost.clear()
        announced.clear()
    }

    fun released(buffer: Long) {
        onHost.remove(buffer)?.close()
        showLatest()
    }

    fun close() {
        isClosed = true
        display.release()
        reader.close()
        onHost.clear()
    }

    private fun newReader(width: Int, height: Int): ImageReader = ImageReader.newInstance(
        width, height, PixelFormat.RGBA_8888, BUFFERS,
        HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE or HardwareBuffer.USAGE_GPU_COLOR_OUTPUT,
    ).apply {
        setOnImageAvailableListener({ if (it === reader) showLatest() }, handler)
    }

    private fun showLatest() {
        // acquireLatestImage needs one buffer to spare. Newer frames wait until the daemon returns one.
        if (onHost.size > BUFFERS - 2 || hasFailed) return
        val image = reader.acquireLatestImage() ?: return
        image.fence.awaitForever()
        image.hardwareBuffer!!.use { buffer ->
            val bufferId = Native.bufferId(buffer)
            if (bufferId !in announced) {
                if (!connection.announce(id, buffer)) {
                    hasFailed = true
                    return image.close()
                }
                announced += bufferId
            }
            onHost[bufferId] = image
            connection.show(id, bufferId)
        }
    }

    private companion object {
        const val BUFFERS = 4
    }
}
