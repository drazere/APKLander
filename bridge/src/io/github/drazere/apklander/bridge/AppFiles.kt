// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.os.Build
import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.util.zip.ZipException
import java.util.zip.ZipFile

/** What an app file contains. [icon] is a PNG image. */
internal class AppFile(
    val packageName: String,
    val label: String,
    val version: String,
    /** Has code for ARM, but none for this computer. */
    val isArm: Boolean,
    val installed: Installed,
    val icon: ByteArray,
)

/** Which version of an app is installed, compared to the one in a file. */
internal enum class Installed { NO, OLDER, SAME, NEWER }

/** Tells people what is wrong with a file, or with getting it. */
internal class BadFile(message: String) : Exception(message)

/**
 * Describes and installs app files: single APKs, and bundles of them. A bundle is a ZIP file with an app in several
 * parts, of which a device only needs some. They are called .xapk, .apks or .apkm, depending on where they're from.
 */
internal class AppFiles(private val system: AndroidSystem) {
    /** Returns what went wrong, or null. Slow, so not for the main thread. */
    fun read(
        descriptor: ParcelFileDescriptor,
        install: Boolean,
        onDescribed: (AppFile) -> Unit,
        onProgress: (Int) -> Unit,
    ): String? = withFolder { folder ->
        val file = descriptor.readableFile(folder)
        ZipFile(file).use { zip ->
            val content = if (zip.getEntry(MANIFEST) != null) single(file, zip) else bundle(zip, folder)
            val app = describe(content)
            onDescribed(app)
            if (install) install(content, app, onProgress) else null
        }
    }

    /** Downloads and installs the newest version, if there is one. Returns what went wrong, or null. Can take minutes. */
    fun add(extra: Extra, onProgress: (Int) -> Unit): String? = withFolder { folder ->
        if (extra == Extra.MICROG) {
            when (system.google()) {
                Google.PLAY -> throw BadFile(HAS_PLAY)
                // Google's own services may have left something behind that would be in the way.
                Google.NONE -> remove(extra)
                Google.MICROG -> {}
            }
        }
        val files = download(extra.apps.toList(), folder, system::version, onProgress)
        files.entries.firstNotNullOfOrNull { (app, file) ->
            if (system.certificates(file) != setOf(app.certificate)) {
                throw BadFile("The downloaded file isn't signed by the makers of the app, so it wasn't installed")
            }
            ZipFile(file).use { zip ->
                val content = single(file, zip)
                val described = describe(content)
                val error = install(content, described) {}
                // Later on, people may have changed these on purpose.
                if (error == null && described.installed == Installed.NO) allow(app)
                error
            }
        }
    }

    /** Gives an app what it needs, so that people don't have to. It works without, so problems are only logged. */
    private fun allow(app: ExtraApp) {
        val commands = app.permissions.map { listOf("pm", "grant", app.packageName, "android.permission.$it") } +
            app.operations.map { listOf("cmd", "appops", "set", app.packageName, it, "allow") } +
            // To download or receive messages while no window is open.
            listOf(listOf("cmd", "deviceidle", "whitelist", "+${app.packageName}"))
        for (command in commands) run(*command.toTypedArray())?.let { log("${command.joinToString(" ")}: $it") }
    }

    fun remove(extra: Extra): String? {
        // Android is about to be replaced. Newer versions that Google's apps have downloaded would stay behind.
        if (extra == Extra.GOOGLE_PLAY) {
            return system.updatedGoogleApps().firstNotNullOfOrNull {
                // Its exit code says that it failed even if it didn't.
                val output = Command("pm", "uninstall-system-updates", it).finish().output
                if ("Success" in output) null else output.ifEmpty { "Android can't reset $it" }
            }
        }
        return extra.apps.reversed()
            .filter { system.version(it.packageName) != null }
            .firstNotNullOfOrNull { run("cmd", "package", "uninstall", it.packageName) }
    }

    /** Gives [action] an empty folder, and turns what goes wrong into something for people. */
    private fun withFolder(action: (File) -> String?): String? {
        val folder = File(FOLDER)
        folder.deleteRecursively()
        folder.mkdirs()
        return try {
            action(folder)
        } catch (e: BadFile) {
            e.message
        } catch (_: ZipException) {
            NOT_AN_APP
        } catch (e: IOException) {
            if ("ENOSPC" in "$e") NO_SPACE else "Can't read the file: ${e.message}"
        } finally {
            folder.deleteRecursively()
        }
    }

    /** One of the APKs that make up an app, or another file it needs. */
    private class Part(val name: String, val size: Long, val open: () -> InputStream)

    private class Content(
        val parts: List<Part>,
        val expansions: List<Part>,
        /** The APK with the app's name, and others that may have its icon. */
        val base: File,
        val resources: List<File>,
        /** The kinds of processors that the app has code for. Empty if it doesn't care. */
        val processors: Set<String>,
    )

    private fun single(file: File, zip: ZipFile) =
        Content(listOf(Part("base.apk", file.length()) { FileInputStream(file) }), emptyList(), file, emptyList(), processors(zip))

    private fun bundle(zip: ZipFile, folder: File): Content {
        val entries = zip.entries().asSequence().filter { !it.isDirectory }.toList()
        val parts = chooseParts(entries.map { it.name }, Build.SUPPORTED_ABIS.toList())
        val sizes = entries.associate { it.name to it.size }
        val base = parts.base ?: parts.others.filter { qualifier(it) == null }.maxByOrNull { sizes[it] ?: 0 }
            ?: throw BadFile(NOT_AN_APP)

        fun extract(name: String, target: String) = File(folder, target).also { file ->
            zip.getInputStream(zip.getEntry(name)).use { input -> file.outputStream().use(input::copyTo) }
        }
        val baseFile = extract(base, "base.apk")
        // Icons are often in the part for sharp screens.
        val sharp = parts.others.filter { qualifier(it) in DENSITIES }.maxByOrNull { DENSITIES.indexOf(qualifier(it)) }
        val names = (listOf(base) + parts.others).distinct()
        return Content(
            names.mapIndexed { index, name ->
                Part("$index.apk", sizes.getValue(name)) { zip.getInputStream(zip.getEntry(name)) }
            },
            entries.filter { EXPANSION.matches(it.name.substringAfterLast('/')) }.map { entry ->
                Part(entry.name.substringAfterLast('/'), entry.size) { zip.getInputStream(entry) }
            },
            baseFile,
            listOfNotNull(sharp?.let { extract(it, "resources.apk") }),
            parts.processors + ZipFile(baseFile).use(::processors),
        )
    }

    private fun processors(apk: ZipFile) =
        apk.entries().asSequence().mapNotNull { LIBRARY.matchEntire(it.name)?.groupValues?.get(1) }.toSet()

    private fun describe(content: Content): AppFile {
        val processors = content.processors
        if (processors.isNotEmpty() && processors.none { it in Build.SUPPORTED_ABIS }) {
            throw BadFile(if (processors.any { it.startsWith("arm") }) NEEDS_TRANSLATOR else "This app is made for another kind of processor")
        }
        val isArm = processors.isNotEmpty() && processors.none { it.startsWith("x86") }
        system.describe(content.base, content.resources, isArm)?.let { return it }
        val manifest = system.manifest(content.base)
        throw BadFile(
            when {
                manifest == null -> NOT_AN_APP
                manifest.isPart -> ONLY_A_PART
                manifest.minimumVersion > Build.VERSION.SDK_INT -> needsNewer(manifest.minimumVersion)
                else -> NOT_AN_APP
            },
        )
    }

    private fun install(content: Content, app: AppFile, onProgress: (Int) -> Unit): String? {
        val expansions = content.expansions.filter { it.name.endsWith(".${app.packageName}.obb") }
        val total = (content.parts + expansions).sumOf { it.size }.coerceAtLeast(1)
        var written = 0L
        var percent = -1
        val count = { bytes: Int ->
            written += bytes
            val now = (written * 100 / total).toInt()
            if (now != percent) {
                percent = now
                onProgress(now)
            }
        }

        val created = Command("cmd", "package", "install-create", "-S", "${content.parts.sumOf { it.size }}").finish()
        val session = Regex("""\[(\d+)]""").find(created.output)?.groupValues?.get(1)
        if (created.failed || session == null) return explain(created.output)
        val copied = ArrayList<File>()
        val error = try {
            content.parts.firstNotNullOfOrNull { part -> write(part, session, count) }
                ?: copyExpansions(expansions, app.packageName, copied, count)
                ?: run("cmd", "package", "install-commit", session)?.let(::explain)
        } catch (e: IOException) {
            "Can't copy the app: ${e.message}"
        }
        if (error != null) {
            // Fails if Android has already given up on it, which is fine.
            run("cmd", "package", "install-abandon", session)
            copied.forEach(File::delete)
        }
        return error
    }

    private fun write(part: Part, session: String, count: (Int) -> Unit): String? {
        val command = Command("cmd", "package", "install-write", "-S", "${part.size}", session, part.name, "-")
        val broken = try {
            part.open().use { it.copyTo(command.input, count) }
            command.input.close()
            null
        } catch (e: IOException) {
            e
        }
        val result = command.finish()
        // What Android says is more useful than that it stopped listening.
        return if (result.failed) explain(result.output) else broken?.let { throw it }
    }

    /** Large games keep some of their data in files next to the app. */
    private fun copyExpansions(files: List<Part>, packageName: String, copied: MutableList<File>, count: (Int) -> Unit): String? {
        if (files.isEmpty()) return null
        val folder = File("/storage/emulated/0/Android/obb", packageName)
        if (!folder.isDirectory && !folder.mkdirs()) return "Can't create the folder for the app's extra files"
        for (file in files) {
            val target = File(folder, file.name)
            val temporary = File(folder, "${file.name}.new")
            try {
                file.open().use { input -> temporary.outputStream().use { input.copyTo(it, count) } }
                val isNew = !target.exists()
                if (!temporary.renameTo(target)) return "Can't save the app's extra files"
                if (isNew) copied += target
            } finally {
                temporary.delete()
            }
        }
        return null
    }

    private companion object {
        const val FOLDER = "/data/local/tmp/apklander-install"
        const val MANIFEST = "AndroidManifest.xml"
        val LIBRARY = Regex("lib/([^/]+)/[^/]+")
        val EXPANSION = Regex("""(main|patch)\.\d+\.[\w.]+\.obb""")

        /**
         * Android opens files by name. This one works although the file is in a folder that Android doesn't have,
         * but only if everyone may read the file. Otherwise it needs a copy.
         */
        fun ParcelFileDescriptor.readableFile(folder: File): File {
            val file = File("/proc/self/fd/$fd")
            try {
                Os.close(Os.open(file.path, android.system.OsConstants.O_RDONLY, 0))
                return file
            } catch (_: ErrnoException) {
                val copy = File(folder, "file.zip")
                FileInputStream(fileDescriptor).use { input -> copy.outputStream().use(input::copyTo) }
                return copy
            }
        }

    }
}

/** Tells [count] how many bytes were copied since the last time. */
internal fun InputStream.copyTo(output: java.io.OutputStream, count: (Int) -> Unit) {
    val buffer = ByteArray(1 shl 18)
    while (true) {
        val length = read(buffer)
        if (length < 0) return
        output.write(buffer, 0, length)
        count(length)
    }
}

private const val NOT_AN_APP = "This isn't an Android app, or the file is damaged"
private const val ONLY_A_PART = "This is only one part of an app. Get the whole app, as an .xapk, .apks or .apkm file"
private const val NO_SPACE = "There isn't enough space left on the disk"
private const val HAS_PLAY = "This Android comes with Google Play, and microG only works without it"
private const val NEEDS_TRANSLATOR = "This app is only made for ARM processors, and the ARM translator isn't installed"

/** The names of a bundle's parts that are needed here. */
internal class Parts(val base: String?, val others: List<String>, val processors: Set<String>)

internal val DENSITIES = listOf("ldpi", "mdpi", "tvdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi")
private val PROCESSORS = listOf("armeabi", "armeabi_v7a", "arm64_v8a", "x86", "x86_64", "mips", "mips64", "riscv64")

/** What a part is for: "arm64_v8a" in "split_config.arm64_v8a.apk" or in "splits/base-arm64_v8a.apk". */
internal fun qualifier(name: String): String? {
    val file = name.substringAfterLast('/').removeSuffix(".apk")
    if ("config." in file) return file.substringAfterLast("config.")
    return file.substringAfterLast('-', "").takeIf { it in DENSITIES || it in PROCESSORS || LANGUAGE.matches(it) }
}

private val LANGUAGE = Regex("[a-z]{2,3}(_[A-Za-z0-9]+)?")

/**
 * Leaves out code for processors that aren't needed. [supported] are the ones Android can use, best first, called like
 * "arm64-v8a". Everything else is kept, because languages and the sharpness of the screen can change later.
 */
internal fun chooseParts(names: List<String>, supported: List<String>): Parts {
    var apks = names.filter { it.endsWith(".apk", ignoreCase = true) }
    // These contain everything, for old devices that can't deal with parts.
    apks.find { it.substringAfterLast('/') == "universal.apk" }?.let { return Parts(it, emptyList(), emptySet()) }
    apks.filter { it.startsWith("splits/") }.let { if (it.isNotEmpty()) apks = it }

    val processors = apks.mapNotNull(::qualifier).filter { it in PROCESSORS }.toSet()
    val best = supported.map { it.replace('-', '_') }.find { it in processors }
    val needed = apks.filter { qualifier(it).let { it !in PROCESSORS || it == best } }
    val base = needed.find { it.substringAfterLast('/') in listOf("base.apk", "base-master.apk") }
    return Parts(base, needed, processors.map { if (it == "x86_64") it else it.replace('_', '-') }.toSet())
}

private fun needsNewer(version: Int) =
    // From 13 on, which is 33, both numbers have gone up together.
    "This app needs Android ${version - 20}, and this is Android ${Build.VERSION.RELEASE}"

/** Turns "Failure [INSTALL_FAILED_SOMETHING: details]" into something for people. */
internal fun explain(output: String): String {
    val code = Regex("""INSTALL_[A-Z_]+""").find(output)?.value
    return when (code) {
        "INSTALL_FAILED_NO_MATCHING_ABIS" -> NEEDS_TRANSLATOR
        "INSTALL_FAILED_OLDER_SDK" -> "This app needs a newer version of Android"
        "INSTALL_FAILED_INSUFFICIENT_STORAGE" -> NO_SPACE
        "INSTALL_FAILED_VERSION_DOWNGRADE" -> "A newer version of this app is already installed"
        "INSTALL_FAILED_UPDATE_INCOMPATIBLE", "INSTALL_FAILED_SHARED_USER_INCOMPATIBLE" ->
            "This app is already installed from another source, and Android only accepts updates from the same one. " +
                "Uninstall it first, which also deletes its data"
        "INSTALL_FAILED_MISSING_SPLIT" -> ONLY_A_PART
        "INSTALL_PARSE_FAILED_NO_CERTIFICATES" -> "Android only installs signed apps, and this one isn't, or it was changed"
        "INSTALL_PARSE_FAILED_NOT_APK", "INSTALL_PARSE_FAILED_BAD_MANIFEST", "INSTALL_PARSE_FAILED_UNEXPECTED_EXCEPTION" ->
            NOT_AN_APP
        else -> "Android didn't install it: ${output.ifEmpty { "it gave no reason" }}"
    }
}
