// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.TimeZone

/** Changes Android's settings. Slow, so not for the main thread. Every function returns what went wrong, or null. */
internal class Settings(
    private val system: AndroidSystem, private val onOther: (name: String, value: String) -> Unit, private val onBadgeChanged: () -> Unit,
) {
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
        "clipboard", "notifications", "notification_sounds", "muted_apps", "sleep_after" -> {
            onOther(key, value)
            null
        }
        "disabled_apps" -> disable(value.split(' ').filter { it.isNotEmpty() }.toSet())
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

    /** The apps that are off because of our setting. */
    fun disabledApps(): Set<String> = File(DISABLED_APPS).let { if (it.exists()) it.readLines().toSet() else emptySet() }

    /**
     * Turns these apps off, and those on again that were turned off before. A file remembers them, so that this leaves
     * alone what was turned off in Android's own settings.
     */
    private fun disable(packages: Set<String>): String? {
        val file = File(DISABLED_APPS)
        val before = disabledApps()
        if (before.isEmpty() && packages.isEmpty()) return null
        val remember = { names: Set<String> ->
            val new = File("$file.new")
            new.writeText(names.joinToString("\n"))
            if (!new.renameTo(file)) throw IOException("can't replace $file")
        }
        remember(before + packages)
        val change = { name: String, isOn: Boolean -> runCatching { system.setEnabled(name, isOn) }.exceptionOrNull()?.let { name to it } }
        val problems = (before - packages).mapNotNull { change(it, true) } + packages.mapNotNull { change(it, false) }
        // Otherwise Android does that some seconds later, and forgets it if it stops before.
        system.savePackageStates()
        remember(packages + problems.map { it.first })
        return problems.takeIf { it.isNotEmpty() }?.joinToString { (name, error) -> "$name: $error" }
    }

    /** Has to be called again after an app was installed, because rules are about user IDs. */
    fun updateFirewall(): String? = try {
        system.setOffline(offlineApps)
        null
    } catch (e: Exception) {
        "$e"
    }

    /** Only the first time, so that people can choose another one in Android's settings. */
    fun useKeyboard(): String? {
        if (KEYBOARD in Command("ime", "list", "-s").finish().output.lines()) return null
        return run("ime", "enable", KEYBOARD) ?: run("ime", "set", KEYBOARD)
    }

    fun act(action: Int, packageName: String): String? = when (action) {
        0 -> run("cmd", "activity", "force-stop", packageName)
        1 -> run("cmd", "package", "clear", packageName)
        2 -> run("cmd", "package", "uninstall", packageName)
        else -> "unknown action $action"
    }

    private companion object {
        const val DISABLED_APPS = "/data/local/tmp/apklander/disabled-apps"
        const val KEYBOARD = "io.github.drazere.apklander.keyboard/.Keyboard"
    }
}

/** One of Android's own commands, which is running already. */
internal class Command(vararg command: String) {
    class Result(val output: String, val failed: Boolean)

    private val process = ProcessBuilder(*command).redirectErrorStream(true).start()
    val input: OutputStream = process.outputStream

    fun finish(): Result {
        // Fails if the command has already ended without reading all of it.
        runCatching { input.close() }
        val output = process.inputStream.bufferedReader().readText().trim()
        // Some of them say that they failed, but exit as if they hadn't.
        return Result(output, process.waitFor() != 0 || Regex("^(Error|Fail)", RegexOption.MULTILINE) in output)
    }
}

/** Runs one of Android's own commands. Returns its output if it failed, or null. */
internal fun run(vararg command: String): String? {
    val result = Command(*command).finish()
    return if (result.failed) result.output.ifEmpty { "${command.joinToString(" ")} failed" } else null
}
