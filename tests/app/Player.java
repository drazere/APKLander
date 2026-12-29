// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.test;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.IBinder;
import android.os.SystemClock;

/** Pretends to play music, without a sound. */
public class Player extends Service {
    private static final String[] SONGS = {"First", "Second"};

    private MediaSession session;
    private int song;

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        if (session != null) return START_NOT_STICKY;
        session = new MediaSession(this, "test");
        session.setCallback(new MediaSession.Callback() {
            @Override
            public void onPlay() {
                show(PlaybackState.STATE_PLAYING, position());
            }

            @Override
            public void onPause() {
                show(PlaybackState.STATE_PAUSED, position());
            }

            @Override
            public void onSeekTo(long position) {
                show(session.getController().getPlaybackState().getState(), position);
            }

            @Override
            public void onSkipToNext() {
                song++;
                play();
            }

            @Override
            public void onStop() {
                session.release();
                stopSelf();
            }
        });
        session.setActive(true);
        getSystemService(NotificationManager.class)
            .createNotificationChannel(new NotificationChannel("music", "Music", NotificationManager.IMPORTANCE_LOW));
        startForeground(2, new Notification.Builder(this, "music")
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()))
            .build());
        play();
        return START_NOT_STICKY;
    }

    private void play() {
        Bitmap cover = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888);
        cover.eraseColor(Color.rgb(200, 30, 90 * song));
        session.setMetadata(new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, SONGS[song])
            .putString(MediaMetadata.METADATA_KEY_ARTIST, "Ada & Bob")
            .putLong(MediaMetadata.METADATA_KEY_DURATION, 600_000)
            .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover)
            .build());
        show(PlaybackState.STATE_PLAYING, 0);
    }

    private void show(int state, long position) {
        long next = song + 1 < SONGS.length ? PlaybackState.ACTION_SKIP_TO_NEXT : 0;
        session.setPlaybackState(new PlaybackState.Builder()
            .setState(state, position, state == PlaybackState.STATE_PLAYING ? 1 : 0)
            .setActions(PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_SEEK_TO | next)
            .build());
    }

    private long position() {
        PlaybackState state = session.getController().getPlaybackState();
        long since = SystemClock.elapsedRealtime() - state.getLastPositionUpdateTime();
        return state.getPosition() + (long) (since * state.getPlaybackSpeed());
    }
}
