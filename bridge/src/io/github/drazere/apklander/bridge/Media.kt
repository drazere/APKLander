// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.bridge

import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.SystemClock
import java.io.ByteArrayOutputStream

/** What an app plays or has paused. Times are in milliseconds, and a length of 0 means that it isn't known. */
internal class Player(
    val packageName: String, val appName: String, val isPlaying: Boolean, val hasNext: Boolean, val hasPrevious: Boolean,
    val canSeek: Boolean, val position: Long, val length: Long, val speed: Float, val title: String, val artist: String,
    val album: String,
)

/** The picture that belongs to what is playing. Only sent when it's a new one. The order is part of the protocol. */
internal enum class Cover { NONE, SAME, NEW }

/** What the desktop can ask for. The order is part of the protocol. */
internal enum class Control { PLAY, PAUSE, STOP, NEXT, PREVIOUS, SEEK }

/**
 * Tells the desktop what apps play, and does what its media keys ask for. Android offers the same to headphones and
 * watches. Only used from the main thread.
 */
internal class Media(
    getSessions: () -> MediaSessionManager, private val handler: Handler, private val label: (packageName: String) -> String,
    private val onChange: (Player, Cover, picture: ByteArray?) -> Unit, private val onGone: (packageName: String) -> Unit,
    /** Something started to play, or nothing plays anymore. */
    private val onPlaying: (Boolean) -> Unit,
) {
    private inner class Session(val controller: MediaController) : MediaController.Callback() {
        val packageName: String = controller.packageName
        var isPlaying = false
        var isShown = false
        private var picture: ByteArray? = null
        private var cover = Cover.NONE
        private val update = Runnable { tell() }

        fun start() {
            controller.registerCallback(this, handler)
            onMetadataChanged(controller.metadata)
        }

        override fun onMetadataChanged(metadata: MediaMetadata?) {
            val old = picture
            picture = metadata?.let(::pictureOf)?.let(::compress)
            when {
                picture == null -> cover = Cover.NONE
                !picture.contentEquals(old) -> cover = Cover.NEW
            }
            planUpdate()
        }

        override fun onPlaybackStateChanged(state: PlaybackState?) = planUpdate()

        /** A new song changes several things right after each other. */
        private fun planUpdate() {
            if (!handler.hasCallbacks(update)) handler.postDelayed(update, DELAY_MS)
        }

        /** For a new daemon, which doesn't have the picture. */
        fun tellAll() {
            if (picture != null) cover = Cover.NEW
            isShown = false
            tell()
        }

        private fun tell() {
            val state = controller.playbackState
            isPlaying = state?.isActive == true
            val metadata = controller.metadata
            val title = metadata.text(MediaMetadata.METADATA_KEY_TITLE).ifEmpty { metadata.text(MediaMetadata.METADATA_KEY_DISPLAY_TITLE) }
            // Many apps get ready for playing something long before they do, and some never leave that state.
            if (state == null || !isPlaying && (state.state != PlaybackState.STATE_PAUSED || title.isEmpty())) {
                hide()
            } else {
                isShown = true
                onChange(describe(state, metadata, title), cover, picture.takeIf { cover == Cover.NEW })
                if (cover == Cover.NEW) cover = Cover.SAME
            }
            playingChanged()
        }

        private fun describe(state: PlaybackState, metadata: MediaMetadata?, title: String): Player {
            val can = { action: Long -> state.actions and action != 0L }
            val speed = if (state.state == PlaybackState.STATE_PLAYING) state.playbackSpeed else 0f
            // The app only says when it was where.
            val since = SystemClock.elapsedRealtime() - state.lastPositionUpdateTime
            return Player(
                packageName, runCatching { label(packageName) }.getOrDefault(packageName), isPlaying,
                can(PlaybackState.ACTION_SKIP_TO_NEXT), can(PlaybackState.ACTION_SKIP_TO_PREVIOUS), can(PlaybackState.ACTION_SEEK_TO),
                (state.position + (since * speed).toLong()).coerceAtLeast(0),
                (metadata?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0).coerceAtLeast(0), speed, title,
                metadata.text(MediaMetadata.METADATA_KEY_ARTIST).ifEmpty { metadata.text(MediaMetadata.METADATA_KEY_ALBUM_ARTIST) },
                metadata.text(MediaMetadata.METADATA_KEY_ALBUM),
            )
        }

        private fun hide() {
            if (isShown) onGone(packageName)
            isShown = false
            // The next one has to bring it again.
            if (picture != null) cover = Cover.NEW
        }

        fun end() {
            controller.unregisterCallback(this)
            handler.removeCallbacks(update)
            hide()
        }
    }

    private val active = LinkedHashMap<MediaSession.Token, Session>()

    /** Android shouldn't sleep then. */
    var isPlaying = false
        private set

    init {
        // Everything else works without this.
        try {
            val sessions = getSessions()
            sessions.addOnActiveSessionsChangedListener({ update(it.orEmpty()) }, null, handler)
            update(sessions.getActiveSessions(null))
        } catch (e: Exception) {
            log("can't find out what apps play: ${e.stackTraceToString()}")
        }
    }

    /** The desktop gets one player for each app, which is what Android considers the most important one. */
    private fun update(controllers: List<MediaController>) {
        val wanted = controllers.distinctBy { it.packageName }.associateBy { it.sessionToken }
        (active.keys - wanted.keys).forEach { active.remove(it)?.end() }
        for ((token, controller) in wanted) {
            if (token !in active) Session(controller).also { active[token] = it }.start()
        }
        playingChanged()
    }

    private fun playingChanged() {
        val isPlaying = active.values.any { it.isPlaying }
        if (isPlaying == this.isPlaying) return
        this.isPlaying = isPlaying
        onPlaying(isPlaying)
    }

    fun tellAll() = active.values.forEach { it.tellAll() }

    fun control(packageName: String, control: Control, position: Long) {
        val controls = active.values.find { it.packageName == packageName }?.controller?.transportControls ?: return
        when (control) {
            Control.PLAY -> controls.play()
            Control.PAUSE -> controls.pause()
            Control.STOP -> controls.stop()
            Control.NEXT -> controls.skipToNext()
            Control.PREVIOUS -> controls.skipToPrevious()
            Control.SEEK -> controls.seekTo(position)
        }
    }

    private companion object {
        const val DELAY_MS = 100L
        const val QUALITY = 90
        val PICTURES = listOf(MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_ALBUM_ART, MediaMetadata.METADATA_KEY_DISPLAY_ICON)

        fun MediaMetadata?.text(key: String) = this?.getText(key)?.toString()?.trim().orEmpty()

        /** Android has already made it small. */
        fun pictureOf(metadata: MediaMetadata): Bitmap? = PICTURES.firstNotNullOfOrNull(metadata::getBitmap)

        fun compress(picture: Bitmap): ByteArray =
            ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, QUALITY, it) }.toByteArray()
    }
}
