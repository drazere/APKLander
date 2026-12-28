// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.os.Build
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** Apps that APKLander downloads by itself, because they open the way to others. The order is part of the protocol. */
internal enum class Extra(vararg val apps: ExtraApp) {
    AURORA_STORE(
        ExtraApp(
            "com.aurora.store",
            index = "https://f-droid.org/api/v1/packages/com.aurora.store",
            files = "https://f-droid.org/repo",
            certificate = "5c83c7672b929955dc0a1db89a5e6ae4389e2eae7ec939956041694e5815f532",
            permissions = listOf("POST_NOTIFICATIONS"),
            // Android still asks before each app that it installs.
            operations = listOf("REQUEST_INSTALL_PACKAGES"),
        ),
    ),
    MICROG(
        ExtraApp(
            GOOGLE_SERVICES,
            index = MICROG_INDEX,
            files = MICROG_FILES,
            certificate = MICROG_CERTIFICATE,
            // What its self-check asks for, except text messages, which a computer doesn't get.
            permissions = listOf(
                "GET_ACCOUNTS", "POST_NOTIFICATIONS", "READ_PHONE_STATE",
                "ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION", "ACCESS_BACKGROUND_LOCATION",
            ),
            operations = listOf("SYSTEM_ALERT_WINDOW"),
        ),
        ExtraApp(PLAY_STORE, MICROG_INDEX, MICROG_FILES, MICROG_CERTIFICATE, listOf("POST_NOTIFICATIONS")),
    ),

    /** Comes with another version of Android, which the daemon takes care of. */
    GOOGLE_PLAY,
}

/**
 * Where an app comes from. [index] is a list of its versions as F-Droid makes them, and [files] the folder they are in.
 * [certificate] is the SHA-256 hash of the only certificate that is accepted, so that nobody else can slip something in.
 */
internal class ExtraApp(
    val packageName: String,
    val index: String,
    val files: String,
    val certificate: String,
    val permissions: List<String> = emptyList(),
    val operations: List<String> = emptyList(),
)

/** Which kind of Google's services Android has. The order is part of the protocol. */
internal enum class Google { NONE, MICROG, PLAY }

internal const val GOOGLE_SERVICES = "com.google.android.gms"
internal const val PLAY_STORE = "com.android.vending"
private const val MICROG_INDEX = "https://microg.org/fdroid/repo/index-v1.json"
private const val MICROG_FILES = "https://microg.org/fdroid/repo"
private const val MICROG_CERTIFICATE = "9bd06727e62796c0130eb6dab39b73157451582cbd138e86c468acc395d14165"

/**
 * Downloads the newest version of each app into the folder, except for those that aren't newer than what
 * [installed] says. [onProgress] gets a percentage of them all.
 */
internal fun download(
    apps: List<ExtraApp>,
    folder: File,
    installed: (packageName: String) -> Long?,
    onProgress: (Int) -> Unit,
): Map<ExtraApp, File> {
    onProgress(0)
    val versions = apps.associateWith(::newest).filter { (app, newest) -> newest.code > (installed(app.packageName) ?: -1) }
    val addresses = versions.mapValues { (app, newest) -> "${app.files}/${newest.file}" }
    val total = addresses.values.sumOf { address -> connect(address, "HEAD") { it.contentLengthLong } }.coerceAtLeast(1)
    var received = 0L
    var percent = 0
    return addresses.mapValues { (app, address) ->
        val file = File(folder, "${app.packageName}.apk")
        connect(address, "GET") { connection ->
            connection.inputStream.use { input ->
                file.outputStream().use { output ->
                    input.copyTo(output) { bytes ->
                        received += bytes
                        val now = (received * 100 / total).toInt()
                        if (now != percent) {
                            percent = now
                            onProgress(now)
                        }
                    }
                }
            }
        }
        file
    }
}

private class Version(val code: Long, val file: String)

/** The newest version that this Android can use. */
private fun newest(app: ExtraApp): Version {
    val text = connect(app.index, "GET") { connection -> connection.inputStream.bufferedReader().use { it.readText() } }
    return try {
        // F-Droid answers about one app, and microG with a list of all that it has.
        val packages = JSONObject(text).get("packages")
        val versions = packages as? JSONArray ?: (packages as JSONObject).getJSONArray(app.packageName)
        val newest = (0 until versions.length()).map(versions::getJSONObject)
            .filter { it.optInt("minSdkVersion", 1) <= Build.VERSION.SDK_INT }
            .maxBy { it.getLong("versionCode") }
        val code = newest.getLong("versionCode")
        Version(code, newest.optString("apkName").ifEmpty { "${app.packageName}_$code.apk" })
    } catch (e: Exception) {
        if (e !is JSONException && e !is NoSuchElementException && e !is ClassCastException) throw e
        log("unexpected ${app.index}: $e")
        throw BadFile("${URL(app.index).host} gave an answer that APKLander doesn't understand")
    }
}

private fun <T> connect(address: String, method: String, use: (HttpURLConnection) -> T): T {
    val url = URL(address)
    val connection = url.openConnection() as HttpURLConnection
    connection.requestMethod = method
    connection.connectTimeout = TIMEOUT_MS
    connection.readTimeout = TIMEOUT_MS
    // The normal one contains details about this computer.
    connection.setRequestProperty("User-Agent", "Android")
    // Otherwise the size isn't known.
    connection.setRequestProperty("Accept-Encoding", "identity")
    try {
        if (connection.responseCode != HttpURLConnection.HTTP_OK) {
            throw BadFile("${url.host} answered with error ${connection.responseCode}. Try again later")
        }
        return use(connection)
    } catch (e: IOException) {
        if ("ENOSPC" in "$e") throw e
        log("can't download $address: $e")
        throw BadFile(
            when (e) {
                is UnknownHostException, is ConnectException, is NoRouteToHostException, is SocketTimeoutException ->
                    "Can't reach ${url.host}. Check the internet connection"
                else -> "The download from ${url.host} was interrupted. Try again"
            },
        )
    } finally {
        connection.disconnect()
    }
}

private const val TIMEOUT_MS = 30_000
