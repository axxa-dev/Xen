"""Private desktops to try a program in: a Weston, a Mutter, a GNOME Shell, a KWin, a bare X server.

    with places.open('mutter', logs) as place: ...

A place is one compositor with a screen of its own, a runtime directory made for the run and removed after it, and a
pointer and a keyboard that only this program moves. What runs in it gets an environment written here from nothing:
no display, bus or home directory of the session this was started from can be reached by accident.

A whole program is tried from a shell with `python3 -B places`; see `trial.py`. This folder is the same in every project
that has it: it is changed in the site-kit, and `kit.js update` copies it.
"""

import importlib

import queue
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import threading
import time
from contextlib import contextmanager, nullcontext
from pathlib import Path

SCREEN = (1280, 960)
# Buttons and keys have the numbers the kernel gives them, in every place. The last two lie at the side of a mouse.
LEFT, RIGHT, MIDDLE, BACK, FORWARD = 0x110, 0x111, 0x112, 0x113, 0x114
# The keys of a keyboard as the United States have it, and what they write with shift.
KEYS = {name: first + at for first, names in (
    (1, 'Escape 1 2 3 4 5 6 7 8 9 0 - = BackSpace Tab q w e r t y u i o p [ ] Return ctrl a s d f g h j k l ; \' `'),
    (42, 'shift \\ z x c v b n m , . /'), (56, 'alt Space CapsLock F1 F2 F3 F4 F5 F6 F7 F8 F9 F10'), (87, 'F11 F12'),
    (100, 'altgr'), (102, 'Home Up PageUp Left Right End Down PageDown Insert Delete'), (125, 'super'), (127, 'Menu'),
) for at, name in enumerate(names.split())}
SHIFTED = dict(zip('~!@#$%^&*()_+{}|:"<>?', "`1234567890-=[]\\;',./"))
NAMED = {' ': 'Space', '\n': 'Return', '\t': 'Tab'}


def wait_for(what, ready, process=None, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process and process.poll() is not None:
            raise RuntimeError(f'{what}: the program ended with {process.returncode}')
        value = ready()
        if value:
            return value
        time.sleep(.02)
    raise RuntimeError(f'timed out waiting for {what}')


def open(name, logs, **options):
    """The place called `name`: `weston`, `mutter`, `shell` or `kwin`, also with `-x11`, where what runs in it is a client
    of the compositor's own X server; or `x11`, an X server alone; or `labwc`, `niri` or `cosmic`. What runs in it writes
    its logs into `logs`. Each takes a `screen` of another size, and what its own file says."""
    name, nested, _ = name.partition('-x11')
    if nested:
        options['x11'] = True
    return importlib.import_module(f'.{name}', __package__).place(Path(logs), **options)


@contextmanager
def private():
    """A directory for one run, mode 700. It is removed at the end, and only when it is still the directory made here. It
    stays when this process is killed outright; nothing then runs in it."""
    for told in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(told, lambda number, _: sys.exit(128 + number))
    run = Path(tempfile.mkdtemp(prefix='place-'))
    made = run.lstat()
    (run / 'home').mkdir()
    try:
        yield run
    finally:
        now = run.lstat()
        if (now.st_dev, now.st_ino) != (made.st_dev, made.st_ino):
            raise RuntimeError(f'{run} is not the directory this run made: left alone')
        shutil.rmtree(run)


def environment(run, **more):
    """The settings of GNOME lie in a file of the run: what one program writes there reaches the others."""
    return {'PATH': '/usr/bin:/usr/sbin', 'LANG': 'C.UTF-8', 'HOME': str(run / 'home'), 'XDG_RUNTIME_DIR': str(run),
            'GSETTINGS_BACKEND': 'keyfile', **{key: str(value) for key, value in more.items()}}


def said(log, words, process):
    """What stands after `words` in a log, once it was written."""
    def found():
        for line in log.read_text(errors='replace').splitlines():
            if words in line:
                return line.partition(words)[2].split()[0].rstrip(',')
    return wait_for(f'"{words}" in {log}', found, process)


# What a program is started through so that it ends when this process is killed: the kernel tells it then. The kernel
# forgets that for a program which changes its SELinux domain as it starts, as the bus would; one that may gain no
# rights does not change it.
GUARD = ('setpriv', '--pdeathsig', 'TERM', '--no-new-privs')


@contextmanager
def running(name, args, env, logs, guard=GUARD, stdin=sp.DEVNULL, **options):
    """A program that lives as long as the block."""
    with (logs / f'{name}.log').open('wb') as log:
        process = sp.Popen([*guard, *map(str, args)], env=env, stdin=stdin, stdout=log, stderr=sp.STDOUT, **options)
        try:
            yield process
            if process.poll() is not None:
                raise RuntimeError(f'{name} ended by itself with {process.returncode}; see {logs}')
        finally:
            ended(process)


def ended(process, pause=8):
    """Ends a program, and says with what."""
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(pause)
        except sp.TimeoutExpired:
            process.kill()
            process.wait()
    return process.returncode


# A bus that starts nothing: the services of a desktop are not wanted here.
BUS = '''<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>{address}</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
'''


@contextmanager
def bus(run, logs):
    """The address of a private session bus."""
    address, config = f'unix:path={run}/bus', run / 'bus.conf'
    config.write_text(BUS.format(address=address))
    args = ['dbus-daemon', '--nofork', f'--config-file={config}']
    with running('bus', args, environment(run), logs) as process:
        wait_for('the private bus', (run / 'bus').is_socket, process)
        yield address


class Client:
    """A program in a place, read line by line. Every line keeps the moment it came."""

    def __init__(self, args, env, log):
        self.log = log.open('w')
        self.process = sp.Popen(list(map(str, args)), env=env, stdin=sp.PIPE, stdout=sp.PIPE, stderr=self.log,
                                text=True)
        self.lines = queue.Queue()
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        for line in self.process.stdout:
            now = time.monotonic()
            self.log.write(f'{now:.4f} {line}')
            self.lines.put((now, line.rstrip('\n')))

    def tell(self, line):
        self.process.stdin.write(line + '\n')
        self.process.stdin.flush()

    def hear(self, holds, timeout):
        """The first line that `holds`, with its moment and what was said before it; None when it does not come."""
        deadline, before = time.monotonic() + timeout, []
        while (left := deadline - time.monotonic()) > 0:
            try:
                when, line = self.lines.get(timeout=left)
            except queue.Empty:
                break
            if holds(line):
                return when, line, before
            before.append(line)
        self.missed = before
        return None

    def until(self, what, holds, timeout=5):
        heard = self.hear(holds, timeout)
        if heard is None:
            raise AssertionError(f'{what}: not reported; it said {self.missed[-6:]}')
        return heard

    def quiet(self, pause=.15):
        """What was said until nothing came for a while."""
        said = []
        while True:
            try:
                said.append(self.lines.get(timeout=pause)[1])
            except queue.Empty:
                return said

    def close(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            try:
                self.process.wait(5)
            except sp.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.reader.join(2)
        self.log.close()


class Place:
    """An open place: what its clients need in their environment, and a pointer and a keyboard.

    `hand` is how input gets in; it has `move(x, y)`, `button(code, down)`, `wheel(down, right)` and `key(code, down)`.
    `eye`, where there is one, writes a picture of the screen into a file; `watch(seconds, folder, act)` does `act`, and
    writes every picture the screen shows from then on for so long, by its moment. It returns how often it looked, if it
    had to look. The first `screen` has that size; all of them lie beside one another, `wide` together. `bus` is where the
    compositor can be asked, if it can.
    """

    def __init__(self, name, env, logs, hand, eye=None, watch=None, screen=SCREEN, wide=None, bus=None):
        self.name, self.env, self.logs, self.hand, self.at, self.started = name, env, logs, hand, None, 0
        self.eye, self.watch, self.screen, self.wide, self.bus = eye, watch, screen, wide or screen[0], bus

    def gives_up(self, taken=False):
        """Whether Escape ends a drag, and the program is told so: of the Wayland compositors in Mutter and KWin, and for a
        client of an X server the engine sees to it itself. niri says the same of it as of letting go, so there it is
        known only over what would have `taken` it."""
        return 'DISPLAY' in self.env or self.name in ('Mutter', 'GNOME', 'KWin') or taken and self.name == 'niri'

    @contextmanager
    def client(self, program, *args, **more):
        self.started += 1
        log = self.logs / f'{self.started}-{Path(program).name}.log'
        client = Client([program, *args], dict(self.env, **more), log)
        try:
            yield client
        finally:
            client.close()

    @contextmanager
    def session(self):
        """What is started in the block has a session bus: that of the compositor, or one made for it."""
        before = self.env
        own = nullcontext(self.bus) if self.bus else bus(Path(before['XDG_RUNTIME_DIR']), self.logs)
        with own as address:
            self.env = dict(before, DBUS_SESSION_BUS_ADDRESS=address)
            try:
                yield address
            finally:
                self.env = before

    def move(self, x, y):
        assert 0 <= x < self.wide and 0 <= y < self.screen[1], f'{x},{y} is not on the screen'
        self.hand.move(x, y)
        self.at = (x, y)

    def glide(self, x, y, steps=12, pause=.01):
        """Goes there in steps, as a hand does: what follows a pointer often begins only after some distance."""
        (fx, fy) = self.at
        for step in range(1, steps + 1):
            self.move(round(fx + (x - fx) * step / steps), round(fy + (y - fy) * step / steps))
            time.sleep(pause)

    def press(self, button=LEFT):
        self.hand.button(button, True)

    def release(self, button=LEFT):
        self.hand.button(button, False)

    def click(self, x, y, button=LEFT, times=1):
        self.move(x, y)
        time.sleep(.08)
        for _ in range(times):
            self.press(button)
            time.sleep(.05)
            self.release(button)
            time.sleep(.05)

    def drag(self, start, end, button=LEFT):
        """Takes what lies at `start` to `end`."""
        self.move(*start)
        time.sleep(.1)
        self.press(button)
        time.sleep(.1)
        self.glide(*end, steps=20)
        time.sleep(.1)
        self.release(button)

    def wheel(self, down, right=0):
        """Turns the wheel by so many steps; up and to the left are below zero."""
        self.hand.wheel(down, right)

    def key(self, code, down):
        self.hand.key(code, down)

    def tap(self, key, held=.05):
        """Presses a key for as long as a hand does, by its number, or some by their names: `ctrl+shift+Left`. One that ends
        a drag from Mutter's X server and is up again within a few milliseconds is down for good there: Mutter does not
        pass on that it came up."""
        codes = [key] if isinstance(key, int) else [KEYS[name] for name in key.split('+')]
        for code in codes:
            self.key(code, True)
        time.sleep(held)
        for code in reversed(codes):
            self.key(code, False)

    def write(self, text):
        """Types what is on the keys."""
        for letter in text:
            low = SHIFTED.get(letter, letter.lower())
            self.tap(f'shift+{low}' if low != letter else NAMED.get(letter, letter), .01)
