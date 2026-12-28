"""Drive the `window` example on X11 against a real window manager; see docs/development.md.

A private Xvfb holds a Weston whose Xwayland module manages X11 windows: it frames them, maximizes them, covers the
screen with them and moves them by a press. The example is told what to do on its standard input, input is injected
into the outer server, and what the host reports is read from the example's standard output.
With --fit, try oversized windows beside a panel on Mutter and KWin, native and on X11, then on a bare X server.
"""

import argparse
import os
import queue
import re
import subprocess as sp
import sys
import threading
import time
from contextlib import contextmanager
from pathlib import Path

from Xlib import X, Xatom, display
from Xlib.protocol import event as xevent

SCREEN = (1200, 900)
REPORT = re.compile(
    r'window size=(?P<w>[\d.]+)x(?P<h>[\d.]+) position=(?P<position>\S+) scale=(?P<scale>[\d.]+) '
    r'maximized=(?P<maximized>\d) minimized=(?P<minimized>\d) fullscreen=(?P<fullscreen>\d) '
    r'focused=(?P<focused>\d) visible=(?P<visible>\d) dark=(?P<dark>\w+) buttons=(?P<buttons>[\w,]*:[\w,]*)')


def wait_for(what, ready, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = ready()
        if value:
            return value
        time.sleep(.05)
    raise RuntimeError(f'timed out waiting for {what}')


@contextmanager
def background(args, log, **kw):
    with open(log, 'wb') as stream:
        proc = sp.Popen(args, stdout=stream, stderr=sp.STDOUT, **kw)
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(3)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.wait()


class App:
    """The example, with what it reported so far."""

    def __init__(self, binary, words, env, log):
        self.log = open(log, 'w')
        self.proc = sp.Popen([binary, *words], env=env, stdin=sp.PIPE, stdout=sp.PIPE, stderr=self.log, text=True)
        self.lines = queue.Queue()
        self.state = None
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.proc.stdout:
            self.log.write(line)
            self.lines.put(line.rstrip('\n'))

    def tell(self, line):
        self.proc.stdin.write(line + '\n')
        self.proc.stdin.flush()

    def take(self, timeout):
        """One more report, or None when none came in time. A report of the window updates `state`."""
        try:
            line = self.lines.get(timeout=timeout)
        except queue.Empty:
            return None
        found = REPORT.fullmatch(line)
        if found:
            state = found.groupdict()
            self.state = {
                'size': (float(state['w']), float(state['h'])),
                'position': None if state['position'] == 'none' else tuple(map(int, state['position'].split(','))),
                **{k: state[k] == '1' for k in ('maximized', 'minimized', 'fullscreen', 'focused', 'visible')},
                'scale': float(state['scale']),
            }
        return line

    def until(self, what, holds, timeout=6):
        """Reads reports until `holds(state, line)`; the lines read are returned."""
        seen = []
        deadline = time.monotonic() + timeout
        while True:
            if self.state is not None and holds(self.state, seen[-1] if seen else ''):
                return seen
            left = deadline - time.monotonic()
            line = self.take(left) if left > 0 else None
            if line is None:
                raise AssertionError(f'{what}: not reported; state {self.state}; last lines {seen[-4:]}')
            seen.append(line)

    def line(self, what, holds, timeout=6):
        """Reads reports until one line satisfies `holds`, and returns it."""
        deadline = time.monotonic() + timeout
        seen = []
        while True:
            left = deadline - time.monotonic()
            line = self.take(left) if left > 0 else None
            if line is None:
                raise AssertionError(f'{what}: not reported; last lines {seen[-4:]}')
            seen.append(line)
            if holds(line):
                return line

    def settle(self, quiet=.8):
        """Reads until the window says nothing for a while: a window manager answers in several steps."""
        while self.take(quiet) is not None:
            pass
        return self.state

    def close(self):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait()
        self.log.close()


class Source:
    """A program that drags files over a window, as the XDND convention has it."""

    def __init__(self, name, target, uris):
        self.d = display.Display(name)
        self.target = self.d.create_resource_object('window', target)
        self.window = self.d.screen().root.create_window(0, 0, 1, 1, 0, X.CopyFromParent)
        self.uris = uris
        self.atom = self.d.intern_atom
        self.window.set_selection_owner(self.atom('XdndSelection'), X.CurrentTime)
        self.d.sync()

    def send(self, kind, data):
        message = xevent.ClientMessage(window=self.target, client_type=self.atom(kind),
                                       data=(32, [self.window.id, *data]))
        self.target.send_event(message)
        self.d.sync()

    def answer(self, kind, timeout=4):
        """Waits for a message of `kind` from the target, serving its request for the list meanwhile."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if not self.d.pending_events():
                time.sleep(.02)
                continue
            event = self.d.next_event()
            if event.type == X.SelectionRequest:
                event.requestor.change_property(event.property, event.target, 8, self.uris)
                event.requestor.send_event(xevent.SelectionNotify(
                    time=event.time, requestor=event.requestor, selection=event.selection, target=event.target,
                    property=event.property))
                self.d.sync()
            elif event.type == X.ClientMessage and event.client_type == self.atom(kind):
                return event.data[1]
        raise AssertionError(f'the window never answered {kind}')

    def drag(self, at):
        self.send('XdndEnter', [5 << 24, self.atom('text/uri-list'), 0, 0])
        self.send('XdndPosition', [0, at[0] << 16 | at[1], X.CurrentTime, self.atom('XdndActionCopy')])
        return self.answer('XdndStatus')[1]

    def drop(self):
        self.send('XdndDrop', [0, X.CurrentTime, 0, 0])
        return self.answer('XdndFinished')[1]

    def leave(self):
        self.send('XdndLeave', [0, 0, 0, 0])


def named(env, title):
    """The window with this title, once the window manager shows it."""
    found = wait_for(f'the window named {title}', lambda: sp.run(
        ['xdotool', 'search', '--name', f'^{title}$'], env=env, text=True, capture_output=True).stdout.split())
    return int(found[0])


def properties(name, window):
    return sp.check_output(['xprop', '-display', name, '-id', str(window)], text=True, timeout=8)


def check(ok, what):
    if not ok:
        raise AssertionError(what)
    print(f'ok   {what}')


def exercise(binary, backend, out, outer, inner):
    env = {k: v for k, v in os.environ.items() if k not in ('WAYLAND_DISPLAY', 'WAYLAND_SOCKET')}
    env['DISPLAY'] = inner
    xdo = lambda *args: sp.check_output(['xdotool', *map(str, args)], env=dict(env, DISPLAY=outer), text=True,
                                         timeout=8)
    app = App(binary, [backend], env, out / f'{backend}.log')
    try:
        app.until('the window opens', lambda s, _: s['visible'] and s['size'] == (480., 320.))
        app.tell('title Probe')
        window = named(env, 'Probe')
        told = properties(inner, window)
        check('_NET_WM_NAME(UTF8_STRING) = "Probe"' in told, 'the title is the one asked for')
        check('WM_CLASS(STRING) = "window", "window"' in told, 'the class is the name of the program')
        check(f'_NET_WM_PID(CARDINAL) = {app.proc.pid}' in told, 'the window names its process')
        check('WM_DELETE_WINDOW, _NET_WM_PING' in told, 'the window answers a request to close and a ping')
        check('program specified minimum size: 200 by 120' in told, 'the window manager knows the smallest size')
        check('_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_NORMAL' in told, 'the window is an ordinary one')

        state = app.settle()
        x, y = state['position']
        extents = re.compile(r'_NET_FRAME_EXTENTS\(CARDINAL\) = (.*)')
        frame = wait_for('the frame of the window manager', lambda: extents.search(properties(inner, window)))
        frame = [int(n) for n in frame[1].split(', ')]
        # The corner reported is the frame's; the surface begins inside it.
        inside = (x + frame[0], y + frame[2])

        xdo('mousemove', inside[0] + 240, inside[1] + 200, 'click', 1)
        app.until('a press takes the keyboard', lambda s, line: s['focused'])
        print('ok   a press takes the keyboard')
        xdo('key', 'a')
        down = app.line('a key goes down', lambda line: line.startswith('key down'))
        check('Character("a")' in down and 'text: Some("a")' in down, 'a key is the letter the layout prints')
        app.line('the letter is typed', lambda line: line == 'text "a"')
        xdo('key', 'shift+b')
        app.line('shift raises a letter', lambda line: line == 'text "aB"')
        print('ok   shift raises a letter')
        xdo('keydown', 'c')
        repeated = app.line('a held key repeats', lambda line: line.startswith('key down') and 'repeat: true' in line,
                            timeout=4)
        xdo('keyup', 'c')
        check('Character("c")' in repeated, 'a held key repeats without coming up')
        app.line('the key comes up once', lambda line: line.startswith('key up') and 'Character("c")' in line)
        xdo('key', 'BackSpace')
        app.settle()

        app.tell('maximize on')
        app.until('maximized', lambda s, _: s['maximized'] and s['size'][0] > 1000)
        print(f"ok   maximized: {app.state['size']}")
        app.tell('maximize off')
        app.until('restored', lambda s, _: not s['maximized'] and s['size'] == (480., 320.))
        print('ok   restored to the size it had')
        app.tell('fullscreen on')
        app.until('full screen', lambda s, _: s['fullscreen'] and s['size'] == tuple(map(float, SCREEN)))
        print('ok   covers the screen')
        app.tell('fullscreen off')
        app.until('a window again', lambda s, _: not s['fullscreen'] and s['size'] == (480., 320.))
        print('ok   a window again')
        app.tell('size 600 400')
        app.until('resized on request', lambda s, _: s['size'] == (600., 400.))
        print('ok   takes the size asked for')

        # A press on the strip at the top hands the window to the window manager, which moves it.
        state = app.settle()
        x, y = state['position']
        grip = (x + frame[0] + 300, y + frame[2] + 20)
        xdo('mousemove', *grip, 'mousedown', 1)
        for step in range(1, 9):
            xdo('mousemove', grip[0] + step * 10, grip[1] + step * 5)
            time.sleep(.03)
        xdo('mouseup', 1)
        moved = app.settle()
        check(moved['position'] == (x + 80, y + 40) and moved['size'] == (600., 400.),
              f"a press on the strip moves the window by the pointer's travel: {(x, y)} to {moved['position']}")

        # A press on the lower right corner resizes it.
        x, y = moved['position']
        grip = (x + frame[0] + 597, y + frame[2] + 397)
        xdo('mousemove', *grip, 'mousedown', 1)
        for step in range(1, 9):
            xdo('mousemove', grip[0] + step * 10, grip[1] + step * 5)
            time.sleep(.03)
        xdo('mouseup', 1)
        grown = app.settle()
        check(grown['size'] == (680., 440.), f"a press on a corner resizes the window: {grown['size']}")

        # Files held over the window, refused nowhere by this example, and dropped.
        source = Source(inner, window, b'file:///tmp/first%20file.txt\r\nfile:///tmp/second\r\n')
        x, y = grown['position']
        check(source.drag((x + frame[0] + 100, y + frame[2] + 150)) & 1 == 1, 'files held over the window are accepted')
        app.line('the application hears of the files', lambda line: line == 'files over')
        check(source.drop() & 1 == 1, 'the source is told its files were taken')
        dropped = app.line('the files arrive', lambda line: line.startswith('files dropped'))
        check(dropped == 'files dropped ["/tmp/first file.txt", "/tmp/second"] at 100,150',
              f'the names arrive decoded, at the place they were held: {dropped}')
        source.drag((x + frame[0] + 50, y + frame[2] + 50))
        app.line('files come again', lambda line: line == 'files over')
        source.leave()
        app.line('files that leave are gone', lambda line: line == 'files gone')
        print('ok   files that leave are gone')

        # The window manager asks the window to close.
        d = display.Display(inner)
        target = d.create_resource_object('window', window)
        target.send_event(xevent.ClientMessage(
            window=target, client_type=d.intern_atom('WM_PROTOCOLS'),
            data=(32, [d.intern_atom('WM_DELETE_WINDOW'), X.CurrentTime, 0, 0, 0])))
        d.sync()
        check(app.proc.wait(5) == 0, 'a request to close ends the run')
    finally:
        app.close()


def frameless(binary, out, inner):
    env = {k: v for k, v in os.environ.items() if k not in ('WAYLAND_DISPLAY', 'WAYLAND_SOCKET')}
    env['DISPLAY'] = inner
    app = App(binary, ['software', 'frameless'], env, out / 'frameless.log')
    try:
        app.until('the window opens', lambda s, _: s['visible'])
        app.tell('title Bare')
        window = named(env, 'Bare')
        told = properties(inner, window)
        check('_MOTIF_WM_HINTS(_MOTIF_WM_HINTS) = 0x2, 0x0, 0x0, 0x0, 0x0' in told,
              'a window that paints its own frame asks for none')
        app.tell('close')
        check(app.proc.wait(5) == 0, 'the application closes its window')
    finally:
        app.close()


def fitting(binary, out, backends):
    """The first report must agree with the whole content that can be seen, also for a window of one size."""
    from contextlib import ExitStack

    from PIL import Image, ImageChops

    import places

    width, height = places.SCREEN
    bar = 48

    def content(picture):
        """Where the example is seen: its strip, and its page as far down as that goes, also in a panel's shadow."""
        apart = ImageChops.difference(picture, Image.new('RGB', picture.size, (0x40, 0x60, 0xa0))).convert('L')
        strip = apart.point(lambda levels: 0 if levels else 255).getbbox()
        if not strip:
            return None
        left, top, right, foot = strip
        page = lambda pixel: all(abs(a - b) < 8 for a, b in zip(pixel, (0x20, 0x30, 0x40)))
        while foot < picture.height and page(picture.getpixel(((left + right) // 2, foot))):
            foot += 1
        return left, top, right, foot

    def opens(place, native, backend, words):
        env = {'WAYLAND_DISPLAY': native} if native else {}
        name = f'{place.name} {"native" if native else "X11"} {backend} {words}'
        end = height if place.name == 'X11' else height - bar
        framed = end < height and 'frameless' not in words
        picture = place.logs / f'{name}.png'
        with place.client(binary, backend, 'fit', *words.split(), **env) as client:
            _, line, before = client.until('first size', REPORT.match, 15)
            if not native:
                work = 'work unknown' if end == height else f'work 0 0 {width} {end}'
                assert work in before, f'{name}: wanted {work}, got {before}'
            first = REPORT.match(line)
            size = w, h = tuple(round(float(first[k]) * float(first['scale'])) for k in ('w', 'h'))
            assert 0 < w <= width and 0 < h <= end, f'{name}: first size {size} exceeds {width} by {end}'
            if 'x500' in words:
                assert h == 500, f'{name}: the shorter side changed to {h}'
            elif not framed:
                assert size == (width, end), f'{name}: {size} does not fill the free part'

            def whole():
                place.eye(picture)
                with Image.open(picture) as image:
                    box = content(image.convert('RGB'))
                if box:
                    left, top, right, foot = box
                    return (right - left, foot - top) == size and foot <= end and (top > 0 or not framed)

            places.wait_for(f'{name}: all of {size} above the panel', whole, client.process)
            for said in client.quiet():
                later = REPORT.match(said)
                assert not later or later.group('w', 'h') == first.group('w', 'h'), f'{name}: {line} then {said}'
            client.tell('close')
            check(client.process.wait(5) == 0, f'{name}: first size {w} by {h}, all seen')

    for desktop in ('mutter', 'kwin', 'x11'):
        logs = out / desktop
        logs.mkdir(exist_ok=True)
        where = desktop if desktop == 'x11' else desktop + '-x11'
        with places.open(where, logs) as place, ExitStack() as opened:
            if desktop != 'x11':
                # A KWin starts its X server for the first program that needs it, and says what is free only as that
                # changes: somebody has to be there before the panel is.
                area = ['xprop', '-root', '-spy', '_NET_WORKAREA']
                opened.enter_context(places.running('area', area, place.env, logs))
                env = dict(place.env)
                if desktop == 'kwin':
                    env.update(WAYLAND_DISPLAY='kwin', GDK_BACKEND='wayland')
                    del env['DISPLAY']
                panel = Path(__file__).with_name('places') / 'panel.py'
                process = opened.enter_context(places.running('panel', [sys.executable, panel, bar], env, logs))
                left = f'0, 0, {width}, {height - bar}'
                places.wait_for('room for the panel', lambda: left in (logs / 'area.log').read_text(), process)
            for native in ([''] if desktop == 'x11' else [desktop, '']):
                for backend in backends:
                    for words in ('1600x1200', '1600x1200 fixed', '1600x1200 frameless', '1600x500'):
                        opens(place, native, backend, words)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary')
    parser.add_argument('out')
    parser.add_argument('--backends', default='software')
    parser.add_argument('--fit', action='store_true', help='check the first size beside a panel instead')
    args = parser.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    if args.fit:
        return fitting(args.binary, out, args.backends.split(','))
    read, write = os.pipe()
    with background(['Xvfb', '-displayfd', str(write), '-screen', '0', f'{SCREEN[0]}x{SCREEN[1]}x24', '-nolisten',
                     'tcp'], out / 'xvfb.log', pass_fds=[write]):
        os.close(write)
        outer = ':' + os.read(read, 16).decode().strip()
        env = dict(os.environ, DISPLAY=outer)
        env.pop('WAYLAND_DISPLAY', None)
        weston = ['weston', '--no-config', '--backend=x11', '--shell=desktop', '--xwayland', '--renderer=pixman',
                  f'--width={SCREEN[0]}', f'--height={SCREEN[1]}', '--idle-time=0', f'--socket=xen-window-{os.getpid()}']
        with background(weston, out / 'weston.log', env=env):
            listening = re.compile(r'xserver listening on display (:\d+)')
            inner = wait_for('the window manager', lambda: listening.search((out / 'weston.log').read_text()))[1]
            for backend in args.backends.split(','):
                print(f'== {backend}')
                exercise(args.binary, backend, out, outer, inner)
            print('== frameless')
            frameless(args.binary, out, inner)
    print('window: every operation answered')


if __name__ == '__main__':
    try:
        main()
    except (AssertionError, RuntimeError, sp.SubprocessError) as error:
        print(f'FAIL {error}', file=sys.stderr)
        sys.exit(1)
