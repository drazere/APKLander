// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.net.ConnectivityManager
import android.net.ConnectivityManager.NetworkCallback
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED
import android.os.Handler

/** How Android is connected. The order is part of the protocol. */
internal enum class Connected { TO_INTERNET, WITHOUT_ADDRESS, ONLY_TO_COMPUTER }

/**
 * Finds out whether apps can reach the internet. A firewall on the computer often prevents that. [tell] gets every
 * change. All of this happens on the main thread.
 */
internal class Internet(
    private val connectivity: ConnectivityManager, private val handler: Handler, private val tell: (Connected) -> Unit,
) : NetworkCallback() {
    private var network: Network? = null
    private var now = Connected.WITHOUT_ADDRESS

    /** What [tell] has got. */
    var known = Connected.TO_INTERNET
        private set

    override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
        this.network = network
        // Some countries only block Google, which Android asks. It notices that itself.
        val works = capabilities.hasCapability(NET_CAPABILITY_VALIDATED) || capabilities.hasCapability(PARTIAL_CONNECTIVITY)
        change(if (works) Connected.TO_INTERNET else Connected.ONLY_TO_COMPUTER)
    }

    override fun onLost(network: Network) {
        if (network != this.network) return
        this.network = null
        change(Connected.WITHOUT_ADDRESS)
    }

    private fun change(connected: Connected) {
        if (connected == now) return
        now = connected
        plan()
    }

    /** Good news is told right away. Anything else is normal for a few seconds, for example while Android starts. */
    private fun plan() {
        handler.removeCallbacks(check)
        if (now == Connected.TO_INTERNET) check.run() else handler.postDelayed(check, PATIENCE_MS)
    }

    private val check: Runnable = object : Runnable {
        override fun run() {
            if (now != known) {
                known = now
                tell(now)
            }
            if (now == Connected.ONLY_TO_COMPUTER) {
                // Android itself waits longer and longer before it tries again.
                network?.let { attempt { connectivity.reportNetworkConnectivity(it, true) } }
                handler.postDelayed(this, PATIENCE_MS)
            }
        }
    }

    init {
        if (attempt { connectivity.registerDefaultNetworkCallback(this, handler) }) plan()
    }

    /** Apps work without all of this, so it must never end the bridge. */
    private fun attempt(action: () -> Unit) = try {
        action()
        true
    } catch (e: RuntimeException) {
        log("can't watch the network: ${e.stackTraceToString()}")
        false
    }

    private companion object {
        const val PATIENCE_MS = 20_000L
        const val PARTIAL_CONNECTIVITY = 24 // The hidden NetworkCapabilities.NET_CAPABILITY_PARTIAL_CONNECTIVITY.
    }
}
