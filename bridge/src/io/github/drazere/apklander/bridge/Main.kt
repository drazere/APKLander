// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.Log
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlin.system.exitProcess

/** To Android's log, and to the terminal during development. */
internal fun log(message: String) {
    Log.i("apklander-bridge", message)
    println("apklander-bridge: $message")
}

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

    /** For slow work. One thread, so that everything happens in the order it was asked for. */
    private val worker = Executors.newSingleThreadExecutor()
    private val clipboard = Clipboard(system.clipboard(handler)) { text, isSecret -> connection?.copied(text, isSecret) }
    private val notifications = Notifications(
        system, handler, { id, isQuiet, content -> connection?.notification(id, isQuiet, content) }, { connection?.notificationGone(it) },
    )
    private val media = Media(
        system::mediaSessions, handler, system::label, { player, cover, picture -> connection?.player(player, cover, picture) },
        { connection?.playerGone(it) }, { if (it) stayAwake() else allowSleep() },
    )
    private val internet = system.internet(handler) { connection?.connected(it) }
    private val settings = Settings(system, { name, value -> handler.post { set(name, value) } }) { handler.post(listApps) }

    /** Minutes without an app until Android sleeps. It stays awake if this is null, so that messages arrive. */
    private var sleepAfter: Int? = null

    /** Since when nothing needs Android, or null while something does. In the time that [Handler] uses. */
    private var idleSince: Long? = null
    private var sleepsAt = 0L

    /** Installing can take minutes, and nothing else should wait for that. */
    private val installer = Executors.newSingleThreadExecutor()
    private val appFiles = AppFiles(system)
    private var filesInWork = 0

    /** Requests that haven't been answered. Android shouldn't sleep before that. */
    private var requestsInWork = 0

    init {
        system.onTaskRemoved { closeEndedWindowsSoon() }
        system.onAppsChanged(handler) {
            worker.execute { settings.updateFirewall()?.let { log("can't update the firewall: $it") } }
            handler.removeCallbacks(listApps)
            // Installing an app reports several changes in a row.
            handler.postDelayed(listApps, APPS_DELAY_MS)
        }
    }

    /** The settings that aren't Android's, but ours. */
    private fun set(name: String, value: String) {
        val on = value == "true"
        when (name) {
            "clipboard" -> clipboard.isShared = on
            "notifications" -> notifications.isOn = on
            "notification_sounds" -> notifications.hasSound = on
            "muted_apps" -> notifications.mutedApps = value.split(' ').toSet()
            "sleep_after" -> {
                sleepAfter = value.toIntOrNull()
                planSleep()
            }
        }
    }

    /** Runs on the connection's own thread until the daemon disconnects. */
    fun serve(fd: Int) {
        log("daemon connected")
        handler.post {
            connection = Connection(fd).also {
                it.hello()
                it.connected(internet.known)
            }
            media.tellAll()
            idleSince = null
            allowSleep()
            worker.execute {
                settings.useKeyboard()?.let { log("can't use APKLander's keyboard: $it") }
                system.becomeCompanion()
            }
            listApps.run()
        }
        val packet = ByteBuffer.allocateDirect(65536)
        val attached = IntArray(1)
        while (true) {
            packet.clear()
            val length = Native.receive(fd, packet, attached)
            val file = attached[0].takeIf { it >= 0 }?.let(ParcelFileDescriptor::adoptFd)
            if (length <= 0) break
            packet.limit(length)
            val message = ByteBuffer.allocate(length).order(ByteOrder.LITTLE_ENDIAN).put(packet)
            message.flip()
            handler.post {
                try {
                    handle(message, file)
                } catch (e: Exception) {
                    log("message failed: ${e.stackTraceToString()}")
                }
            }
        }
        log("daemon disconnected")
        handler.post {
            windows.keys.toList().forEach(::close)
            connection = null
            notifications.isOn = false
            // Another daemon will say it again. Without one, nothing needs Android.
            set("sleep_after", "1")
            Native.close(fd)
        }
    }

    /** Sends the whole list each time. The daemon works out what changed. */
    private val listApps = Runnable {
        val connection = connection ?: return@Runnable
        worker.execute { sendApps(connection) }
    }

    /** Slow, so not for the main thread. */
    private fun sendApps(connection: Connection) {
        val (apps, packages, google) = try {
            Triple(system.installedApps(), system.packages(settings.disabledApps()), system.google())
        } catch (e: Exception) {
            return log("can't list the apps: ${e.stackTraceToString()}")
        }
        handler.post {
            if (this.connection !== connection) return@post
            apps.forEach(connection::app)
            connection.packages(packages)
            connection.google(google)
            connection.appsListed()
        }
    }

    private fun handle(message: ByteBuffer, file: ParcelFileDescriptor?) {
        val connection = connection
        if (connection == null || message.getInt(0) !in TYPES_WITH_FILE) file?.close()
        if (connection == null) return
        val type = message.int
        if (type == 1) {
            val version = message.int
            if (version != PROTOCOL_VERSION) log("the daemon uses protocol version $version, expected $PROTOCOL_VERSION")
            return
        }
        val id = message.int
        when (type) {
            2 -> return open(connection, id, message)
            11 -> {
                val key = message.text(message.int)
                val value = message.text()
                return work(connection, id) { settings.set(key, value) }
            }
            12 -> {
                val action = message.int
                val packageName = message.text()
                return work(connection, id) { settings.act(action, packageName) }
            }
            13 -> {
                val install = message.int != 0
                file ?: return
                return install(connection, id) { tell ->
                    file.use {
                        appFiles.read(it, install, { app -> tell { described(id, app) } }) { tell { progress(id, it) } }
                    }
                }
            }
            14 -> {
                val extra = Extra.entries[message.int]
                val add = message.int != 0
                return install(connection, id) { tell ->
                    val error = if (add) appFiles.add(extra) { tell { progress(id, it) } } else appFiles.remove(extra)
                    // Otherwise the daemon would hear that it's done before it knows about the change.
                    if (error == null) sendApps(connection)
                    error
                }
            }
            19 -> {
                val (notification, button, window) = List(3) { message.int }
                val error = attempt { notifications.click(notification, button, message.text(), windows[window]?.displayId) }
                return connection.done(id, error)
            }
            20 -> return notifications.dismiss(id)
            21 -> {
                // It may have been asleep, and the app needs a moment before it plays.
                stayAwake()
                val position = message.long
                media.control(message.text(), Control.entries[id], position)
                return allowSleep()
            }
            15 -> return worker.execute {
                var number: String? = null
                val error = attempt {
                    number = system.googleId()
                    if (number == null) "Android hasn't got a number from Google yet. Try again in a few minutes" else null
                }
                handler.post { if (this.connection === connection) connection.done(id, error, number.orEmpty()) }
            }
        }
        if (type == 18) {
            if (id == 2) return clipboard.clear()
            val text = ParcelFileDescriptor.AutoCloseInputStream(file ?: return).use { it.readBytes() }
            return clipboard.set(String(text), isSecret = id == 1)
        }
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
                16 -> window.input.character(int)
                17 -> {
                    val isMouse = int != 0
                    val isDown = int != 0
                    if (isMouse) window.input.rightButton(isDown, float, float) else window.input.hold(isDown, float, float)
                }
                else -> log("unknown message type $type")
            }
        }
    }

    /** Does something slow and then answers the request with what went wrong, if anything. */
    private fun work(connection: Connection, request: Int, action: () -> String?) {
        requestsInWork++
        worker.execute {
            val error = attempt(action)
            handler.post {
                requestsInWork--
                if (this.connection === connection) connection.done(request, error)
            }
        }
    }

    private fun attempt(action: () -> String?): String? = try {
        action()
    } catch (e: Exception) {
        log("failed: ${e.stackTraceToString()}")
        "$e"
    }

    /** Like [work], for what can take minutes. The action gets a way to tell the daemon how it's going. */
    private fun install(connection: Connection, request: Int, action: (tell: (Connection.() -> Unit) -> Unit) -> String?) {
        filesInWork++
        stayAwake()
        val tell = { message: Connection.() -> Unit ->
            handler.post { if (this.connection === connection) connection.message() }
            Unit
        }
        installer.execute {
            val error = attempt { action(tell) }
            tell { done(request, error) }
            handler.post {
                filesInWork--
                allowSleep()
            }
        }
    }

    private fun ByteBuffer.text(length: Int = remaining()) = String(ByteArray(length).also { get(it) })

    private fun open(connection: Connection, id: Int, message: ByteBuffer) {
        val (width, height, dpi, notification, button) = List(5) { message.int }
        val packageName = message.text()
        val label = try {
            system.label(packageName)
        } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
            return connection.failed(id, "$packageName isn't installed")
        }
        // First, because Android could be frozen at any moment until then.
        stayAwake()
        val window = AppWindow(id, connection, system, handler, width, height, dpi)
        windows[id] = window
        connection.opened(id, window.displayId, label)
        val clickError = if (notification == 0) null else attempt { notifications.click(notification, button, "", window.displayId) }
        if (clickError != null) log("a click on a notification did nothing: $clickError")
        thread {
            // Not every notification still leads somewhere.
            val hasOpened = notification != 0 && clickError == null && system.waitForTask(window.displayId)
            if (window.isClosed) return@thread
            if (!hasOpened) system.waitForStorage()
            if (window.isClosed) return@thread
            val error = if (hasOpened) null else system.launch(packageName, window.displayId)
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
        allowSleep()
    }

    private fun stayAwake() {
        idleSince = null
        handler.removeCallbacks(sleep)
        system.keepScreenOn(true)
    }

    private fun allowSleep() {
        if (windows.isNotEmpty() || filesInWork > 0 || media.isPlaying || idleSince != null) return
        idleSince = SystemClock.uptimeMillis()
        planSleep()
    }

    private fun planSleep() {
        val idleSince = idleSince ?: return
        handler.removeCallbacks(sleep)
        system.keepScreenOn(true)
        val minutes = sleepAfter ?: return
        // Apps save things when they close, and the daemon may have more to do.
        sleepsAt = maxOf(idleSince + minutes * 60_000L, SystemClock.uptimeMillis() + MIN_AWAKE_MS)
        handler.postAtTime(sleep, sleepsAt)
    }

    private val sleep = Runnable {
        // If this is late, Android was frozen in between and has just been woken up for something.
        val isLate = SystemClock.uptimeMillis() > sleepsAt + LATE_MS
        if (isLate || requestsInWork > 0) planSleep() else system.sleep()
    }

    private companion object {
        val TYPES_WITH_FILE = setOf(13, 18)
        const val ENDED_DELAY_MS = 300L
        const val MIN_AWAKE_MS = 5000L
        const val LATE_MS = 1000L
        const val APPS_DELAY_MS = 500L
    }
}
