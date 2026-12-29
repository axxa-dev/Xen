"""Exercise the installed NativeActivity, InputConnection and Android input dispatcher."""
import argparse
import base64
from contextlib import ExitStack, contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shlex
import signal
import struct
import subprocess as sp
import sys
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT / 'target/android-probe'
ADB = Path.home() / 'Android/Sdk/platform-tools/adb'
PACKAGE = 'dev.xen.probe'
ACTIVITY = PACKAGE + '/.ProbeActivity'
LAB_PACKAGE = 'dev.motion.lab'
LAB_ACTIVITY = LAB_PACKAGE + '/android.app.NativeActivity'
IME = PACKAGE + '/.ProbeIme'
BACKENDS = {'software': 'Software', 'gl': 'OpenGl', 'vulkan': 'Vulkan'}
CHECKS = 'L1 L2 L3 L4 F1 F2 F3 K1 K2 K3 K4 K5 I1 I2 I3 I4 I5 I6 I7 G1 G2 G3 G4 G5 G6 G7'.split()
SERIAL = None
PHYSICAL = False
SDK = None
DEVICE_LABEL = None


class SafetyStop(Exception):
    """Stop the entire run, including further variants, without replaying input."""


def select_serial(value, physical):
    if value.startswith('@'):
        path = Path(value[1:]).resolve()
        if path.parent != (ROOT / 'target/tmp').resolve() or path.suffix != '.serial':
            raise SafetyStop('Use a .serial file under target/tmp')
        value = path.read_text(encoding='ascii').strip()
    if physical:
        # A USB serial or a fixed address:port. mDNS names are duplicates of
        # either and may re-resolve to another endpoint during a run.
        if (not re.fullmatch(r'[A-Za-z0-9]+|[0-9]{1,3}(?:\.[0-9]{1,3}){3}:[0-9]{1,5}', value)
                or value.startswith('emulator')):
            raise SafetyStop('Expected a USB serial or address:port, not an emulator or mDNS name')
    elif not re.fullmatch(r'emulator-[0-9]+', value):
        raise SafetyStop('Non-emulator devices require explicit --physical')
    return value


def require(condition, reason):
    if not condition:
        raise AssertionError(reason)


def adb_command(*args):
    if not SERIAL or select_serial(SERIAL, PHYSICAL) != SERIAL:
        raise SafetyStop('Missing or invalid target')
    if PHYSICAL and args[0] == 'emu':
        raise SafetyStop('Emulator console commands are disabled on hardware')
    return [ADB, '-s', SERIAL, *args]


def adb(*args):
    try:
        return sp.check_output(adb_command(*args), stderr=sp.PIPE, timeout=60)
    except sp.SubprocessError as error:
        # CalledProcessError/TimeoutExpired contain the serial and possibly text.
        raise SafetyStop(f'adb {args[0]} failed ({type(error).__name__})') from None


def shell(*args, activity=ACTIVITY):
    if ((args[0] == 'input' and args != ('input', 'keyevent', 'KEYCODE_WAKEUP'))
            or args[:2] in (('am', 'broadcast'), ('cmd', 'input'))
            or 'app_process' in args
            or args == ('cmd', 'statusbar', 'expand-notifications')):
        require_focus(activity)
    return adb('shell', shlex.join(map(str, args))).decode(errors='replace').strip()


def require_unlocked():
    policy = shell('dumpsys', 'window', 'policy')
    states = re.findall(r'\b(?:mShowingLockscreen|mKeyguardShowing|isKeyguardShowing)=(true|false)', policy)
    delegate = policy.partition('KeyguardServiceDelegate')[2]
    states += re.findall(r'\b(?:showing|inputRestricted)=(true|false)', delegate)
    if not states or 'true' in states:
        raise SafetyStop('Keyguard is showing or its state cannot be verified; no unlock attempted')


def activity_focused(activity=ACTIVITY):
    # Do not accept mFocusedApp: a dialog, overlay or shade may own the window. A second display that nobody uses
    # (a cast, a recording) has a line of its own, and no window.
    lines = [s.strip() for s in shell('dumpsys', 'window', 'displays').splitlines()
             if 'mCurrentFocus=' in s and not s.strip().endswith('=null')]
    package, component = activity.split('/')
    qualified = package + component if component.startswith('.') else component
    target = re.escape(package) + '/(?:' + re.escape(component) + '|' + re.escape(qualified) + ')'
    return len(lines) == 1 and bool(re.fullmatch(r'mCurrentFocus=Window\{[^}]*\s' + target + r'\}', lines[0]))


def require_focus(activity=ACTIVITY):
    if PHYSICAL:
        require_unlocked()
    if not activity_focused(activity):
        raise SafetyStop('Test activity does not own mCurrentFocus; stopped before input or capture')


def until(test, reason, timeout=10):
    deadline = time.monotonic() + timeout
    while True:
        value = test()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise AssertionError(reason)
        time.sleep(0.06)


def default_ime():
    return shell('settings', 'get', 'secure', 'default_input_method')


def enabled_imes():
    return set(shell('ime', 'list', '-s').splitlines())


# The probe reports through these two log tags. Some vendor builds silence
# application logging globally (log.tag=S); a per-tag property overrides that
# for these tags only and is reset on reboot.
LOG_TAGS = ('XenProbe', 'RustStdoutStderr')


def log_levels():
    return tuple(shell('getprop', f'log.tag.{tag}') for tag in LOG_TAGS)


def snapshot():
    return dict(default=default_ime(), enabled=enabled_imes(), log=log_levels(),
                auto=shell('settings', 'get', 'system', 'accelerometer_rotation'),
                angle=shell('settings', 'get', 'system', 'user_rotation'),
                size=shell('wm', 'size'), density=shell('wm', 'density'))


def record_settings(out, phase, state):
    # Compare complete values only in memory. Keep no keyboard identities.
    summary = dict(state, default='set' if state['default'] else 'unset',
                   enabled=len(state['enabled']), phase=phase)
    with (out / 'settings.txt').open('a') as f:
        print(json.dumps(summary, ensure_ascii=False).replace(SERIAL, '[device]'), file=f)


def record_check(out, message):
    line = ' '.join(str(message).split()).replace(SERIAL, '<nx>' if PHYSICAL else '[device]')
    print(line, flush=True)
    with (out / 'checks.txt').open('a') as f:
        print(line, file=f)


def package_present(package):
    packages = shell('pm', 'list', 'packages', '-u', package)
    return f'package:{package}' in packages.splitlines()


def select_keyboard():
    # Package manager can report success before InputMethodManager knows the service.
    until(lambda: IME in shell('ime', 'list', '-a', '-s').splitlines(),
          'Probe IME was not registered')
    if PHYSICAL:
        require_focus()
    if IME not in enabled_imes():
        shell('ime', 'enable', IME)
    if default_ime() != IME:
        if PHYSICAL:
            require_focus()
        shell('ime', 'set', IME)
    until(lambda: default_ime() == IME, 'Probe IME was not selected')


def remove_app(package):
    # Also called on an ambiguous install timeout: inspect before acting.
    if package_present(package):
        if b'Success' not in adb('uninstall', package):
            raise SafetyStop(f'Could not uninstall {package}')


def verify_restore(out, before, package, managed):
    try:
        until(lambda: snapshot() == before, 'Settings not restored')
    except AssertionError as error:
        raise SafetyStop(str(error)) from None
    finally:
        record_settings(out, 'after', snapshot())
    check = (PACKAGE, LAB_PACKAGE) if PHYSICAL else (package,)
    if managed and any(package_present(name) for name in check):
        raise SafetyStop('Test package still present')
    summary = 'default + enabled IMEs, rotation, log tags, display settings restored'
    if not any(before['log']):
        summary += '; both log tags empty'
    if managed:
        summary += '; ' + ('both test packages absent' if PHYSICAL else f'{package} absent')
    print(summary, flush=True)
    with (out / 'settings.txt').open('a') as f:
        print(summary, file=f)


def restore_keyboard(previous, enabled):
    if default_ime() != previous:
        shell('ime', 'set', previous)
    if IME not in enabled and IME in enabled_imes():
        shell('ime', 'disable', IME)


def restore_angle(rotation, angle):
    # On API 30, lock followed immediately by free can leave auto-rotation
    # disabled. Observe the requested angle before releasing the lock.
    if shell('settings', 'get', 'system', 'user_rotation') != angle:
        shell('wm', rotation, 'lock', angle)
        until(lambda: shell('settings', 'get', 'system', 'user_rotation') == angle,
              'Window manager did not restore the rotation angle')


def restore_auto(rotation):
    # Uninstalling the rotated activity can leave API 30 locked at the
    # correct angle. Release only after teardown and inspect the actual mode.
    if shell('settings', 'get', 'system', 'accelerometer_rotation') != '1':
        shell('wm', rotation, 'free')


@contextmanager
def installed_app(apk, out, package=PACKAGE):
    if apk is not None:
        digest = hashlib.sha256()
        with apk.open('rb') as binary:
            for block in iter(lambda: binary.read(1 << 20), b''):
                digest.update(block)
        (out / 'apk.sha256').write_text(f'{digest.hexdigest()}  {apk.name}\n', encoding='ascii')
        print(f'Evidence: {out.relative_to(ROOT)} SHA-256={digest.hexdigest()}', flush=True)
    existing = package_present(package)
    if PHYSICAL:
        other = LAB_PACKAGE if package == PACKAGE else PACKAGE
        if apk is None or existing or package_present(other):
            raise SafetyStop('Refusing to use or replace an existing test installation')
        # WAKEUP is a power-only operation and the only pre-launch key allowed.
        if 'mWakefulness=Awake' not in shell('dumpsys', 'power'):
            shell('input', 'keyevent', 'KEYCODE_WAKEUP')
            until(lambda: 'mWakefulness=Awake' in shell('dumpsys', 'power'), 'Screen did not wake')
        require_unlocked()
    if apk is None and not existing:
        raise SafetyStop('No preinstalled Motion Lab on the emulator')
    before = snapshot()
    record_settings(out, 'before', before)
    previous, enabled = before['default'], before['enabled']
    if package == PACKAGE and (previous not in enabled or (PHYSICAL and IME in enabled)):
        raise SafetyStop('Cannot safely restore the original keyboard')
    if before['auto'] not in ('0', '1') or before['angle'] not in ('0', '1', '2', '3'):
        raise SafetyStop('Unknown rotation state')
    rotation = 'set-user-rotation' if SDK < 31 else 'user-rotation'
    # Unwind every registered action even if an earlier restoration fails.
    with ExitStack() as cleanup:
        cleanup.callback(verify_restore, out, before, package, not existing)
        if before['auto'] == '1':
            cleanup.callback(restore_auto, rotation)
        if apk is not None:
            if not existing:
                cleanup.callback(remove_app, package)
            flags = ['--no-incremental'] if PHYSICAL else ['-r']
            require(b'Success' in adb('install', *flags, apk), 'APK installation failed')
        if PHYSICAL:
            require_unlocked()
        if package == PACKAGE:
            cleanup.callback(restore_keyboard, previous, enabled)
        cleanup.callback(restore_angle, rotation, before['angle'])
        shell('wm', rotation, 'lock', 0)
        if shell('getprop', 'log.tag') not in ('', 'V', 'D', 'I'):
            for tag, level in zip(LOG_TAGS, before['log']):
                if package == LAB_PACKAGE and tag == 'XenProbe':
                    continue
                cleanup.callback(shell, 'setprop', f'log.tag.{tag}', level)
                shell('setprop', f'log.tag.{tag}', 'I')
        yield rotation


def broadcast(action, *args):
    result = shell('am', 'broadcast', '-a', PACKAGE + '.' + action, '-p', PACKAGE, *args)
    require('Broadcast completed: result=-1' in result, f'{action} command rejected')


def ime(op, text='', a=0, b=0):
    args = ['--es', 'op', op, '--ei', 'a', a, '--ei', 'b', b]
    if text:
        args += ['--es', 'data', base64.b64encode(text.encode()).decode('ascii')]
    broadcast('INPUT', *args)


def inject(**params):
    if SDK >= 34:
        # Load only the probe we installed. Binding injection to its UID also
        # prevents contacts from landing elsewhere if focus changes mid-stream.
        package = shell('pm', 'list', 'packages', '-f', '-U', '--user', 'current', PACKAGE)
        target = re.fullmatch(r'package:(/data/app/\S+/base\.apk)=' + re.escape(PACKAGE) + r' uid:(\d+)', package)
        require(target, 'cannot identify the installed probe APK and UID')
        result = shell('env', f'CLASSPATH={target[1]}', 'app_process', '/system/bin',
                       PACKAGE + '.ProbeInput', target[2], *(arg for item in params.items() for arg in item))
        error = re.fullmatch(r'injection_error (\w+)', result)
        require(result == 'injected', 'shell input failed: ' + (error[1] if error else 'no acknowledgement'))
        return
    broadcast('INJECT', *(arg for k, v in params.items() for arg in ('--ei', k, v)))


def point(render, target, fx=0.5, fy=0.5):
    x, y, w, h = render[target]
    return round((x + w * fx) * render['scale']), round((y + h * fy) * render['scale'])


def png(path, width, height, rgba):
    # screencap's raw API 30 RGBA buffer is also our pixel oracle. Store it losslessly.
    def chunk(tag, data):
        return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    stride = width * 4
    rows = b''.join(b'\0' + rgba[i:i + stride] for i in range(0, len(rgba), stride))
    header = struct.pack('>2I5B', width, height, 8, 6, 0, 0, 0)
    path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) +
                     chunk(b'IDAT', zlib.compress(rows, 1)) + chunk(b'IEND', b''))


def matching(events, op, **fields):
    return [e for e in events if e['op'] == op and all(e.get(k) == v for k, v in fields.items())]


def inputs(events, target, kind='Type'):
    return [e['details']['state'] for e in matching(events, 'event', target=target, event='Input')
            if e['details']['input'] == kind]


def strokes(events):
    return [e for e in events if e['op'] in ('key', 'key_up')]


def phases(events):
    return [e['details']['phase'] for e in matching(events, 'event', event='Drag', target='Slider')]


class Probe:
    def __init__(self, backend):
        self.backend = backend
        self.out = OUTPUT / DEVICE_LABEL / backend / str(time.time_ns())
        self.out.mkdir(parents=True)
        self.run_id = time.monotonic_ns() & 0x7fffffff
        self.events = []
        self.results = {}
        self.fields = {}

    def report(self, name, status, message):
        self.results[name] = status
        record_check(self.out, f'{status} {name} {self.backend}: {message}')

    def check(self, name, test):
        try:
            evidence = test()
        except SafetyStop as error:
            self.report(name, 'FAIL', error)
            raise
        except (AssertionError, RuntimeError, OSError, ValueError, sp.SubprocessError) as error:
            self.report(name, 'FAIL', error)
            return False
        self.report(name, 'PASS', evidence)
        return True

    @contextmanager
    def capture(self):
        # Stream before launch: a long fling can displace the launch marker from logcat.
        path = self.out / 'logcat.txt'
        args = adb_command('logcat', '-T', '1', '-v', 'raw', '-e', '^XenProbe ',
                           '-s', 'RustStdoutStderr:I', 'XenProbe:I')
        with path.open('wb') as output, path.open('rb') as self.log:
            # Only tagged probe messages belong here, never adb transport errors.
            stream = sp.Popen(args, stdout=output, stderr=sp.DEVNULL)
            try:
                yield
            finally:
                stream.terminate()
                try:
                    stream.wait(timeout=3)
                except sp.TimeoutExpired:
                    stream.kill()
                    stream.wait()

    def since(self, mark=0):
        while True:
            pos = self.log.tell()
            line = self.log.readline()
            if not line.endswith(b'\n'):
                self.log.seek(pos)
                break
            if not line.startswith(b'XenProbe '):
                continue
            event = json.loads(line[len(b'XenProbe '):])
            if not self.events and not (event['op'] == 'create' and event['run'] == self.run_id):
                continue
            self.events.append(event)
            if event['op'] == 'error':
                raise RuntimeError(event['error'])
        return self.events[mark:]

    def mark(self):
        return len(self.since())

    def wait(self, mark, op, **fields):
        found = until(lambda: matching(self.since(mark), op, **fields),
                      f'missing {op} {fields}')
        return found[-1]

    def view(self):
        return next(e for e in reversed(self.since()) if e['op'] == 'render')

    def tap(self, target):
        mark = self.mark()
        shell('input', 'tap', *point(self.view(), target))
        self.wait(mark, 'event', event='Press', target=target)
        return mark

    def window(self, name):
        focused = activity_focused()
        # HOME and the shade intentionally put other windows in front. Their
        # identities and contents are not part of this test's evidence.
        self.dump(name, ['mCurrentFocus=' + (ACTIVITY if focused else 'not-probe')])
        return focused

    def dump(self, name, lines):
        with (self.out / 'dumpsys.txt').open('a') as f:
            print('---', name, file=f)
            print(*(line.replace(SERIAL, '[device]') for line in lines), sep='\n', file=f)

    def keyboard(self, name, mark, shown, expected=None):
        latest = []
        def ready():
            nonlocal latest
            lines = [line.strip() for line in shell('dumpsys', 'input_method').splitlines()]
            # API 30 groups this with mShowRequested. On newer releases it
            # can be a standalone field. Don't confuse 'requested' with 'shown'.
            visibility = [m.group() for s in lines
                          for m in re.finditer(r'\bmInputShown=(?:true|false)\b', s)]
            lines = visibility + [s.split(' privateImeOptions=', 1)[0] for s in lines
                                  if s.startswith(('mServedView=dev.xen.ui.XenActivity$Field',
                                                   'mServedView=null')) or
                                  (s.startswith('inputType=') and 'privateImeOptions=' in s)]
            windows = matching(self.since(mark), 'ime_window')
            latest = lines + [f'ime_window={windows[-1]}'] if windows else lines
            if not windows or windows[-1]['moving'] or windows[-1]['visible'] != shown:
                return None
            if shown and windows[-1]['type'] != expected:
                return None
            status = '\n'.join(lines)
            if set(visibility) != {f'mInputShown={str(shown).lower()}'}:
                return None
            if shown and ('XenActivity$Field' not in status or f'inputType={expected:#x} ' not in status):
                return None
            return lines
        try:
            until(ready, f'{name}: expected served editor={shown}, type={expected}')
        finally:
            self.dump(name, latest)

    def window_origin(self, name):
        # The surface is window-local; the rotated display can have a cutout
        # outside it. Read the OS window frame rather than assuming centering.
        ours = False
        for line in shell('dumpsys', 'window', 'windows').splitlines():
            if 'Window #' in line:
                ours = PACKAGE + '/' in line
            # API 30 prints "mFrame=[x,y][r,b]"; newer releases print
            # "Frames: parent=... display=... frame=[x,y][r,b]".
            if ours and (frame := re.search(r'(?:\bmFrame| frame)=\[(-?\d+),(-?\d+)\]', line)):
                self.dump(name, [line.strip()])
                return int(frame[1]), int(frame[2])
        raise AssertionError('missing probe window bounds')

    def screen(self, name, landscape=False, slider=None):
        left, top = self.window_origin(name)
        def read():
            if PHYSICAL:
                require_focus()
            raw = adb('exec-out', 'screencap')
            if PHYSICAL:
                require_focus()
            width, height, fmt = struct.unpack_from('<III', raw)
            require(fmt == 1 and len(raw) == 16 + width * height * 4, 'expected RGBA8888 screencap')
            if (width > height) != landscape:
                return None
            view = self.view()
            pixels = raw[16:]

            def pixel(target, fraction):
                x, y = point(view, target, fraction)
                x, y = x + left, y + top
                if 0 <= x < width and 0 <= y < height:
                    pos = (y * width + x) * 4
                    return pixels[pos:pos + 3]
                return None

            # An emulator may give OpenGL ES a surface of 16 bits: five for red and for blue.
            loose = 0 if PHYSICAL else 7

            def shows(target, fraction, colour):
                seen = pixel(target, fraction)
                return seen is not None and all(abs(a - b) <= loose for a, b in zip(seen, bytes.fromhex(colour)))

            # Test solid interior pixels, independent of fonts. A frame callback alone
            # is insufficient: frame_finished fires even if presentation failed.
            accent, control = '69e1c4', '26354a'
            if not (shows('view', .01, '111827') and shows('Press', .15, accent)):
                return None
            if slider and not (shows('Slider', slider - .1, accent) and shows('Slider', slider + .1, control)):
                return None
            # Letters are no stripes: across the label of the button there are more kinds of rows than its letters have ends.
            (x, y), (end, low) = point(view, 'Press', .3, 0), point(view, 'Press', .7, 1)
            rows = {pixels[(row * width + x + left) * 4:(row * width + end + left) * 4] for row in range(y + top, low + top)}
            if len(rows) < 16:
                return None
            png(self.out / f'{name}.png', width, height, pixels)
            return f'{width}x{height}'
        return until(read, f'{name}: no matching scene pixels', 20)

    def start(self, recreate=False):
        mark = self.mark()
        result = shell('am', 'start', '-a', 'android.intent.action.MAIN', '-c',
                       'android.intent.category.LAUNCHER', '-f', '0x10008000' if recreate else '0x10200000',
                       '-n', ACTIVITY, '--ei', 'run', self.run_id)
        require('Error:' not in result, 'activity start failed')
        if PHYSICAL:
            require_unlocked()
        self.wait(mark, 'resume')
        self.wait(mark, 'focus_changed', focused=True)
        self.wait(mark, 'render')
        self.wait(mark, 'frame_finished')
        return mark

    def launch(self):
        mark = self.start()
        self.wait(mark, 'mounted', backend=self.backend)
        self.wait(mark, 'native_ime', available=True)
        status = self.wait(mark, 'renderer_changed', active=BACKENDS[self.backend], failures=0)
        require(self.window('L1'), 'activity not focused')
        return (f"{status['active']} software_adapter={status['software_adapter']} "
                + self.screen('L1', slider=.5) + ' RGB pixels')

    def home(self):
        self.focus_field('Text', 'L2')
        mark = self.mark()
        shell('input', 'keyevent', 'HOME')
        self.wait(mark, 'pause')
        self.wait(mark, 'focus_changed', focused=False)
        until(lambda: not self.window('L2-home'), 'HOME left probe focused')
        start = self.start()
        require(not matching(self.since(start), 'create'), 'relaunch recreated the activity')
        self.screen('L2', slider=.5)
        self.home_events = self.since(mark)
        return 'pause -> resume, new frame on same activity'

    def rotate(self):
        def resize(angle):
            mark = self.mark()
            shell('wm', self.rotation, 'lock', angle)
            def ready():
                events = self.since(mark)
                return any(e['op'] == 'render' and (e['view'][2] > e['view'][3]) == bool(angle)
                           and matching(events[i+1:], 'frame_finished') for i, e in enumerate(events))
            until(ready, 'no frame after resize')
            return self.screen('L3-' + str(angle), landscape=bool(angle), slider=.5)
        try:
            landscape = resize(1)
        finally:
            portrait_size = resize(0)
        return f'{landscape} -> {portrait_size} with changed scene bounds'

    def recreate(self):
        mark = self.start(recreate=True)
        self.wait(mark, 'destroy')
        self.wait(mark, 'create')
        self.wait(mark, 'closed')
        self.wait(mark, 'mounted')
        self.wait(mark, 'native_ime', available=True)
        self.wait(mark, 'renderer_changed', active=BACKENDS[self.backend])
        self.screen('L4', slider=.5)
        return 'old android_main returned; replacement mounted and presented'

    def shade(self):
        x, y = point(self.view(), 'Slider', .2)
        mark = self.mark()
        if PHYSICAL:
            shell('input', 'motionevent', 'DOWN', x, y)
        else:
            require_focus()
            require(b'OK' in adb('emu', 'event', 'mouse', str(x), str(y), '0', '1'), 'pointer down failed')
        expanded = False
        try:
            until(lambda: phases(self.since(mark)) == ['Start'], 'drag did not start')
            shell('cmd', 'statusbar', 'expand-notifications')
            expanded = True
            self.wait(mark, 'focus_changed', focused=False)
            require(not self.window('F1-shade'), 'shade did not take window focus')
        finally:
            if expanded:
                shell('cmd', 'statusbar', 'collapse')
            # Never send the release into the shade or a different app.
            try:
                until(activity_focused, 'focus did not return after shade')
            except AssertionError as error:
                raise SafetyStop(str(error)) from None
            if PHYSICAL:
                shell('input', 'motionevent', 'UP', x, y)
            else:
                require_focus()
                require(b'OK' in adb('emu', 'event', 'mouse', str(x), str(y), '0', '0'), 'pointer up failed')
        self.wait(mark, 'focus_changed', focused=True)
        until(lambda: self.window('F2-shade'), 'focus did not return')
        self.shade_events = self.since(mark)
        events = self.shade_events
        require(phases(events) == ['Start', 'Cancel'], 'drag must receive exactly one Cancel, not End')
        loss = events.index(matching(events, 'focus_changed', focused=False)[0])
        cancel = events.index(matching(events, 'event', event='Drag')[-1])
        require(loss < cancel, 'drag cancelled before window focus loss')
        require(self.home_events is not None, 'HOME blur trace unavailable')
        blur = [e for e in matching(self.home_events, 'event', event='Input', target='Text')
                if e['details']['input'] == 'Blur']
        require(len(blur) == 1 and self.home_events.index(blur[0]) < self.home_events.index(
            matching(self.home_events, 'focus_changed', focused=False)[0]), 'blur must precede focus loss')
        return 'HOME: Blur < loss; held drag + shade: Start < loss < Cancel'

    def focus(self, gain):
        for name, events in [('HOME', self.home_events), ('shade', self.shade_events)]:
            require(events is not None, f'{name}: transition unavailable')
            sequence = [e['focused'] for e in matching(events, 'focus_changed')]
            require(sequence.count(gain) == 1 and sequence.index(gain) == int(gain),
                    f'{name}: focus sequence {sequence}')
        return f'HOME and shade: exactly one focused={gain} each'

    def keys(self, *codes):
        mark = self.mark()
        # Recheck focus on every individual key, not just at the start of a batch.
        if PHYSICAL:
            for code in codes:
                shell('input', 'keyevent', code)
        else:
            shell('input', 'keyevent', *codes)
        until(lambda: len(matching(self.since(mark), 'key_up')) >= len(codes), 'missing key release')
        return self.since(mark)

    def letter(self):
        events = strokes(self.keys('KEYCODE_A'))
        require([(e['op'], e['key'], e['text']) for e in events] == [
            ('key', 'Character("a")', 'a'), ('key_up', 'Character("a")', None)], 'wrong layout or release text')
        return 'layout a: down text=a, up text=null'

    def named(self):
        names = ['Enter', 'Tab', 'Escape', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
                 'Backspace', 'Delete']
        events = strokes(self.keys(66, 61, 111, 19, 20, 21, 22, 67, 112))
        require([(e['op'], e['key']) for e in events] ==
                [(op, f'Named({name})') for name in names for op in ('key', 'key_up')]
                and all(e['text'] is None for e in events[1::2]), 'wrong named-key sequence')
        return '9 named down/up pairs, releases without text'

    def modifiers(self):
        cases = [(59, 'Shift', 'shift'), (60, 'Shift', 'shift'), (113, 'Control', 'ctrl'),
                 (114, 'Control', 'ctrl'), (57, 'Alt', 'alt'), (58, 'Alt', 'alt'),
                 (115, 'CapsLock', None), (143, 'NumLock', None), (116, 'ScrollLock', None)]
        for code, name, mod in cases:
            mark = self.mark()
            # keycombination doesn't apply lock meta bits (even Caps+A is 'a').
            combination = SDK >= 31 and mod is not None
            if combination:
                shell('input', 'keycombination', code, 22 if mod in ('alt', 'ctrl') else 29)
            else:
                inject(chord=code)
            until(lambda: len(matching(self.since(mark), 'key_up')) >= 2, f'{code}: incomplete chord')
            events = self.since(mark)
            changed = matching(events, 'modifiers_changed')
            def held(e):
                return {k for k, v in e['modifiers'].items() if v}
            active = {mod} if mod else set()
            require([held(e) for e in changed] == ([active, set()] if mod else []),
                    f'{code}: wrong modifier transitions')
            seq = strokes(events)
            modifier = f'Named({name})'
            other = 'Named(ArrowRight)' if mod in ('alt', 'ctrl') else (
                'Character("A")' if mod or name == 'CapsLock' else 'Character("a")')
            if combination:
                # keycombination releases in press order. The modifier takes
                # effect *after* its own down and clears *after* its own up.
                released = 'Character("a")' if mod == 'shift' else other
                keys = [modifier, other, modifier, released]
                states = [set(), active, active, set()]
            else:
                keys = [modifier, other, other, modifier]
                states = [active, active, active, set()]
            require([e['op'] for e in seq] == ['key', 'key', 'key_up', 'key_up'] and
                    [e['key'] for e in seq] == keys and [held(e) for e in seq] == states
                    and all(e['text'] is None for e in seq[2:]), f'{code}: incorrect chord')
            if mod:
                first = events.index(changed[0])
                require((events.index(seq[0]) < first < events.index(seq[1]) if combination
                         else first < events.index(seq[0])) and
                        events.index(seq[2]) < events.index(changed[1]) < events.index(seq[3]),
                        'modifier order')
        return 'OS dispatcher: left/right Shift+A, Ctrl/Alt+Right; Caps/Num/Scroll ignored'

    def repeat(self):
        mark = self.mark()
        shell('input', 'keyevent', '--longpress', 'KEYCODE_C')
        self.wait(mark, 'key_up')
        require([(e['op'], e['repeat']) for e in strokes(self.since(mark))] ==
                [('key', False), ('key', True), ('key_up', False)], 'wrong repeat transitions')
        return 'longpress C: down, repeated down, up'

    def fallback(self):
        # On the API 36 phone neither the native hooks nor the Activity see
        # F7. Use another unbound function key and require both phases.
        other, code = ('F4', 134) if SDK >= 36 else ('F7', 137)
        mark = self.mark()
        self.keys('KEYCODE_F5', 'KEYCODE_' + other)
        self.wait(mark, 'activity_key', code=code)
        events = self.since(mark)
        require([(e['key'], e['op'], e['consumed']) for e in strokes(events)] ==
                [(f'Named({key})', op, key == 'F5') for key in ('F5', other) for op in ('key', 'key_up')]
                and [e['code'] for e in matching(events, 'activity_key')] == [code],
                f'expected only unconsumed {other} in activity')
        mark = self.mark()
        shell('input', 'keyevent', 'BACK')
        if SDK < 31:
            self.wait(mark, 'activity_back')
            self.wait(mark, 'destroy')
        else:
            # Android 12+ normally backgrounds a root launcher activity on Back.
            self.wait(mark, 'pause')
            until(lambda: not self.window('K5'), 'unhandled Back did not leave the activity')
        require(not strokes(self.since(mark)) and not matching(self.since(mark), 'event', target='Back'),
                'unbound Back duplicated in native hooks')
        self.start()
        return f'F5 consumed, {other} reached activity, unbound Back left the activity'

    def focus_field(self, target, name):
        mark = self.tap(target)
        info = self.wait(mark, 'ime_start')
        self.keyboard(name, mark, True, info['type'])
        self.wait(mark, 'field', type=info['type'])
        self.fields[target] = (mark, info)
        return info

    def draft(self):
        info = self.focus_field('Draft', 'I1')
        require(info['type'] == 0x8001 and info['options'] & 255 == 4, 'Draft needs text/autocorrect/SEND')
        self.screen('I1')
        for op, payload, expected, selection, comp, native, native_comp in [
            ('compose', 'hé😀', 'hé😀', [7, 7], [0, 7], [4, 4], [0, 4]),
            ('commit', 'ok😀x', 'ok😀x', [7, 7], None, [5, 5], [-1, -1]),
            ('delete', '', 'ok😀', [6, 6], None, [4, 4], [-1, -1]),
            ('select', '', 'ok😀', [6, 1], None, [4, 1], [-1, -1]),
        ]:
            mark = self.mark()
            ime(op, payload, 4 if op == 'select' else 1, int(op == 'select'))
            self.wait(mark, 'update_selection', selection=native, composition=native_comp)
            until(lambda: {'text': expected, 'selection': selection, 'composition': comp}
                  in inputs(self.since(mark), 'Draft'), f'Draft {op}: inconsistent UTF-8 snapshot')
        ime('remember')
        return 'served 0x8001; compose, replace, delete, reverse selection UTF-16 (4,1) -> UTF-8 (6,1)'

    def late(self):
        self.focus_field('Direct', 'I6')
        mark = self.mark()
        ime('late')
        late = self.wait(mark, 'late')
        ime('commit', 'fresh')
        until(lambda: inputs(self.since(mark), 'Direct'), 'current connection did not deliver')
        edits = matching(self.since(mark), 'event', event='Input')
        require(len(edits) == 1 and edits[0]['target'] == 'Direct' and
                edits[0]['details']['state']['drain'] == 'fresh', 'retired connection changed an editor')
        return f"old connection commit returned {late['accepted']}; only fresh packet delivered"

    def direct(self):
        info = self.fields['Direct'][1] if 'Direct' in self.fields else self.focus_field('Direct', 'I2')
        require(info['type'] == 0x80091, 'wrong Direct input type')
        start = self.mark()
        ime('compose', 'pending')
        ime('commit', 'é')
        ime('compose', 'x')
        ime('finish')
        ime('delete', a=1, b=1)
        ime('key', a=29, b=0x1000)
        ime('key', a=19)
        ime('key', a=66)
        expected = 'éx\x7f\x1b[3~\x01\x1b[A\r'
        until(lambda: ''.join(s['drain'] for s in inputs(self.since(start), 'Direct')) == expected,
              'Direct packet bytes out of order or incomplete')
        states = inputs(self.since(start), 'Direct')
        require(all(s['composition'] is None and not s['second_drain'] and s['text'] == s['drain']
                    for s in states) and not strokes(self.since(start)), 'Direct preedit or duplicate delivery')
        self.screen('I2')
        return f'{len(expected.encode())} ordered UTF-8/control bytes, no preedit or duplicate drain'

    def password(self):
        info = self.focus_field('Password', 'I3')
        value = 'probe-only-7'
        mark = self.mark()
        ime('commit', value)
        until(lambda: {'length': len(value)} in inputs(self.since(mark), 'Password'), 'no password edit')
        require(all(set(s) == {'length'} for s in inputs(self.since(mark), 'Password')) and
                value.encode() not in (self.out / 'logcat.txt').read_bytes(), 'password was not redacted')
        require(info['type'] & 0x80fff == 0x80081 and info['options'] & 0x01000000,
                f"password inputType={info['type']:#x}, expected password + NO_SUGGESTIONS and no learning")
        return f"inputType={info['type']:#x}, no learning, length only"

    def long(self):
        # 6000 letters and more, in 200 lines and in one: no field may lose the rest of what is written in it.
        def digest(text):
            total = 0x811c9dc5
            for byte in text.encode():
                total = (total ^ byte) * 0x01000193 & 0xffffffff
            return {'letters': len(text), 'lines': text.count('\n') + 1, 'sum': total}

        def write(target, op, whole, **more):
            mark, wanted, got = self.mark(), digest(whole), None
            def arrived():
                nonlocal got
                states = inputs(self.since(mark), target)
                got = {key: states[-1].get(key) for key in wanted} if states else None
                return got == wanted
            ime(op, **more)
            try:
                until(arrived, '')
            except AssertionError:
                raise AssertionError(f'{target}: {got} instead of {wanted}') from None

        info = self.focus_field('Area', 'I7')
        require(info['type'] & 0x2000f == 0x20001 and info['options'] & 255 == 1,
                f"a painted text of many lines has inputType={info['type']:#x}, options={info['options']:#x}")
        field = matching(self.since(self.fields['Area'][0]), 'field', type=info['type'])[-1]
        require(not field['seen'], 'the native field is seen above what the application paints')
        start = self.mark()
        text = '\n'.join(f'{at:03} ' + 'abcdefghij klmnopqrst țuică' for at in range(200))
        write('Area', 'commit', text, text=text)
        write('Area', 'key', text + '\n', a=66)
        text += '\nend'
        write('Area', 'commit', text, text='end')
        require(not inputs(self.since(start), 'Area', 'Submit'), 'a new line sent the text')
        self.focus_field('Text', 'I7-line')
        line = 'abcdefghi ' * 600
        write('Text', 'commit', line, text=line)
        mark = self.mark()
        ime('select', a=0, b=len(line))
        ime('commit', 'short')
        until(lambda: any(state.get('text') == 'short' for state in inputs(self.since(mark), 'Text')),
              'a long line was not replaced')
        self.fields.clear()
        return f'{len(text)} letters in {text.count(chr(10)) + 1} lines and {len(line)} in one, whole; Enter breaks'

    def geometry(self):
        self.focus_field('Text', 'I4')
        order = ['Draft', 'Direct', 'Password', 'Text']
        require(all(k in self.fields for k in order), 'missing field transition')
        until(lambda: matching(self.since(self.fields['Text'][0]), 'field', type=1), 'no native text field')
        all_events = self.since()
        for index, key in enumerate(order):
            mark, info = self.fields[key]
            end = self.fields[order[index + 1]][0] if index < 3 else len(all_events)
            segment = all_events[mark:end]
            if index:
                require(inputs(segment, order[index - 1], 'Blur'), f'{key}: previous field not blurred')
            view = matching(segment, 'render')[-1]
            x, y, w, h = [n * view['scale'] for n in view[key]]
            left, top, width, height = matching(segment, 'field', type=info['type'])[-1]['rect']
            require(x - 2 <= left and left + width <= x + w + 2 and y - 2 <= top and
                    top + height <= y + h + 2 and height > 0 and
                    (width < w / 10 if index < 2 else width > w * .8), f'{key}: native geometry mismatch')
        require(len({self.fields[k][1]['type'] for k in order}) == 4, 'editor type not switched')
        mark = self.tap('Press')
        require(inputs(self.since(mark), 'Text', 'Blur'), 'outside press did not blur Text')
        self.keyboard('I4-blur', mark, False)
        return 'four new connections and matching caret/field rectangles; outside blur hid IME'

    def back(self):
        self.focus_field('Draft', 'I5')
        require(not inputs(self.since(self.fields['Draft'][0]), 'Draft', 'Dismiss'),
                'Draft keyboard was dismissed before Back')
        mark = self.mark()
        shell('input', 'keyevent', 'BACK')
        self.keyboard('I5-hide', mark, False)
        until(lambda: inputs(self.since(mark), 'Draft', 'Dismiss'), 'missing keyboard dismissal')
        events = self.since(mark)
        require(len(inputs(events, 'Draft', 'Dismiss')) == 1 and
                not matching(events, 'activity_back') and not matching(events, 'pause') and
                not strokes(events) and self.window('I5-active'), 'keyboard Back leaked to activity')
        self.keys('KEYCODE_F6')
        self.wait(mark, 'render', route_back=True)
        mark = self.mark()
        shell('input', 'keyevent', 'BACK')
        self.wait(mark, 'destroy')
        events = self.since(mark)
        # API 33+ routes through OnBackInvokedDispatcher instead of onBackPressed.
        legacy = len(matching(events, 'activity_back'))
        require((legacy == 1 or (SDK >= 33 and legacy == 0)) and not strokes(events) and
                len(matching(events, 'event', event='Press', target='Back')) == 1 and
                len(matching(events, 'take_window_command', close=True)) == 1, 'Back not routed exactly once')
        return 'keyboard Back dismissed only; routed Back -> one Press and Close'

    def press(self):
        before = self.view()['count']
        mark = self.tap('Press')
        self.wait(mark, 'render', count=before + 1)
        actions = matching(self.since(mark), 'event', event='Press')
        require(len(actions) == 1 and actions[0]['target'] == 'Press' and actions[0]['consumed'],
                'tap did not resolve exactly once')
        self.screen('G1')
        return f'button target through event: count {before} -> {before + 1}'

    def scroll(self):
        view = self.view()
        for left, right in [(.2, .8), (.8, .2)]:
            mark = self.mark()
            shell('input', 'swipe', *point(view, 'List', left), *point(view, 'List', right), 180)
            swipe = self.wait(mark, 'event', event='Swipe', target='List')
            require(swipe['details']['dx'] * (right - left) > 0 and
                    len(matching(self.since(mark), 'event')) == 1, 'wrong or nonexclusive swipe')
        mark = self.mark()
        x, start = point(view, 'List', .5, .92)
        inject(fling=x, start=start, end=point(view, 'List', .5, .08)[1])
        self.wait(mark, 'scroll_physics', target='List')
        # The flight contract has a three-second hard limit. Wait for a stable tail.
        def count():
            return len(matching(self.since(mark), 'event', event='Scroll', target='List'))
        deadline, last, quiet = time.monotonic() + 3.5, count(), time.monotonic()
        while time.monotonic() - quiet < .4:
            require(time.monotonic() < deadline, 'kinetic tail did not stop')
            time.sleep(.08)
            if count() != last:
                last, quiet = count(), time.monotonic()
        events = self.since(mark)
        release = events.index(matching(events, 'scroll_physics')[0])
        tail = matching(events[release+1:], 'event', event='Scroll')
        scrolls = matching(events, 'event', event='Scroll', target='List')
        require(0 < len(tail) < len(scrolls) == len(matching(events, 'event')), 'no exclusive kinetic tail')
        for e in scrolls:
            delta = e['details']['delta']
            require(delta.startswith('Pixels(') and 0 < float(delta[7:-1]) < math.inf, 'wrong fling sign')
        self.screen('G2')
        require(count() == last, 'scroll resumed after settling')
        return f'right/left signs correct; upward fling {len(tail)} post-lift scrolls then idle'

    def above(self):
        # A tap while the list glides: it only stops the list, but for a button that stands above it (D-0070).
        view = self.view()
        x, start = point(view, 'List', .3, .92)
        end = point(view, 'List', .3, .08)[1]
        for target, at, pressed in [('List', (.3, .5), []), ('Above', (.5, .5), ['Above'])]:
            mark = self.mark()
            tap = point(view, target, *at)
            inject(fling=x, start=start, end=end, tap=tap[0], at=tap[1])
            time.sleep(.5)
            count = len(matching(self.since(mark), 'event', event='Scroll'))
            time.sleep(.5)
            events = self.since(mark)
            require(count > 3 and len(matching(events, 'event', event='Scroll')) == count, 'the touch stopped nothing')
            got = [e['target'] for e in matching(events, 'event', event='Press')]
            require(got == pressed, f'a tap on {target} while the list glides pressed {got}')
        return 'a tap stops the gliding list; the button above it is pressed too'

    def drag(self, multi):
        view = self.view()
        x, y = point(view, 'Slider', .2)
        right, _ = point(view, 'Slider', .8)
        mark = self.mark()
        if multi:
            inject(left=x, right=right, y=y, other=point(view, 'Press')[1])
        else:
            shell('input', 'swipe', x, y, right, y, 250)
        until(lambda: 'End' in phases(self.since(mark)), 'no drag end')
        events = self.since(mark)
        path = phases(events)
        drags = matching(events, 'event', event='Drag', target='Slider')
        require(path[0] == 'Start' and path[-1] == 'End' and set(path[1:-1]) == {'Move'}
                and len(matching(events, 'event')) == len(path), f'wrong gesture: {path}')
        require(all(e['consumed'] and abs(e['details']['point'][1] * view['scale'] - y) < 2 for e in drags)
                and abs(drags[-1]['details']['value'] - .8) < .01, 'drag lost primary pointer')
        if multi:
            require(any(abs(e['details']['value'] - .5) < .01 for e in drags), 'missing two-contact move')
        self.screen('G4' if multi else 'G3', slider=.8)
        return f"{'two pointers' if multi else 'one pointer'}: Start, {len(path)-2} Move, End at 80%"

    def queued(self):
        # The number of the buffer the window's layer shows: it counts every buffer the application queued.
        if SDK < 31:
            # Android 11 names no buffer, and keeps the times of the last 128.
            rows = shell('dumpsys', 'SurfaceFlinger', '--latency', f'{PACKAGE}/{PACKAGE}.ProbeActivity#0').splitlines()[1:]
            require(any(row[0] != '0' for row in rows if row), 'the compositor keeps no times of the probe window')
            return max(int(row.split()[0]) for row in rows if row and int(row.split()[0]) < 1 << 62)
        lines = shell('dumpsys', 'SurfaceFlinger').splitlines()
        for layer, state in zip(lines, lines[1:]):
            if (layer.strip().startswith('Layer [') and PACKAGE + '/' in layer
                    and (found := re.search(r'\bframe=(\d+)', state))):
                return int(found[1])
        raise AssertionError('the compositor does not name the buffer of the probe window')

    def still(self):
        # A contact that travels along a held slider without moving it: every move is routed and composes a frame
        # whose pixels are the previous frame's (D-0039).
        view = self.view()
        x, y = point(view, 'Slider', .8)
        held, _ = point(view, 'Slider', .6)
        rows = [point(view, 'Slider', .6, part)[1] for part in (.35, .5, .65)]

        def drags(mark):
            return matching(self.since(mark), 'event', event='Drag', target='Slider')

        mark = self.mark()
        shell('input', 'motionevent', 'DOWN', x, y)
        shell('input', 'motionevent', 'MOVE', held, y)
        until(lambda: any(abs(e['details']['value'] - .6) < .01 for e in drags(mark)), 'slider did not follow')
        self.screen('G5', slider=.6)
        before, mark = self.queued(), self.mark()
        for step in range(30):
            shell('input', 'motionevent', 'MOVE', held, rows[step % 3])
        until(lambda: len(drags(mark)) >= 30, 'moves not routed')
        time.sleep(.3)
        queued, moves = self.queued() - before, drags(mark)
        shell('input', 'motionevent', 'MOVE', x, y)
        shell('input', 'motionevent', 'UP', x, y)
        self.screen('G5', slider=.8)
        require(all(e['consumed'] and abs(e['details']['value'] - .6) < .01 for e in moves), 'held slider moved')
        require(queued == 0, f'buffers queued for {len(moves)} moves that change no pixel: {queued}')
        return f'{len(moves)} routed moves along a held slider changed no pixel and queued no buffer'

    def attribute(self):
        # Whatever attribute of a window changes, the system says that it was resized, to the size it has.
        view = self.view()
        x, y = point(view, 'Slider', .8)
        held, _ = point(view, 'Slider', .6)
        mark = self.mark()

        def ends(phase, message):
            until(lambda: phases(self.since(mark))[-1:] == [phase], message)

        shell('input', 'motionevent', 'DOWN', x, y)
        shell('input', 'motionevent', 'MOVE', held, y)
        ends('Move', 'slider did not follow')
        changed = self.mark()
        shell('input', 'keyevent', 'KEYCODE_F7')
        self.wait(changed, 'render')
        time.sleep(.3)
        shell('input', 'motionevent', 'MOVE', x, y)
        shell('input', 'motionevent', 'UP', x, y)
        ends('End', 'the window took the finger from the slider')
        path = phases(self.since(mark))
        require(path[0] == 'Start' and set(path[1:-1]) == {'Move'}, f'wrong gesture: {path}')
        self.screen('G7', slider=.8)
        return f'an attribute of the window changed under a finger: Start, {len(path) - 2} Move, End at 80%'

    def run(self, abi):
        self.home_events = self.shade_events = None
        try:
            with installed_app(OUTPUT / abi / f'{self.backend}.apk', self.out) as self.rotation, self.capture():
                if self.check('L1', self.launch):
                    select_keyboard()
                    for name, test in [('L2', self.home), ('L3', self.rotate), ('L4', self.recreate),
                                       ('F3', self.shade), ('F1', lambda: self.focus(False)),
                                       ('F2', lambda: self.focus(True)), ('K1', self.letter),
                                       ('K2', self.named), ('K3', self.modifiers), ('K4', self.repeat),
                                       ('K5', self.fallback), ('G1', self.press), ('G2', self.scroll),
                                       ('G3', lambda: self.drag(False)), ('G4', lambda: self.drag(True)),
                                       ('G5', self.still), ('G6', self.above), ('G7', self.attribute),
                                       ('I7', self.long),
                                       ('I1', self.draft), ('I6', self.late), ('I2', self.direct),
                                       ('I3', self.password), ('I4', self.geometry), ('I5', self.back)]:
                        self.check(name, test)
        except (AssertionError, RuntimeError, OSError, ValueError, sp.SubprocessError) as error:
            self.report('setup' if not self.results else 'cleanup', 'FAIL', error)
        for name in CHECKS:
            if name not in self.results:
                self.report(name, 'NOT-RUN', 'backend launch or setup failed')
        return 'FAIL' not in self.results.values()


def target_arguments(parser, *, required=True):
    parser.add_argument('--serial', required=required, help='emulator serial, USB serial or @serial-file')
    parser.add_argument('--physical', action='store_true', help='opt in to one authorized device')
    parser.add_argument('--model', help='with --physical: the exact ro.product.model the target must report')


def select_device(parser, args):
    global SERIAL, PHYSICAL, SDK, DEVICE_LABEL
    PHYSICAL = args.physical
    try:
        SERIAL = select_serial(args.serial, PHYSICAL)
    except (OSError, UnicodeError, SafetyStop):
        parser.error('expected emulator-<number>, or --physical --model MODEL with a USB serial or address:port')
    if PHYSICAL != bool(args.model):
        parser.error('--physical and --model are used together')
    tmp = ROOT / 'target/tmp'
    tmp.mkdir(parents=True, exist_ok=True)
    os.environ['TMPDIR'] = str(tmp)
    require(adb('get-state').strip() == b'device', 'Target is not online')
    emulated = shell('getprop', 'ro.kernel.qemu') == '1'
    if emulated == PHYSICAL:
        raise SafetyStop('Device kind does not match the requested mode')
    SDK = int(shell('getprop', 'ro.build.version.sdk'))
    abi = shell('getprop', 'ro.product.cpu.abi')
    require(abi in ('x86_64', 'arm64-v8a'), 'Unsupported device ABI')
    model = 'emulator'
    if PHYSICAL:
        # Identity is the model the operator named, on either transport. A USB
        # serial must also really be on USB; an address has no device path.
        if ':' not in SERIAL and not adb('get-devpath').strip().startswith(b'usb:'):
            raise SafetyStop('A verified USB transport is required for a USB serial')
        if shell('getprop', 'ro.product.model') != args.model:
            raise SafetyStop('The target does not report the authorized model')
        product = shell('getprop', 'ro.product.model').lower()
        model = re.sub(r'[^a-z0-9]+', '-', product).strip('-')
        if not model or SERIAL.lower() in product:
            model = 'physical'
    DEVICE_LABEL = f'{model}-api{SDK}'
    print(f'{DEVICE_LABEL} ABI={abi}', flush=True)
    return abi


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target_arguments(parser)
    parser.add_argument('--backend', choices=['all', *BACKENDS], default='all')
    args = parser.parse_args()
    abi = select_device(parser, args)
    variants = BACKENDS if args.backend == 'all' else [args.backend]
    require(all((OUTPUT / abi / f'{name}.apk').is_file() for name in variants),
            f'Missing APK for {abi}; build the requested variants first')
    results = [Probe(backend).run(abi) for backend in variants]
    return 0 if all(results) else 1


def cli(main):
    # Allow context managers to restore settings on an ordinary termination.
    signal.signal(signal.SIGTERM, lambda sig, frame: sys.exit(128 + sig))
    try:
        sys.exit(main())
    except (SafetyStop, AssertionError, RuntimeError, OSError, ValueError) as error:
        print('FAIL guard:', str(error).replace(SERIAL or '<unset>', '[device]'), file=sys.stderr)
        sys.exit(1)


if __name__ == '__main__':
    cli(main)
