// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.test;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.RemoteInput;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.drawable.Icon;
import android.os.Bundle;
import android.util.Log;

/** Pretends that a message arrived, from the "title" with the "text", and logs what is done with its notification. */
public class Chat extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        String title = intent.getStringExtra("title");
        if ("read".equals(intent.getAction())) {
            Log.i("apklander-test", "read " + title);
            manager.cancel(title, 1);
            return;
        }
        Bundle reply = RemoteInput.getResultsFromIntent(intent);
        if (reply != null) {
            Log.i("apklander-test", "reply to " + title + ": " + reply.getCharSequence("reply"));
            manager.cancel(title, 1);
            return;
        }

        manager.createNotificationChannel(new NotificationChannel("chat", "Chat", NotificationManager.IMPORTANCE_HIGH));
        Bitmap picture = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888);
        picture.eraseColor(Color.rgb(200, 30, 90));
        int once = PendingIntent.FLAG_UPDATE_CURRENT;
        Intent chat = new Intent(context, Main.class).putExtra("title", title).setAction(title);
        Intent answer = new Intent(context, Chat.class).putExtra("title", title);
        manager.notify(title, 1, new Notification.Builder(context, "chat")
            .setSmallIcon(android.R.drawable.ic_dialog_email)
            .setLargeIcon(Icon.createWithBitmap(picture))
            .setCategory(Notification.CATEGORY_MESSAGE)
            .setContentTitle(title)
            .setContentText(intent.getStringExtra("text"))
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, 0, chat, once | PendingIntent.FLAG_IMMUTABLE))
            .addAction(new Notification.Action.Builder(null, "Reply",
                PendingIntent.getBroadcast(context, title.hashCode(), answer, once | PendingIntent.FLAG_MUTABLE))
                .addRemoteInput(new RemoteInput.Builder("reply").setLabel("Message").build()).build())
            .addAction(new Notification.Action.Builder(null, "Mark as read",
                PendingIntent.getBroadcast(context, 0, new Intent(answer).setAction("read"), once | PendingIntent.FLAG_IMMUTABLE)).build())
            .build());
    }
}
