// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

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
        "offline_apps" -> {
            offlineApps = value.split(' ').filter { it.isNotEmpty() }
            updateFirewall()
        }
        else -> "unknown setting $key"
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
