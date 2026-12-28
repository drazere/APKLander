// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.annotation.SuppressLint
import android.app.ITaskStackListener
import android.app.TaskStackListener
import android.content.AttributionSource
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.PackageManager.ApplicationInfoFlags
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.os.PowerManager
import android.os.SystemClock
import android.view.Display
import android.view.InputEvent
import android.view.KeyEvent
import android.view.Surface

/**
 * Everything that needs Android's hidden interfaces, in one place. Written for Android 13, the version
 * Waydroid uses. The bridge runs as the "shell" user, which has the permissions these calls need.
 */
@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "SoonBlockedPrivateApi")
internal class AndroidSystem {
    private val int = Int::class.javaPrimitiveType!!
    private val context: Context = ShellContext(systemContext())

    private val displays = DisplayManager::class.java.getDeclaredConstructor(Context::class.java)
        .apply { isAccessible = true }
        .newInstance(context)

    private val inputManagerClass = Class.forName("android.hardware.input.InputManager")
    private val inputManager = inputManagerClass.getMethod("getInstance").invoke(null)
    private val injectInputEvent = inputManagerClass.getMethod("injectInputEvent", InputEvent::class.java, int)
    private val setDisplayId = InputEvent::class.java.getMethod("setDisplayId", int)

    private val taskManagerClass = Class.forName("android.app.IActivityTaskManager")
    private val taskManager = Class.forName("android.app.ActivityTaskManager").getMethod("getService").invoke(null)
    private val rootTasksOnDisplay = taskManagerClass.getMethod("getAllRootTaskInfosOnDisplay", int)
    private val setFocusedTask = taskManagerClass.getMethod("setFocusedTask", int)

    @Suppress("DEPRECATION") // The replacement needs a window, and we have none.
    private val screenOn = context.getSystemService(PowerManager::class.java)
        // Otherwise the wake lock names the package "android", which isn't ours.
        .also { PowerManager::class.java.getDeclaredField("mContext").apply { isAccessible = true }.set(it, context) }
        .newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK, "apklander:window")
        .apply { setReferenceCounted(false) }

    fun createDisplay(name: String, width: Int, height: Int, dpi: Int, surface: Surface): VirtualDisplay =
        displays.createVirtualDisplay(name, width, height, dpi, surface, DISPLAY_FLAGS)

    fun label(packageName: String): String = with(context.packageManager) {
        getApplicationInfo(packageName, ApplicationInfoFlags.of(0)).loadLabel(this).toString()
    }

    /** Starts the app's launcher screen on a display. Returns what went wrong, or null. */
    fun launch(packageName: String, display: Int): String? {
        val component = context.packageManager.getLaunchIntentForPackage(packageName)?.component
            ?: return "$packageName isn't installed or has no launcher screen"
        val process = ProcessBuilder(
            "cmd", "activity", "start-activity", "--display", "$display",
            "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER",
            "-f", NEW_TASK_FLAGS, "-n", component.flattenToString(),
        ).redirectErrorStream(true).start()
        val output = process.inputStream.bufferedReader().readText()
        return if (process.waitFor() != 0 || "Error" in output) output.trim() else null
    }

    fun inject(event: InputEvent, display: Int) {
        setDisplayId.invoke(event, display)
        injectInputEvent.invoke(inputManager, event, INJECT_ASYNC)
    }

    /** The tasks on a display, topmost first. */
    fun tasks(display: Int): List<Int> =
        (rootTasksOnDisplay.invoke(taskManager, display) as List<*>).map { it!!.javaClass.getField("taskId").getInt(it) }

    /** Android sends keys to one display at a time. This makes it the given one. */
    fun focus(display: Int) {
        tasks(display).firstOrNull()?.let { setFocusedTask.invoke(taskManager, it) }
    }

    /** Calls back on another thread. There is also a general "changed" event, but Waydroid's Android never sends it. */
    fun onTaskRemoved(callback: () -> Unit) {
        val listener = object : TaskStackListener() {
            override fun onTaskRemoved(taskId: Int) = callback()
        }
        taskManagerClass.getMethod("registerTaskStackListener", ITaskStackListener::class.java)
            .invoke(taskManager, listener)
    }

    /** Waydroid freezes Android when its screen turns off, so it has to stay on while apps are open. */
    fun keepScreenOn(on: Boolean) {
        if (!on) return screenOn.release()
        screenOn.acquire()
        // The wake lock doesn't turn the screen on if it was already off or about to be.
        val now = SystemClock.uptimeMillis()
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            inject(KeyEvent(now, now, action, KeyEvent.KEYCODE_WAKEUP, 0), Display.DEFAULT_DISPLAY)
        }
    }

    /** Android checks that the package we claim to be belongs to our user. */
    private class ShellContext(base: Context) : ContextWrapper(base) {
        override fun getPackageName() = SHELL_PACKAGE
        override fun getOpPackageName() = SHELL_PACKAGE
        override fun getApplicationContext() = this
        override fun getAttributionSource() =
            AttributionSource.Builder(SHELL_UID).setPackageName(SHELL_PACKAGE).build()
    }

    private fun systemContext(): Context {
        val activityThread = Class.forName("android.app.ActivityThread")
        val thread = activityThread.getDeclaredConstructor().apply { isAccessible = true }.newInstance()
        activityThread.getDeclaredField("sCurrentActivityThread").apply { isAccessible = true }.set(null, thread)
        activityThread.getDeclaredField("mSystemThread").apply { isAccessible = true }.setBoolean(thread, true)
        return activityThread.getDeclaredMethod("getSystemContext").invoke(thread) as Context
    }

    private companion object {
        const val SHELL_PACKAGE = "com.android.shell"
        const val SHELL_UID = 2000
        const val INJECT_ASYNC = 0
        const val NEW_TASK_FLAGS = "0x18000000" // NEW_TASK | MULTIPLE_TASK

        // The last five are hidden constants of DisplayManager.
        const val DISPLAY_FLAGS = DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC or
            DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY or
            (1 shl 6) or // SUPPORTS_TOUCH
            (1 shl 8) or // DESTROY_CONTENT_ON_REMOVAL
            (1 shl 10) or // TRUSTED
            (1 shl 11) or // OWN_DISPLAY_GROUP
            (1 shl 12) // ALWAYS_UNLOCKED
    }
}
