// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.annotation.SuppressLint
import android.app.ActivityOptions
import android.app.Application
import android.app.ITaskStackListener
import android.app.Instrumentation
import android.app.PendingIntent
import android.app.TaskStackListener
import android.content.AttributionSource
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.LauncherApps
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.PackageManager.ApplicationInfoFlags
import android.content.pm.PackageManager.NameNotFoundException
import android.content.pm.PackageManager.PackageInfoFlags
import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.Drawable
import android.graphics.drawable.Icon
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.session.MediaSessionManager
import android.net.ConnectivityManager
import android.os.Handler
import android.os.IBinder
import android.os.Parcel
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import android.os.UserHandle
import android.service.notification.NotificationListenerService
import android.util.DisplayMetrics
import android.view.Display
import android.view.InputEvent
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.MotionEvent.PointerCoords
import android.view.MotionEvent.PointerProperties
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import org.xmlpull.v1.XmlPullParser

/** [icon] is a PNG image. [abi] is Android's name for the kind of processor, or empty if the app runs on any. */
internal class InstalledApp(
    val packageName: String,
    val label: String,
    val isSystem: Boolean,
    val abi: String,
    val icon: ByteArray,
)

/** [hasScreen] is also true if it was turned off. */
internal class InstalledPackage(
    val packageName: String,
    val label: String,
    val uid: Int,
    val isSystem: Boolean,
    val hasScreen: Boolean,
)

/** [minimumVersion] is an API level. */
internal class Manifest(val isPart: Boolean, val minimumVersion: Int)

/**
 * Everything that needs Android's hidden interfaces, in one place. Written for Android 13, the version
 * Waydroid uses. The bridge runs as the "shell" user, which has the permissions these calls need.
 */
@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "SoonBlockedPrivateApi")
internal class AndroidSystem {
    private val int = Int::class.javaPrimitiveType!!
    private val context: Context = ShellContext(systemContext())

    private val displays = create(DisplayManager::class.java)

    private val launcherApps = create(LauncherApps::class.java)

    /** The usual one asks in the name of Android itself, which isn't allowed for everything. */
    private val connectivity = with(ConnectivityManager::class.java) {
        val service = getDeclaredField("mService").apply { isAccessible = true }
        getDeclaredConstructor(Context::class.java, service.type).apply { isAccessible = true }
            .newInstance(context, service.get(context.getSystemService(this)))
    }
    private val replaceFirewallChain =
        ConnectivityManager::class.java.getMethod("replaceFirewallChain", int, IntArray::class.java)
    private val setFirewallChainEnabled =
        ConnectivityManager::class.java.getMethod("setFirewallChainEnabled", int, Boolean::class.javaPrimitiveType)

    @Volatile var iconBadge = true
    private var storageIsReady = false

    private val inputManagerClass = Class.forName("android.hardware.input.InputManager")
    private val inputManager = inputManagerClass.getMethod("getInstance").invoke(null)
    private val injectInputEvent = inputManagerClass.getMethod("injectInputEvent", InputEvent::class.java, int)
    private val setDisplayId = InputEvent::class.java.getMethod("setDisplayId", int)
    private val setActionButton = MotionEvent::class.java.getMethod("setActionButton", int)

    /** The only way to say how hard a finger presses. Apps still get their long press without it, only later. */
    private val initializeMotionEvent = runCatching {
        val float = Float::class.javaPrimitiveType
        val long = Long::class.javaPrimitiveType
        MotionEvent::class.java.getDeclaredMethod(
            "initialize", int, int, int, int, int, int, int, int, int, float, float, float, float, long, long, int,
            Array<PointerProperties>::class.java, Array<PointerCoords>::class.java,
        ).apply { isAccessible = true }
    }.onFailure { log("can't press hard: $it") }.getOrNull()

    private val taskManagerClass = Class.forName("android.app.IActivityTaskManager")
    private val taskManager = Class.forName("android.app.ActivityTaskManager").getMethod("getService").invoke(null)
    private val rootTasksOnDisplay = taskManagerClass.getMethod("getAllRootTaskInfosOnDisplay", int)
    private val setFocusedTask = taskManagerClass.getMethod("setFocusedTask", int)

    private val getProperty = Class.forName("android.os.SystemProperties").getMethod("get", String::class.java)
    private val getService = Class.forName("android.os.ServiceManager").getMethod("getService", String::class.java)

    @Suppress("DEPRECATION") // The replacement needs a window, and we have none.
    private val screenOn = context.getSystemService(PowerManager::class.java)
        // Otherwise the wake lock names the package "android", which isn't ours.
        .also { PowerManager::class.java.getDeclaredField("mContext").apply { isAccessible = true }.set(it, context) }
        // Waydroid only freezes Android at the moment when the time without input is over. Without the flag, that has
        // passed already if nobody touched the last app for a while.
        .newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK or PowerManager.ON_AFTER_RELEASE, "apklander:window")
        .apply { setReferenceCounted(false) }

    fun clipboard(handler: Handler): ClipboardManager =
        ClipboardManager::class.java.getDeclaredConstructor(Context::class.java, Handler::class.java)
            .apply { isAccessible = true }.newInstance(context, handler)

    /**
     * Lets us open the screens that notifications lead to. Android only allows that to its own notification shade, to
     * apps that are visible, and to those that belong to a companion device, like a watch.
     */
    fun becomeCompanion() {
        val isOne = { SHELL_PACKAGE in Command("cmd", "companiondevice", "list", "0").finish().output }
        if (isOne()) return
        // This reports an error, because Android then also wants to give us more access to the network, which isn't
        // possible for our user. Android remembers the device anyway.
        run("cmd", "companiondevice", "associate", "0", SHELL_PACKAGE, NO_DEVICE)
        if (!isOne()) log("clicks on notifications can't open the right screen")
    }

    /** The listener is called on the main thread. */
    fun listen(listener: NotificationListenerService) {
        NotificationListenerService::class.java
            .getMethod("registerAsSystemService", Context::class.java, ComponentName::class.java, int)
            .invoke(listener, context, ComponentName(SHELL_PACKAGE, "apklander"), 0)
    }

    /** Only once, because Android refuses to prepare the classes for this a second time. */
    fun mediaSessions(): MediaSessionManager {
        // Android does this for apps, and we aren't one.
        Class.forName("android.app.ActivityThread").getMethod("initializeMainlineModules").invoke(null)
        return create(MediaSessionManager::class.java)
    }

    fun picture(icon: Icon, size: Int): Picture? {
        val drawable = icon.loadDrawable(context) ?: return null
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        drawable.setBounds(0, 0, size, size)
        drawable.draw(Canvas(bitmap))
        val colors = IntArray(size * size).also { bitmap.getPixels(it, 0, size, 0, 0, size, size) }
        val pixels = ByteArray(colors.size * 4)
        colors.forEachIndexed { i, color ->
            pixels[4 * i] = (color shr 16).toByte()
            pixels[4 * i + 1] = (color shr 8).toByte()
            pixels[4 * i + 2] = color.toByte()
            pixels[4 * i + 3] = (color ushr 24).toByte()
        }
        return Picture(size, size, pixels)
    }

    /** If it opens a screen, that is on the display. */
    fun send(intent: PendingIntent, extra: Intent?, display: Int?) {
        val options = display?.let { ActivityOptions.makeBasic().setLaunchDisplayId(it).toBundle() }
        intent.send(context, 0, extra, null, null, null, options)
    }

    /** Unlike getSystemService(), which would claim that we are the package "android". */
    private fun <T> create(manager: Class<T>): T =
        manager.getDeclaredConstructor(Context::class.java).apply { isAccessible = true }.newInstance(context)

    fun createDisplay(name: String, width: Int, height: Int, dpi: Int, surface: Surface): VirtualDisplay =
        displays.createVirtualDisplay(name, width, height, dpi, surface, DISPLAY_FLAGS)

    fun label(packageName: String): String = with(context.packageManager) {
        getApplicationInfo(packageName, ApplicationInfoFlags.of(0)).loadLabel(this).toString()
    }

    /** Calls back on the handler's thread. */
    fun onAppsChanged(handler: Handler, callback: () -> Unit) = launcherApps.registerCallback(
        object : LauncherApps.Callback() {
            override fun onPackageAdded(packageName: String, user: UserHandle) = callback()
            override fun onPackageRemoved(packageName: String, user: UserHandle) = callback()
            override fun onPackageChanged(packageName: String, user: UserHandle) = callback()
            override fun onPackagesAvailable(names: Array<String>, user: UserHandle, replacing: Boolean) = callback()
            override fun onPackagesUnavailable(names: Array<String>, user: UserHandle, replacing: Boolean) = callback()
        },
        handler,
    )

    /** The apps that have a launcher icon. Slow, because it draws them all. */
    fun installedApps(): List<InstalledApp> = launcherApps.getActivityList(null, Process.myUserHandle())
        // Android makes up an entry for apps that have no screen of their own.
        .filter { it.componentName.className != "android.app.AppDetailsActivity" }
        .distinctBy { it.applicationInfo.packageName }
        .map {
            val isSystem = it.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM != 0
            // Drawing runs on whatever an app calls an icon, so anything can go wrong.
            val icon = runCatching { draw(it.getIcon(DisplayMetrics.DENSITY_XXXHIGH)) }
                .onFailure { error -> log("can't draw the icon of ${it.applicationInfo.packageName}: $error") }
                .getOrElse { draw(context.packageManager.defaultActivityIcon) }
            val abi = ApplicationInfo::class.java.getField("primaryCpuAbi").get(it.applicationInfo) as String?
            InstalledApp(it.applicationInfo.packageName, it.label.toString(), isSystem, abi.orEmpty(), icon)
        }

    /**
     * Everything that is installed, also without an icon. Leaves out what is turned off, except for [disabledByUs],
     * because we may not change what Android has turned off. Slow, because it looks up all names.
     */
    fun packages(disabledByUs: Set<String>): List<InstalledPackage> = with(context.packageManager) {
        val withDisabled = PackageManager.MATCH_DISABLED_COMPONENTS or PackageManager.MATCH_DISABLED_UNTIL_USED_COMPONENTS
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val withScreen = queryIntentActivities(launcher, PackageManager.ResolveInfoFlags.of(withDisabled.toLong()))
            .map { it.activityInfo.packageName }.toSet()
        val overlayTarget = PackageInfo::class.java.getField("overlayTarget")
        getInstalledPackages(PackageInfoFlags.of(withDisabled.toLong()))
            // These only change how others look.
            .filter { overlayTarget.get(it) == null }
            .filter { it.applicationInfo.enabled || it.packageName in disabledByUs }
            .map {
                val app = it.applicationInfo
                val isSystem = app.flags and ApplicationInfo.FLAG_SYSTEM != 0
                val label = runCatching { app.loadLabel(this).toString() }.getOrDefault(it.packageName)
                InstalledPackage(it.packageName, label, app.uid, isSystem, it.packageName in withScreen)
            }
    }

    /**
     * Turning an app off ends it and keeps its data. Does nothing if it isn't installed, or if Android itself has turned
     * it off, which we may not change.
     */
    fun setEnabled(packageName: String, isOn: Boolean) {
        if (version(packageName) == null) return
        val off = PackageManager.COMPONENT_ENABLED_STATE_DISABLED_USER
        val state = context.packageManager.getApplicationEnabledSetting(packageName)
        if (state == PackageManager.COMPONENT_ENABLED_STATE_DISABLED || (state == off) != isOn) return
        val wanted = if (isOn) PackageManager.COMPONENT_ENABLED_STATE_DEFAULT else off
        context.packageManager.setApplicationEnabledSetting(packageName, wanted, 0)
    }

    /** Writes to the disk which apps are turned off. */
    fun savePackageStates() {
        val service = Class.forName("android.app.ActivityThread").getMethod("getPackageManager").invoke(null)
        Class.forName("android.content.pm.IPackageManager").getMethod("flushPackageRestrictionsAsUser", int).invoke(service, 0)
    }

    /** An Android robot in the corner, to tell the app from a Linux app with the same name. */
    private fun drawBadge(canvas: Canvas) {
        val radius = ICON_SIZE * 0.22f
        val center = ICON_SIZE - radius
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        // A gap around the badge keeps it visible on icons of any color.
        paint.blendMode = BlendMode.CLEAR
        canvas.drawCircle(center, center, radius * 1.14f, paint)
        paint.blendMode = null
        paint.color = BADGE_GREEN
        canvas.drawCircle(center, center, radius, paint)

        val head = radius * 0.62f
        val chin = center + radius * 0.34f
        paint.color = BADGE_DARK
        canvas.drawArc(center - head, chin - head, center + head, chin + head, 180f, 180f, true, paint)
        paint.strokeWidth = head * 0.14f
        paint.strokeCap = Paint.Cap.ROUND
        for (side in listOf(-1, 1)) {
            canvas.drawLine(center + side * head * 0.5f, chin - head * 0.8f, center + side * head * 0.76f, chin - head * 1.28f, paint)
        }
        paint.color = BADGE_GREEN
        for (side in listOf(-1, 1)) canvas.drawCircle(center + side * head * 0.44f, chin - head * 0.42f, head * 0.11f, paint)
    }

    private fun draw(icon: Drawable): ByteArray {
        val bitmap = Bitmap.createBitmap(ICON_SIZE, ICON_SIZE, Bitmap.Config.ARGB_8888)
        icon.setBounds(0, 0, ICON_SIZE, ICON_SIZE)
        val canvas = Canvas(bitmap)
        icon.draw(canvas)
        if (iconBadge) drawBadge(canvas)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    /** What an APK contains, or null if Android can't read it. [resources] are other parts of the same app. */
    fun describe(apk: File, resources: List<File>, isArm: Boolean): AppFile? {
        val packages = context.packageManager
        val info = packages.getPackageArchiveInfo(apk.path, PackageInfoFlags.of(0)) ?: return null
        val app = info.applicationInfo
        val parts = resources.map { it.path }.toTypedArray()
        app.sourceDir = apk.path
        app.publicSourceDir = apk.path
        app.splitSourceDirs = parts
        app.splitPublicSourceDirs = parts

        // All of this comes from the file, so anything can go wrong. The package manager's own functions for it
        // could answer with the name and icon of a version that is installed.
        val texts = runCatching { packages.getResourcesForApplication(app) }.getOrNull()
        val label = app.nonLocalizedLabel ?: runCatching { texts!!.getText(app.labelRes) }.getOrNull()
        val icon = runCatching { draw(texts!!.getDrawableForDensity(app.icon, DisplayMetrics.DENSITY_XXXHIGH, null)!!) }
            .getOrElse { draw(packages.defaultActivityIcon) }
        val installed = version(info.packageName)
        val comparison = when {
            installed == null -> Installed.NO
            installed < info.longVersionCode -> Installed.OLDER
            installed == info.longVersionCode -> Installed.SAME
            else -> Installed.NEWER
        }
        val version = info.versionName ?: "${info.longVersionCode}"
        return AppFile(info.packageName, "${label ?: info.packageName}", version, isArm, comparison, icon)
    }

    /** The SHA-256 hashes of the certificates that an APK is signed with. Empty if it isn't, or if it was changed. */
    fun certificates(apk: File): Set<String> {
        val flags = PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong())
        val signing = context.packageManager.getPackageArchiveInfo(apk.path, flags)?.signingInfo ?: return emptySet()
        val sha256 = MessageDigest.getInstance("SHA-256")
        return signing.apkContentsSigners.map { signer ->
            sha256.digest(signer.toByteArray()).joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    /** Null if it isn't installed. */
    fun version(packageName: String): Long? = try {
        context.packageManager.getPackageInfo(packageName, PackageInfoFlags.of(0)).longVersionCode
    } catch (_: NameNotFoundException) {
        null
    }

    fun google(): Google = try {
        val flags = ApplicationInfoFlags.of(PackageManager.GET_META_DATA.toLong())
        val services = context.packageManager.getApplicationInfo(GOOGLE_SERVICES, flags)
        when {
            // This is how microG tells Android whose signature to show to apps.
            services.metaData?.containsKey("fake-signature") == true -> Google.MICROG
            services.flags and ApplicationInfo.FLAG_SYSTEM != 0 -> Google.PLAY
            // A leftover from when Android came with Google Play. It doesn't work without the rest.
            else -> Google.NONE
        }
    } catch (_: NameNotFoundException) {
        Google.NONE
    }

    /** The apps of Google Play that have replaced themselves with a newer version. */
    fun updatedGoogleApps(): List<String> =
        context.packageManager.getInstalledApplications(ApplicationInfoFlags.of(0))
            .filter { it.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP != 0 }
            .map { it.packageName }
            .filter { it == PLAY_STORE || it.startsWith("com.google.") }

    /** The number that Google knows this Android by, or null if it doesn't have one yet. See google-id.sh. */
    fun googleId(): String? {
        run("setprop", GOOGLE_ID_PROPERTY, "wanted")?.let { throw IOException(it) }
        repeat(50) {
            Thread.sleep(100)
            if (Command("getprop", GOOGLE_ID_PROPERTY).finish().output.trim() == "read") {
                return File(GOOGLE_ID_FILE).readText().trim().takeIf { id -> (id.toULongOrNull() ?: 0uL) != 0uL }
            }
        }
        throw IOException("Android's init didn't answer")
    }

    /** What an APK says about itself, for when Android can't read it. Null if this can't either. */
    fun manifest(apk: File): Manifest? = runCatching {
        val assets = AssetManager::class.java.getDeclaredConstructor().newInstance()
        val cookie = AssetManager::class.java.getMethod("addAssetPath", String::class.java).invoke(assets, apk.path) as Int
        assets.openXmlResourceParser(cookie, "AndroidManifest.xml").use { xml ->
            var isPart = false
            var minimumVersion = 1
            while (xml.next() != XmlPullParser.END_DOCUMENT) {
                if (xml.eventType != XmlPullParser.START_TAG) continue
                when (xml.name) {
                    "manifest" -> isPart = xml.getAttributeValue(null, "split") != null
                    "uses-sdk" -> minimumVersion = xml.getAttributeIntValue(ANDROID_XML, "minSdkVersion", 1)
                }
            }
            Manifest(isPart, minimumVersion)
        }
    }.getOrNull()

    /** Starts the app's launcher screen on a display. Returns what went wrong, or null. */
    fun launch(packageName: String, display: Int): String? {
        val component = context.packageManager.getLaunchIntentForPackage(packageName)?.component
            ?: return "$packageName isn't installed or has no launcher screen"
        return run(
            "cmd", "activity", "start-activity", "--display", "$display",
            "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER",
            "-f", NEW_TASK_FLAGS, "-n", component.flattenToString(),
        )
    }

    fun internet(handler: Handler, tell: (Connected) -> Unit) = Internet(connectivity, handler, tell)

    /** Blocks the network for these packages, or for every app if one of them is "*". Allows it for all others. */
    fun setOffline(packages: List<String>) {
        val installed = context.packageManager.getInstalledApplications(ApplicationInfoFlags.of(0))
        val offline = installed.filter { "*" in packages || it.packageName in packages }
            .map { it.uid }
            // Android's own services share lower user IDs.
            .filter { it >= Process.FIRST_APPLICATION_UID }
            .distinct()
        replaceFirewallChain.invoke(connectivity, OFFLINE_CHAIN, offline.toIntArray())
        setFirewallChainEnabled.invoke(connectivity, OFFLINE_CHAIN, offline.isNotEmpty())
    }

    /** [buttons] are the mouse buttons that are down, and [button] the one that this event is about. */
    fun motionEvent(
        start: Long, now: Long, action: Int, properties: Array<PointerProperties>, coords: Array<PointerCoords>, source: Int,
        display: Int, isHard: Boolean = false, buttons: Int = 0, button: Int = 0,
    ): MotionEvent {
        val event = MotionEvent.obtain(start, now, action, coords.size, properties, coords, 0, buttons, 1f, 1f, 0, 0, source, 0)
        if (isHard) {
            initializeMotionEvent?.invoke(
                event, 0, source, display, action, 0, 0, 0, buttons, MotionEvent.CLASSIFICATION_DEEP_PRESS,
                0f, 0f, 1f, 1f, start * NANOS_PER_MS, now * NANOS_PER_MS, coords.size, properties, coords,
            )
        }
        if (button != 0) setActionButton.invoke(event, button)
        return event
    }

    fun inject(event: InputEvent, display: Int) {
        setDisplayId.invoke(event, display)
        injectInputEvent.invoke(inputManager, event, INJECT_ASYNC)
    }

    /** The tasks on a display, topmost first. */
    fun tasks(display: Int): List<Int> =
        (rootTasksOnDisplay.invoke(taskManager, display) as List<*>).map { it!!.javaClass.getField("taskId").getInt(it) }

    /**
     * Android runs apps up to a second before the files that they share can be read, and some crash from that. Gives up
     * after a while, because most apps do without them.
     */
    @Synchronized
    fun waitForStorage() {
        if (storageIsReady) return
        val end = SystemClock.uptimeMillis() + STORAGE_TIMEOUT_MS
        while (true) {
            // Fails until Android's list of media files has found the storage.
            val error = run("content", "query", "--uri", "content://media/external_primary/file", "--projection", "_id", "--where", "_id=0")
            if (error == null) break
            if (SystemClock.uptimeMillis() > end) {
                log("opening apps without the shared storage: $error")
                break
            }
            Thread.sleep(STORAGE_POLL_MS)
        }
        storageIsReady = true
    }

    /** Returns whether an app has opened a screen on the display soon. */
    fun waitForTask(display: Int): Boolean {
        repeat(20) {
            if (tasks(display).isNotEmpty()) return true
            Thread.sleep(50)
        }
        return false
    }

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
        press(KeyEvent.KEYCODE_WAKEUP)
    }

    /**
     * Has Waydroid freeze Android now. While Waydroid's own window shows Android's whole screen, that only happens once
     * nobody has used it for as long as Android's own settings say.
     */
    fun sleep() {
        screenOn.release()
        val ownWindow = getProperty.invoke(null, "waydroid.active_apps") as String
        if (ownWindow !in listOf("", "none")) return
        press(KeyEvent.KEYCODE_SLEEP)
        // Android itself does this when the time without input is over, but not for that key.
        val waydroid = getService.invoke(null, "waydroidhardware") as IBinder? ?: return log("Waydroid can't freeze Android")
        val request = Parcel.obtain()
        try {
            request.writeInterfaceToken("lineageos.waydroid.IHardware")
            waydroid.transact(WAYDROID_SUSPEND, request, null, IBinder.FLAG_ONEWAY)
        } finally {
            request.recycle()
        }
    }

    private fun press(key: Int) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            inject(KeyEvent(now, now, action, key, 0), Display.DEFAULT_DISPLAY)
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
        val base = activityThread.getDeclaredMethod("getSystemContext").invoke(thread) as Context
        // Android looks up the shape of app icons through the application, which we otherwise don't have.
        val application = Instrumentation.newApplication(Application::class.java, base)
        activityThread.getDeclaredField("mInitialApplication").apply { isAccessible = true }.set(thread, application)
        return base
    }

    private companion object {
        const val ANDROID_XML = "http://schemas.android.com/apk/res/android"
        const val SHELL_PACKAGE = "com.android.shell"
        const val SHELL_UID = 2000
        const val NO_DEVICE = "02:00:00:00:00:00" // The address of a device that doesn't exist.
        const val INJECT_ASYNC = 0
        const val WAYDROID_SUSPEND = 3 // IHardware.suspend()
        const val STORAGE_TIMEOUT_MS = 10_000L
        const val STORAGE_POLL_MS = 100L
        const val NANOS_PER_MS = 1_000_000L
        const val ICON_SIZE = 192 // What apps draw their icons for on the sharpest screens.
        const val BADGE_GREEN = 0xFF3DDC84.toInt()
        const val BADGE_DARK = 0xFF073042.toInt()
        const val NEW_TASK_FLAGS = "0x18000000" // NEW_TASK | MULTIPLE_TASK
        const val OFFLINE_CHAIN = 7 // ConnectivityManager.FIREWALL_CHAIN_OEM_DENY_1, which Android leaves to vendors.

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

private const val GOOGLE_ID_PROPERTY = "apklander.google_id"
private const val GOOGLE_ID_FILE = "/data/local/apklander/google-id"
