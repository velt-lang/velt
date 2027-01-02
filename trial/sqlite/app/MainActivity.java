package com.velt.trial;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;

/** Starts the Velt library on a thread of its own, with the app's folder, and says how it ended. */
public class MainActivity extends Activity {
    static {
        System.loadLibrary("app");
        System.loadLibrary("glue");
    }

    static native int run(String dir, boolean noTmpdir);

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        String dir = getFilesDir().getAbsolutePath();
        boolean bare = getIntent().getBooleanExtra("bare", false);
        new Thread(() -> Log.i("velt-trial", "ENDED " + run(dir, bare))).start();
    }
}
