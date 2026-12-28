package dev.xen.probe;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.hardware.input.InputManager;
import android.os.Build;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.widget.EditText;
import java.lang.reflect.Method;
import java.util.function.Consumer;

/** Android 11's input CLI has no chords or multi-pointer gestures. Inject through
 * the OS dispatcher into this app's own focused window, never directly into XEN. */
final class ProbeInput extends BroadcastReceiver {
    private final Consumer<InputEvent> send;

    ProbeInput() {
        Instrumentation input = new Instrumentation();
        send = event -> {
            if (event instanceof KeyEvent) input.sendKeySync((KeyEvent) event);
            else input.sendPointerSync((MotionEvent) event);
        };
    }

    // Shell only. Instrumentation.sendPointerSync targets the caller's own
    // UID, i.e. shell rather than the test activity. Use the same OS service
    // with an explicit target. Never retry as an untargeted injection.
    private ProbeInput(int uid) throws ReflectiveOperationException {
        if (uid <= 0) throw new IllegalArgumentException();
        Class<?> type = Class.forName("android.hardware.input.InputManagerGlobal");
        Object manager = type.getMethod("getInstance").invoke(null);
        Method inject = type.getMethod("injectInputEvent", InputEvent.class, int.class, int.class);
        int mode = InputManager.class.getField("INJECT_INPUT_EVENT_MODE_WAIT_FOR_FINISH").getInt(null);
        send = event -> {
            try {
                if (!Boolean.TRUE.equals(inject.invoke(manager, event, mode, uid))) {
                    throw new IllegalStateException();
                }
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException(error);
            }
        };
    }

    public static void main(String[] args) {
        try {
            if (Looper.myLooper() == null) Looper.prepare();
            ProbeInput probe = new ProbeInput(Integer.parseInt(args[0]));
            Intent command = new Intent();
            for (int i = 1; i < args.length; i += 2) {
                command.putExtra(args[i], Integer.parseInt(args[i + 1]));
            }
            probe.inject(command);
            System.out.println("injected");
        } catch (ReflectiveOperationException | RuntimeException error) {
            System.out.println("injection_error " + error.getClass().getSimpleName());
        }
    }

    void register(Activity activity) {
        IntentFilter filter = new IntentFilter("dev.xen.probe.INJECT");
        String permission = android.Manifest.permission.DUMP;
        if (Build.VERSION.SDK_INT >= 33) {
            activity.registerReceiver(this, filter, permission, null, Context.RECEIVER_EXPORTED);
        } else {
            activity.registerReceiver(this, filter, permission, null);
        }
    }

    @Override public void onReceive(Context context, Intent command) {
        Activity activity = (Activity) context;
        if (!activity.hasWindowFocus() || activity.getCurrentFocus() instanceof EditText) return;
        PendingResult result = goAsync();
        new Thread(() -> {
            try {
                inject(command);
                result.setResultCode(Activity.RESULT_OK);
            } catch (RuntimeException error) {
                Log.i("XenProbe", "XenProbe {\"op\":\"injection_error\",\"kind\":\""
                        + error.getClass().getSimpleName() + "\"}");
            } finally {
                result.finish();
            }
        }, "probe-input").start();
    }

    private void inject(Intent command) {
        if (command.hasExtra("chord")) {
            chord(command.getIntExtra("chord", 0));
        } else if (command.hasExtra("fling")) {
            fling(command.getIntExtra("fling", 0), command.getIntExtra("start", 0),
                    command.getIntExtra("end", 0));
            if (command.hasExtra("tap")) {
                // While what was thrown still glides: a process of its own would come too late.
                SystemClock.sleep(200);
                int x = command.getIntExtra("tap", 0), y = command.getIntExtra("at", 0);
                long down = SystemClock.uptimeMillis();
                touch(down, MotionEvent.ACTION_DOWN, x, y, 0, 0);
                SystemClock.sleep(40);
                touch(down, MotionEvent.ACTION_UP, x, y, 0, 0);
            }
        } else {
            multiTouch(command.getIntExtra("left", 0), command.getIntExtra("right", 0),
                    command.getIntExtra("y", 0), command.getIntExtra("other", 0));
        }
    }

    private void key(int action, int code, int meta, long down) {
        send.accept(new KeyEvent(down, SystemClock.uptimeMillis(), action, code, 0, meta,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD));
    }

    private void chord(int code) {
        int side;
        switch (code) {
            case KeyEvent.KEYCODE_SHIFT_LEFT: side = KeyEvent.META_SHIFT_LEFT_ON; break;
            case KeyEvent.KEYCODE_SHIFT_RIGHT: side = KeyEvent.META_SHIFT_RIGHT_ON; break;
            case KeyEvent.KEYCODE_CTRL_LEFT: side = KeyEvent.META_CTRL_LEFT_ON; break;
            case KeyEvent.KEYCODE_CTRL_RIGHT: side = KeyEvent.META_CTRL_RIGHT_ON; break;
            case KeyEvent.KEYCODE_ALT_LEFT: side = KeyEvent.META_ALT_LEFT_ON; break;
            case KeyEvent.KEYCODE_ALT_RIGHT: side = KeyEvent.META_ALT_RIGHT_ON; break;
            case KeyEvent.KEYCODE_CAPS_LOCK: side = KeyEvent.META_CAPS_LOCK_ON; break;
            case KeyEvent.KEYCODE_NUM_LOCK: side = KeyEvent.META_NUM_LOCK_ON; break;
            case KeyEvent.KEYCODE_SCROLL_LOCK: side = KeyEvent.META_SCROLL_LOCK_ON; break;
            default: throw new IllegalArgumentException();
        }
        int meta = KeyEvent.normalizeMetaState(side);
        long down = SystemClock.uptimeMillis();
        key(KeyEvent.ACTION_DOWN, code, meta, down);
        try {
            // Ctrl+A and Alt+A have no Unicode mapping on the API 30 virtual keyboard.
            int other = (meta & (KeyEvent.META_CTRL_ON | KeyEvent.META_ALT_ON)) == 0
                    ? KeyEvent.KEYCODE_A : KeyEvent.KEYCODE_DPAD_RIGHT;
            key(KeyEvent.ACTION_DOWN, other, meta, down);
            key(KeyEvent.ACTION_UP, other, meta, down);
        } finally {
            key(KeyEvent.ACTION_UP, code, 0, down);
        }
    }

    private void fling(int x, int start, int end) {
        // The shell's blocking swipe may leave an 80+ ms pause before Up, which
        // intentionally suppresses momentum. Replay an explicitly timed contact.
        long down = SystemClock.uptimeMillis() - 112;
        int[] actions = {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE,
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP};
        int[] times = {0, 52, 104, 112};
        int[] ys = {start, (start + end) / 2, end, end};
        for (int i = 0; i < actions.length; ++i) {
            MotionEvent event = MotionEvent.obtain(down, down + times[i], actions[i], x, ys[i], 0);
            event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
            try {
                send.accept(event);
            } finally {
                event.recycle();
            }
        }
    }

    private void multiTouch(int left, int right, int y, int other) {
        long down = SystemClock.uptimeMillis();
        int second = 1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT;
        touch(down, MotionEvent.ACTION_DOWN, left, y, 0, 0);
        touch(down, MotionEvent.ACTION_POINTER_DOWN | second, left, y, right, other);
        touch(down, MotionEvent.ACTION_MOVE, (left + right) / 2, y, left, other);
        touch(down, MotionEvent.ACTION_POINTER_UP | second, (left + right) / 2, y, left, other);
        touch(down, MotionEvent.ACTION_MOVE, right, y, 0, 0);
        touch(down, MotionEvent.ACTION_UP, right, y, 0, 0);
    }

    private void touch(long down, int action, int x, int y, int x2, int y2) {
        int count = y2 == 0 ? 1 : 2;
        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[count];
        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[count];
        for (int i = 0; i < count; ++i) {
            props[i] = new MotionEvent.PointerProperties();
            props[i].id = i == 0 ? 4 : 9;
            props[i].toolType = MotionEvent.TOOL_TYPE_FINGER;
            coords[i] = new MotionEvent.PointerCoords();
            coords[i].x = i == 0 ? x : x2;
            coords[i].y = i == 0 ? y : y2;
            coords[i].pressure = 1;
            coords[i].size = 1;
        }
        MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, count,
                props, coords, 0, 0, 1, 1, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
        try {
            send.accept(event);
        } finally {
            event.recycle();
        }
    }
}
