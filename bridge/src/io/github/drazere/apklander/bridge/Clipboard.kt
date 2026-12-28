// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.PersistableBundle

/**
 * Shares text with the desktop's clipboard. Only used from the main thread. [onCopied] gets the text of an app, or null
 * if the clipboard was cleared, which Android does by itself after an hour.
 */
internal class Clipboard(private val manager: ClipboardManager, private val onCopied: (text: String?, isSecret: Boolean) -> Unit) {
    /** Whether the desktop gets what apps copy. */
    var isShared = false

    init {
        manager.addPrimaryClipChangedListener {
            val clip = manager.primaryClip
            if (clip == null) onCopied(null, false) else if (isShared && clip.description.label != LABEL) report(clip)
        }
    }

    private fun report(clip: ClipData) {
        val text = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).text }.joinToString("\n")
        if (text.isEmpty()) return // An image, for example.
        onCopied(text, clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true)
    }

    fun set(text: String, isSecret: Boolean) {
        val clip = ClipData.newPlainText(LABEL, text)
        clip.description.extras = PersistableBundle().apply {
            putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, isSecret)
            putBoolean(NO_PREVIEW, true)
        }
        manager.setPrimaryClip(clip)
    }

    /** What an app has copied since stays. */
    fun clear() {
        if (manager.primaryClipDescription?.label == LABEL) manager.clearPrimaryClip()
    }

    private companion object {
        /** Tells what came from the desktop. */
        const val LABEL = "APKLander"

        /** Android would show what was copied in a corner of its own screen, which nobody sees. */
        const val NO_PREVIEW = "com.android.systemui.SUPPRESS_CLIPBOARD_OVERLAY"
    }
}
