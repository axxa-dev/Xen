package dev.xen.probe;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.inputmethodservice.InputMethodService;
import android.os.Build;
import android.text.InputType;
import android.os.SystemClock;
import android.util.Base64;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.widget.TextView;
import java.nio.charset.StandardCharsets;

/** A test-only keyboard. Never fetch any user text or send input to another app. */
public final class ProbeIme extends InputMethodService {
    private InputConnection previous;

    private final BroadcastReceiver receiver = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            EditorInfo info = getCurrentInputEditorInfo();
            InputConnection connection = getCurrentInputConnection();
            boolean ok = info != null && getPackageName().equals(info.packageName)
                    && info.inputType != 0 && connection != null && send(connection, intent);
            setResultCode(ok ? Activity.RESULT_OK : Activity.RESULT_CANCELED);
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        // Accept commands from adb shell (DUMP), not from ordinary apps.
        IntentFilter filter = new IntentFilter("dev.xen.probe.INPUT");
        String permission = android.Manifest.permission.DUMP;
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(receiver, filter, permission, null, Context.RECEIVER_EXPORTED);
        } else {
            registerReceiver(receiver, filter, permission, null);
        }
    }

    @Override public void onDestroy() {
        unregisterReceiver(receiver);
        super.onDestroy();
    }

    @Override public boolean onEvaluateInputViewShown() { return true; }
    @Override public boolean onEvaluateFullscreenMode() { return false; }

    @Override public View onCreateInputView() {
        TextView view = new TextView(this);
        view.setText("XEN  /  Test input connection");
        view.setTextSize(16);
        view.setPadding(36, 36, 36, 36);
        return view;
    }

    @Override public void onStartInput(EditorInfo info, boolean restarting) {
        super.onStartInput(info, restarting);
        if (getPackageName().equals(info.packageName) && info.inputType != 0) {
            Log.i("XenProbe", "XenProbe {\"op\":\"ime_start\",\"type\":" + info.inputType
                    + ",\"options\":" + info.imeOptions + ",\"restart\":" + restarting + "}");
        }
    }

    @Override public void onUpdateSelection(int oldA, int oldB, int a, int b, int from, int to) {
        super.onUpdateSelection(oldA, oldB, a, b, from, to);
        EditorInfo info = getCurrentInputEditorInfo();
        if (info != null && getPackageName().equals(info.packageName) && info.inputType != 0
                && (info.inputType & InputType.TYPE_MASK_VARIATION) != InputType.TYPE_TEXT_VARIATION_PASSWORD) {
            Log.i("XenProbe", "XenProbe {\"op\":\"update_selection\",\"selection\":[" + a + "," + b
                    + "],\"composition\":[" + from + "," + to + "]}");
        }
    }

    private boolean send(InputConnection ic, Intent command) {
        String op = command.getStringExtra("op");
        if (op == null) return false;
        int a = command.getIntExtra("a", 0);
        int b = command.getIntExtra("b", 0);
        switch (op) {
            case "remember": previous = ic; return true;
            case "late":
                if (previous == null || previous == ic) return false;
                boolean accepted = previous.commitText("late-edit", 1);
                previous = null;
                Log.i("XenProbe", "XenProbe {\"op\":\"late\",\"accepted\":" + accepted + "}");
                return true;
            case "compose":
            case "commit":
                String encoded = command.getStringExtra("data");
                String text = encoded == null ? "" : new String(
                        Base64.decode(encoded, Base64.NO_WRAP), StandardCharsets.UTF_8);
                return op.equals("compose") ? ic.setComposingText(text, 1) : ic.commitText(text, 1);
            case "finish": return ic.finishComposingText();
            case "delete": return ic.deleteSurroundingText(a, b);
            case "select": return ic.setSelection(a, b);
            case "action": return ic.performEditorAction(a);
            case "key":
                long now = SystemClock.uptimeMillis();
                KeyEvent down = new KeyEvent(now, now, KeyEvent.ACTION_DOWN, a, 0, b);
                boolean pressed = ic.sendKeyEvent(down);
                return ic.sendKeyEvent(KeyEvent.changeAction(down, KeyEvent.ACTION_UP)) && pressed;
            case "hide": requestHideSelf(0); return true;
            default: return false;
        }
    }
}
