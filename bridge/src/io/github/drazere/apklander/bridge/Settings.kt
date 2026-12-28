// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import java.io.File
import java.util.TimeZone

/** Changes Android's settings. Slow, so not for the main thread. Every function returns what went wrong, or null. */
internal class Settings(private val system: AndroidSystem, private val onBadgeChanged: () -> Unit) {
    /** Package names, or "*" for all apps. */
    private var offlineApps = emptyList<String>()

    fun set(key: String, value: String): String? = when (key) {
        "dark_mode" -> run("cmd", "uimode", "night", if (value == "true") "yes" else "no")
        "text_size" -> run("settings", "put", "system", "font_scale", value)
        "timezone" ->
            // Android accepts anything, but uses GMT for names it doesn't know.
            if (value in TimeZone.getAvailableIDs()) run("cmd", "alarm", "set-timezone", value)
            else "Android doesn't know the time zone $value"
        "microphone", "camera" ->
            run("cmd", "sensor_privacy", if (value == "true") "disable" else "enable", "0", key)
        "location" -> run("cmd", "location", "set-location-enabled", value)
        "icon_badge" -> {
            val wanted = value == "true"
            if (system.iconBadge != wanted) {
                system.iconBadge = wanted
                onBadgeChanged()
            }
            null
        }
        "cores" -> setCores(value.toInt())
        "offline_apps" -> {
            offlineApps = value.split(' ').filter { it.isNotEmpty() }
            updateFirewall()
        }
        else -> "unknown setting $key"
    }

    /**
     * Limits how many CPU cores ARM apps are told about. 0 means all of them. The ARM translator shows them these
     * files, which exist if it's installed. Apps that are already open keep the old number.
     */
    private fun setCores(count: Int): String? {
        for (name in listOf("cpuinfo.arm.txt", "cpuinfo.arm64.txt")) {
            val all = File("/system/etc/apklander", name)
            if (!all.exists()) continue
            val cores = all.readText().trim().split("\n\n")
            val shown = if (count == 0) cores else cores.take(count)
            val file = File("/data/local/tmp/apklander", name)
            val new = File("$file.new")
            new.writeText(shown.joinToString("\n\n", postfix = "\n\n"))
            new.setReadable(true, false)
            if (!new.renameTo(file)) return "can't replace $file"
        }
        return null
    }

    /** Has to be called again after an app was installed, because rules are about user IDs. */
    fun updateFirewall(): String? = try {
        system.setOffline(offlineApps)
        null
    } catch (e: Exception) {
        "$e"
    }

    fun act(action: Int, packageName: String): String? = when (action) {
        0 -> run("cmd", "activity", "force-stop", packageName)
        1 -> run("cmd", "package", "clear", packageName)
        2 -> run("cmd", "package", "uninstall", packageName)
        else -> "unknown action $action"
    }
}

/** Runs one of Android's own commands. Returns its output if it failed, or null. */
internal fun run(vararg command: String): String? {
    val process = ProcessBuilder(*command).redirectErrorStream(true).start()
    process.outputStream.close()
    val output = process.inputStream.bufferedReader().readText().trim()
    // Some of them say that they failed, but exit as if they hadn't.
    val failed = process.waitFor() != 0 || Regex("^(Error|Fail)", RegexOption.MULTILINE) in output
    return if (failed) output.ifEmpty { "${command.joinToString(" ")} failed" } else null
}
