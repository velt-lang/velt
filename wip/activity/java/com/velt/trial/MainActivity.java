package com.velt.trial;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.MotionEvent;
import android.view.View;

/** One colour, which a Velt library gives; a touch goes in, and a new colour comes back. */
public class MainActivity extends Activity {
    static {
        System.loadLibrary("app");
    }

    private static final Handler FIRST = new Handler(Looper.getMainLooper());
    private static final Runnable TURN = MainActivity::turn;
    private static View shown;
    private static boolean started;

    static native int start();

    /** Runs what is ready: the milliseconds to the next time, -1 for none. */
    static native long runReady();

    static native void touch(float x, float y);

    /** Velt has something to run: called from any of its threads. */
    static void wake() {
        FIRST.post(TURN);
    }

    /** The library's call back, on the first thread. */
    static void colour(int argb) {
        Log.i("velt-trial", String.format("colour %08x view %b", argb, shown != null));
        if (shown != null) {
            shown.setBackgroundColor(argb);
        }
    }

    private static void turn() {
        long ms = runReady();
        FIRST.removeCallbacks(TURN);
        if (ms >= 0) {
            FIRST.postDelayed(TURN, ms);
        }
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        View view = new View(this);
        view.setOnTouchListener((v, e) -> {
            if (e.getAction() == MotionEvent.ACTION_DOWN) {
                touch(e.getX(), e.getY());
                turn();
            }
            return true;
        });
        setContentView(view);
        shown = view;
        // Once in the process: an activity that is made again finds the library running.
        if (!started) {
            started = true;
            Log.i("velt-trial", "start " + start());
        }
        Log.i("velt-trial", "created");
        touch(-1, -1);
        turn();
    }

    @Override
    protected void onDestroy() {
        if (isFinishing()) {
            Log.i("velt-trial", "finishing");
        }
        shown = null;
        Log.i("velt-trial", "destroyed");
        super.onDestroy();
    }
}
