package dev.xen.probe;

import android.os.Bundle;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.widget.EditText;
import dev.xen.ui.XenActivity;
import java.util.List;

public final class ProbeActivity extends XenActivity {
    static { System.loadLibrary("xen_device_probe"); }
    private final ProbeInput input = new ProbeInput();
    private int imeAnimations;

    private void reportKeyboard(View decor) {
        WindowInsets insets = decor.getRootWindowInsets();
        if (insets == null) return;
        View focus = getCurrentFocus();
        int type = focus instanceof EditText ? ((EditText) focus).getInputType() : 0;
        Log.i("XenProbe", "XenProbe {\"op\":\"ime_window\",\"visible\":"
                + insets.isVisible(WindowInsets.Type.ime()) + ",\"moving\":" + (imeAnimations != 0)
                + ",\"type\":" + type + "}");
    }

    @Override protected void onCreate(Bundle state) {
        // Bound each trace without clearing logcat or relying on a recycled PID.
        int run = getIntent().getIntExtra("run", 0);
        Log.i("XenProbe", "XenProbe {\"op\":\"create\",\"run\":" + run + "}");
        super.onCreate(state);
        input.register(this);
        View decor = getWindow().getDecorView();
        // Layout already reflects an animation's end state at its start.
        // On R cancelled animations may not receive onEnd, unlike S and later.
        if (android.os.Build.VERSION.SDK_INT >= 31) {
            // Observe the content, never replace the bridge's decor callback.
            View content = findViewById(android.R.id.content);
            content.setWindowInsetsAnimationCallback(new WindowInsetsAnimation.Callback(
                    WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                @Override public void onPrepare(WindowInsetsAnimation animation) {
                    if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                        imeAnimations++;
                        reportKeyboard(decor);
                    }
                }

                @Override public WindowInsets onProgress(WindowInsets insets,
                        List<WindowInsetsAnimation> running) {
                    return insets;
                }

                @Override public void onEnd(WindowInsetsAnimation animation) {
                    if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                        imeAnimations--;
                        reportKeyboard(decor);
                    }
                }
            });
        }
        decor.getViewTreeObserver().addOnGlobalLayoutListener(() -> {
            reportKeyboard(decor);
            View view = getCurrentFocus();
            if (!(view instanceof EditText) || view.getWidth() == 0) return;
            int[] p = new int[2];
            view.getLocationInWindow(p);
            Log.i("XenProbe", "XenProbe {\"op\":\"field\",\"rect\":[" + p[0] + "," + p[1]
                    + "," + view.getWidth() + "," + view.getHeight() + "],\"type\":"
                    + ((EditText) view).getInputType() + ",\"seen\":" + (view.getAlpha() > 0) + "}");
        });
    }

    @Override protected void onPause() {
        Log.i("XenProbe", "XenProbe {\"op\":\"pause\"}");
        super.onPause();
    }

    @Override protected void onResume() {
        Log.i("XenProbe", "XenProbe {\"op\":\"resume\"}");
        super.onResume();
    }

    @Override public boolean onKeyDown(int code, KeyEvent event) {
        if (code == KeyEvent.KEYCODE_F5 || code == KeyEvent.KEYCODE_F7 || code == KeyEvent.KEYCODE_F4) {
            Log.i("XenProbe", "XenProbe {\"op\":\"activity_key\",\"code\":" + code + "}");
        }
        return super.onKeyDown(code, event);
    }

    @Override public void onBackPressed() {
        Log.i("XenProbe", "XenProbe {\"op\":\"activity_back\"}");
        super.onBackPressed();
    }

    @Override protected void onDestroy() {
        unregisterReceiver(input);
        super.onDestroy();
        Log.i("XenProbe", "XenProbe {\"op\":\"destroy\"}");
    }
}
