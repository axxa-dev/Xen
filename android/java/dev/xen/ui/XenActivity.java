package dev.xen.ui;

import android.app.NativeActivity;
import android.graphics.Color;
import android.os.Bundle;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.util.List;

/** A NativeActivity with a real Android editor above the focused Xen field.
 * The input connection, composing spans, selection handles, hardware keyboard,
 * magnifier, accessibility and clipboard actions all use one Editable. */
public class XenActivity extends NativeActivity {
    private Field field;
    private FrameLayout overlay;
    private long session;
    private boolean imeVisible;
    private int imeAnimations;
    private static native void edited(long session, String value, int anchor, int cursor,
                                      int from, int to, int action);
    private static native void back(long window);
    private long backWindow;
    private Runnable removeBack;

    // Let the IME handle Back first. Only the active Xen surface may consume
    // the next completed gesture; cancelled gestures never reach the scene.
    public final void xenBack(long window) {
        runOnUiThread(() -> {
            if (isDestroyed() || isFinishing()) return;
            clearBack();
            backWindow = window;
            if (window != 0 && android.os.Build.VERSION.SDK_INT >= 33) {
                android.window.OnBackInvokedCallback callback = () -> {
                    if (backWindow == window) back(window);
                };
                getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                        android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
                removeBack = () -> getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(callback);
            }
        });
    }
    private void clearBack() {
        backWindow = 0;
        if (removeBack != null) removeBack.run();
        removeBack = null;
    }
    @SuppressWarnings("deprecation")
    @Override public void onBackPressed() {
        if (backWindow != 0) back(backWindow);
        else super.onBackPressed();
    }
    public final void xenFinish() {
        runOnUiThread(() -> {
            if (!isDestroyed() && !isFinishing()) finish();
        });
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        overlay = new FrameLayout(this);
        addContentView(overlay, new FrameLayout.LayoutParams(-1, -1));
        View decor = getWindow().getDecorView();
        // A show animation can briefly report hidden insets before finishing
        // visible. Keep resizing on every layout, but only dismiss on a real
        // hide. R can cancel after onPrepare without the matching onEnd.
        if (android.os.Build.VERSION.SDK_INT >= 31) {
            decor.setWindowInsetsAnimationCallback(new WindowInsetsAnimation.Callback(
                    WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                @Override public void onPrepare(WindowInsetsAnimation animation) {
                    if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) imeAnimations++;
                }

                @Override public WindowInsets onProgress(WindowInsets insets,
                        List<WindowInsetsAnimation> running) {
                    return insets;
                }

                @Override public void onEnd(WindowInsetsAnimation animation) {
                    // onEnd also fires on cancellation, just before a replacement
                    // animation can start. Re-read insets on the next layout.
                    if ((animation.getTypeMask() & WindowInsets.Type.ime()) == 0) return;
                    if (--imeAnimations == 0) decor.requestApplyInsets();
                }
            });
        }
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            // Some IMEs keep reporting their old bounds after the input client
            // has gone away. Only a live editor can reserve keyboard space.
            boolean visible = field != null && insets.isVisible(WindowInsets.Type.ime());
            if (imeAnimations == 0) {
                if (imeVisible && !visible && field != null && field.hasWindowFocus()) field.send(3);
                imeVisible = visible;
            }
            int types = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
            if (visible) types |= WindowInsets.Type.ime();
            android.graphics.Insets edges = insets.getInsets(types);
            // Resize both layers together, exactly once, in physical pixels.
            view.setPadding(edges.left, edges.top, edges.right, edges.bottom);
            return WindowInsets.CONSUMED;
        });
        decor.requestApplyInsets();
    }

    private void close(boolean hide) {
        session = 0;
        if (field == null) return;
        if (hide) getSystemService(InputMethodManager.class).hideSoftInputFromWindow(field.getWindowToken(), 0);
        field.removeCallbacks(field.publish);
        overlay.removeView(field);
        field = null;
        if (hide) {
            imeVisible = false;
            View decor = getWindow().getDecorView();
            if (decor.hasWindowFocus() && decor.getWindowInsetsController() != null) {
                decor.getWindowInsetsController().hide(WindowInsets.Type.ime());
            }
            decor.requestApplyInsets();
        }
    }

    @Override protected void onDestroy() {
        clearBack();
        close(false);
        super.onDestroy();
    }

    // Called from the native render thread. A geometry-only update never
    // replaces the Editable, restarts input or reopens a dismissed keyboard.
    public final void xenEditor(long id, long owner, String initial, int anchor, int cursor, int kind,
                                boolean painted, int x, int y, int width, int height, int size, int ink, int fill) {
        runOnUiThread(() -> {
            if (isDestroyed() || isFinishing()) return;
            if (id == 0) { close(true); return; }
            boolean fresh = field == null || field.owner != owner || field.kind != kind || field.painted != painted;
            Field previous = field;
            if (fresh) {
                // Removing the focused EditText first leaves Android without an
                // input client. Its delayed IME hide can dismiss the next field.
                session = 0;
                if (previous != null) {
                    previous.removeCallbacks(previous.publish);
                    previous.setAlpha(0f);
                }
                field = new Field(owner, kind, painted);
                overlay.addView(field);
                getWindow().getDecorView().requestApplyInsets();
            }
            if (session != id) {
                // A local cursor move or draft change starts a new revision, not
                // a new InputConnection. Don't echo the update to the old client.
                field.removeCallbacks(field.publish);
                session = 0;
                Editable value = field.getText();
                BaseInputConnection.removeComposingSpans(value);
                if (!initial.contentEquals(value)) value.replace(0, value.length(), initial);
                int len = value.length();
                field.setSelection(Math.max(0, Math.min(anchor, len)), Math.max(0, Math.min(cursor, len)));
                field.id = id;
                session = id;
            }
            FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(width, height, Gravity.TOP | Gravity.LEFT);
            // Xen positions are absolute surface pixels. The overlay already
            // starts inside the inset content view, so do not add them twice.
            int[] origin = new int[2];
            overlay.getLocationInWindow(origin);
            params.leftMargin = x - origin[0];
            params.topMargin = y - origin[1];
            field.setLayoutParams(params);
            field.setTextSize(TypedValue.COMPLEX_UNIT_PX, size);
            field.setTextColor(ink | Color.BLACK);
            field.setBackgroundColor(fill | Color.BLACK);
            if (fresh) {
                field.requestFocus();
                Field focused = field;
                focused.post(() -> {
                    if (field == focused && focused.hasFocus()) getSystemService(InputMethodManager.class).showSoftInput(focused, 0);
                    if (previous != null) overlay.removeView(previous);
                });
            }
        });
    }

    private final class Field extends EditText {
        private static final int DRAFT = 9, DIRECT = 10;
        private final int kind;
        private final boolean painted;
        private final long owner;
        private long id;
        private final Runnable publish = () -> send(0);
        Field(long owner, int kind, boolean painted) {
            super(XenActivity.this);
            this.owner = owner;
            this.kind = kind;
            this.painted = painted;
            if (painted) {
                // Input connection at the consumer-painted caret, not a second text box.
                setAlpha(0f);
                setCursorVisible(false);
            }
            // The engine has no autofill contract: no field, a password least of all, is offered to an
            // autofill service or a password manager until an application can say what a field is for.
            setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
            setSaveEnabled(false);
            setPadding(0, 0, 0, 0);
            setSingleLine(kind != 2);
            int type = InputType.TYPE_CLASS_TEXT;
            int action = EditorInfo.IME_ACTION_DONE;
            switch (kind) {
                case 2: type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE; action = EditorInfo.IME_ACTION_NONE; break;
                case 3:
                    type |= InputType.TYPE_TEXT_VARIATION_PASSWORD | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                    action |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
                    break;
                case 4: action = EditorInfo.IME_ACTION_SEARCH; break;
                case 5: type |= InputType.TYPE_TEXT_VARIATION_URI; break;
                case 6: type |= InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS; break;
                case 7: type = InputType.TYPE_CLASS_NUMBER; break;
                case 8: type = InputType.TYPE_CLASS_PHONE; break;
                case DRAFT:
                    type |= InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
                    action = EditorInfo.IME_ACTION_SEND;
                    break;
                case DIRECT:
                    type |= InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
                    action |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
                    break;
            }
            setInputType(type);
            // Android cuts what a field of one line holds at 5000 letters and says nothing. How much a field takes is
            // the application's to say.
            setFilters(new InputFilter[0]);
            // The application breaks the lines of what it paints. This one is as wide as its caret.
            if (painted) setHorizontallyScrolling(true);
            setImeOptions(action | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN);
            setOnEditorActionListener((view, code, event) -> {
                if (kind == 2) return false;
                if (event == null || (event.getAction() == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0)) {
                    if (kind == DIRECT) direct("\r"); else send(1);
                }
                return true;
            });
            if (kind == DIRECT) return;
            addTextChangedListener(new TextWatcher() {
                public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
                public void onTextChanged(CharSequence s, int start, int before, int count) {}
                public void afterTextChanged(Editable s) { schedule(); }
            });
        }
        @Override public boolean onTouchEvent(android.view.MotionEvent event) {
            return !painted && super.onTouchEvent(event);
        }
        private boolean direct(String data) {
            if (this != field || id != session) return false;
            if (!data.isEmpty()) edited(id, data, 0, 0, -1, -1, 2);
            return true;
        }
        @Override public boolean onKeyDown(int code, KeyEvent event) {
            if (kind == DRAFT && code == KeyEvent.KEYCODE_ENTER && event.isShiftPressed()) {
                getText().replace(Math.min(getSelectionStart(), getSelectionEnd()),
                        Math.max(getSelectionStart(), getSelectionEnd()), "\n");
                return true;
            }
            if (kind != DIRECT) return super.onKeyDown(code, event);
            switch (code) {
                case KeyEvent.KEYCODE_ENTER: case KeyEvent.KEYCODE_NUMPAD_ENTER: return direct("\r");
                case KeyEvent.KEYCODE_DEL: return direct("\177");
                case KeyEvent.KEYCODE_FORWARD_DEL: return direct("\033[3~");
                case KeyEvent.KEYCODE_ESCAPE: return direct("\033");
                case KeyEvent.KEYCODE_TAB: return direct("\t");
                case KeyEvent.KEYCODE_DPAD_UP: return direct("\033[A");
                case KeyEvent.KEYCODE_DPAD_DOWN: return direct("\033[B");
                case KeyEvent.KEYCODE_DPAD_RIGHT: return direct("\033[C");
                case KeyEvent.KEYCODE_DPAD_LEFT: return direct("\033[D");
                default:
                    int c = event.getUnicodeChar(event.isShiftPressed() ? KeyEvent.META_SHIFT_ON : 0);
                    if (c <= 0 || !Character.isValidCodePoint(c)) return false;
                    if (event.isCtrlPressed() && c < 128) c &= 31;
                    return direct((event.isAltPressed() ? "\033" : "") + new String(Character.toChars(c)));
            }
        }
        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            InputConnection base = super.onCreateInputConnection(info);
            if (kind != DIRECT || base == null) return base;
            return new InputConnectionWrapper(base, false) {
                private String pending = "";
                @Override public boolean commitText(CharSequence text, int cursor) {
                    pending = "";
                    return direct(text.toString().replace('\n', '\r'));
                }
                @Override public boolean setComposingText(CharSequence text, int cursor) {
                    pending = text.toString();
                    return true;
                }
                @Override public boolean commitText(CharSequence text, int cursor, android.view.inputmethod.TextAttribute attrs) {
                    return commitText(text, cursor);
                }
                @Override public boolean setComposingText(CharSequence text, int cursor, android.view.inputmethod.TextAttribute attrs) {
                    return setComposingText(text, cursor);
                }
                @Override public boolean finishComposingText() { return commitText(pending, 1); }
                @Override public boolean deleteSurroundingText(int before, int after) {
                    if (before < 0 || after < 0 || before > 4096 || after > 4096) return false;
                    StringBuilder keys = new StringBuilder();
                    for (int i = 0; i < before; i++) keys.append('\177');
                    for (int i = 0; i < after; i++) keys.append("\033[3~");
                    return direct(keys.toString());
                }
                @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                    return deleteSurroundingText(before, after);
                }
                @Override public boolean sendKeyEvent(KeyEvent event) {
                    return event.getAction() != KeyEvent.ACTION_DOWN || onKeyDown(event.getKeyCode(), event);
                }
            };
        }
        private void schedule() {
            if (kind == DIRECT || this != field || id != session || id == 0) return;
            removeCallbacks(publish);
            post(publish);
        }
        @Override protected void onSelectionChanged(int start, int end) {
            super.onSelectionChanged(start, end);
            schedule();
        }
        @Override public void onEndBatchEdit() {
            super.onEndBatchEdit();
            schedule();
        }
        private void send(int action) {
            if (this != field || id != session) return;
            removeCallbacks(publish);
            Editable value = getText();
            edited(id, value.toString(), getSelectionStart(), getSelectionEnd(),
                   BaseInputConnection.getComposingSpanStart(value), BaseInputConnection.getComposingSpanEnd(value), action);
        }
    }
}
