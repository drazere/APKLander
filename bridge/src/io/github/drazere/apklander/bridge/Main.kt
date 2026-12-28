// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.os.Handler
import android.os.Looper
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlin.system.exitProcess

internal fun log(message: String) = println("apklander-bridge: $message")

/** Usage: Main LIBRARY SOCKET UID, where UID is the Linux user allowed to connect. */
fun main(args: Array<String>) {
    val (library, socket, uid) = args
    System.load(library)
    @Suppress("DEPRECATION") Looper.prepareMainLooper()
    val bridge = Bridge(AndroidSystem(), Handler(Looper.getMainLooper()))

    val server = Native.listen(socket)
    if (server < 0) {
        log("can't listen on $socket: errno ${-server}")
        exitProcess(1)
    }
    log("ready, protocol version $PROTOCOL_VERSION")
    thread {
        while (true) {
            val client = Native.accept(server, uid.toInt())
            if (client >= 0) bridge.serve(client) else log("accept failed: errno ${-client}")
        }
    }
    Looper.loop()
}

/** Handles messages from the daemon. All state belongs to the main thread. */
internal class Bridge(private val system: AndroidSystem, private val handler: Handler) {
    private val windows = HashMap<Int, AppWindow>()
    private var connection: Connection? = null

    /** One thread, so that lists are sent in the order they were made. */
    private val appLister = Executors.newSingleThreadExecutor()

    init {
        system.onTaskRemoved { closeEndedWindowsSoon() }
        system.onAppsChanged(handler) {
            handler.removeCallbacks(listApps)
            // Installing an app reports several changes in a row.
            handler.postDelayed(listApps, APPS_DELAY_MS)
        }
    }

    /** Runs on the connection's own thread until the daemon disconnects. */
    fun serve(fd: Int) {
        log("daemon connected")
        handler.post {
            connection = Connection(fd).also { it.hello() }
            listApps.run()
        }
        val packet = ByteBuffer.allocateDirect(4096)
        while (true) {
            packet.clear()
            val length = Native.receive(fd, packet)
            if (length <= 0) break
            packet.limit(length)
            val message = ByteBuffer.allocate(length).order(ByteOrder.LITTLE_ENDIAN).put(packet)
            message.flip()
            handler.post {
                try {
                    handle(message)
                } catch (e: Exception) {
                    log("message failed: ${e.stackTraceToString()}")
                }
            }
        }
        log("daemon disconnected")
        handler.post {
            windows.keys.toList().forEach(::close)
            connection = null
            Native.close(fd)
        }
    }

    /** Sends the whole list each time. The daemon works out what changed. */
    private val listApps = Runnable {
        val connection = connection ?: return@Runnable
        appLister.execute {
            val apps = try {
                system.installedApps()
            } catch (e: Exception) {
                return@execute log("can't list the apps: ${e.stackTraceToString()}")
            }
            handler.post {
                if (this.connection !== connection) return@post
                apps.forEach(connection::app)
                connection.appsListed()
            }
        }
    }

    private fun handle(message: ByteBuffer) {
        val connection = connection ?: return
        val type = message.int
        if (type == 1) {
            val version = message.int
            if (version != PROTOCOL_VERSION) log("the daemon uses protocol version $version, expected $PROTOCOL_VERSION")
            return
        }
        val id = message.int
        if (type == 2) return open(connection, id, message)
        val window = windows[id] ?: return // Closed while the message was on its way.
        with(message) {
            when (type) {
                3 -> window.resize(int, int, int)
                4 -> close(id)
                5 -> window.released(long)
                6 -> window.input.touch(int, int, float, float)
                7 -> window.input.hover(int == 0, float, float)
                8 -> window.input.scroll(float, float, float, float)
                9 -> window.input.key(int, int, int)
                10 -> system.focus(window.displayId)
                else -> log("unknown message type $type")
            }
        }
    }

    private fun open(connection: Connection, id: Int, message: ByteBuffer) {
        val (width, height, dpi) = List(3) { message.int }
        val packageName = String(message.array(), message.position(), message.remaining())
        val label = try {
            system.label(packageName)
        } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
            return connection.failed(id, "$packageName isn't installed")
        }
        // First, because Android could be frozen at any moment until then.
        system.keepScreenOn(true)
        val window = AppWindow(id, connection, system, handler, width, height, dpi)
        windows[id] = window
        connection.opened(id, window.displayId, label)
        thread {
            val error = system.launch(packageName, window.displayId)
            handler.post {
                if (windows[id] !== window) return@post
                if (error == null) {
                    window.started = true
                    closeEndedWindowsSoon() // In case it crashed right away.
                } else {
                    close(id)
                    connection.failed(id, error)
                }
            }
        }
    }

    private fun closeEndedWindowsSoon() {
        handler.removeCallbacks(closeEndedWindows)
        // Apps can be without a screen for a moment while switching from one to another.
        handler.postDelayed(closeEndedWindows, ENDED_DELAY_MS)
    }

    private val closeEndedWindows = Runnable {
        windows.filterValues { it.hasEnded }.keys.toList().forEach {
            close(it)
            connection?.closed(it)
        }
    }

    private fun close(id: Int) {
        windows.remove(id)?.close()
        if (windows.isEmpty()) system.keepScreenOn(false)
    }

    private companion object {
        const val ENDED_DELAY_MS = 300L
        const val APPS_DELAY_MS = 500L
    }
}
