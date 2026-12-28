// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.drazere.apklander.test;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.widget.TextView;
import java.io.File;
import java.nio.file.Files;

/** Shows and logs which processor its native code was made for, and what is in its expansion file. */
public class Main extends Activity {
    static native String processor();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        System.loadLibrary("test");
        String text = "native code for " + processor() + ", expansion: " + expansion();
        Log.i("apklander-test", getPackageName() + ": " + text);
        TextView view = new TextView(this);
        view.setText(text);
        view.setTextSize(24);
        setContentView(view);
    }

    private String expansion() {
        try {
            return new String(Files.readAllBytes(new File(getObbDir(), "main.1." + getPackageName() + ".obb").toPath())).trim();
        } catch (Exception e) {
            return "none";
        }
    }
}
