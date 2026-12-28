"""A private X server for a compositor that can live in a window, and input injected into it through XTEST."""

import os
import secrets
import select
import socket
import struct
import time
from contextlib import contextmanager

from PIL import Image
from Xlib import X, display
from Xlib.ext import xtest

from . import BACK, FORWARD, LEFT, MIDDLE, RIGHT, environment, running, wait_for


@contextmanager
def xvfb(run, logs, screen, *more):
    """The name of a private X server exactly as large as the screen of the compositor, so the pointer cannot leave
    it, and the file that lets a client in. The server picks its own number and cannot take one that is in use. It is
    started with `more` as well."""
    cookie = secrets.token_bytes(16)

    def entry(family, address):
        parts = (address, b'', b'MIT-MAGIC-COOKIE-1', cookie)
        return struct.pack('>H', family) + b''.join(struct.pack('>H', len(part)) + part for part in parts)
    auth = run / 'xauthority'
    auth.touch(0o600)
    # One entry for any host, which a container needs, and one for this host, the only kind python-xlib looks for.
    auth.write_bytes(entry(0xffff, b'') + entry(256, socket.gethostname().encode()))
    ready, write = os.pipe()
    args = ['Xvfb', '-displayfd', write, '-screen', '0', '{}x{}x24'.format(*screen), '-nolisten', 'tcp', '-noreset',
            '-auth', auth, *more]
    with running('xvfb', args, environment(run), logs, pass_fds=[write]):
        os.close(write)
        # The number and the end of its line come in two writes, and a server that cannot make the second one dies.
        number = b''
        while not number.endswith(b'\n'):
            part = os.read(ready, 16) if select.select([ready], [], [], 20)[0] else b''
            if not part:
                raise RuntimeError(f'no private X server; see {logs}')
            number += part
        os.close(ready)
        yield f':{int(number)}', auth


class XTest:
    """The hand of a nested compositor: what is injected into the X server reaches it as the input of its window."""

    BUTTONS = {LEFT: 1, MIDDLE: 2, RIGHT: 3, BACK: 8, FORWARD: 9}

    def __init__(self, name, auth, process, screen, fits=False):
        os.environ['XAUTHORITY'] = str(auth)
        self.x = display.Display(name)
        self.screen, self.fits = screen, fits
        wait_for('the window of the compositor', self.covered, process)

    def covered(self):
        """Whether the compositor's window covers the X screen: then both have one system of coordinates."""
        for window in self.x.screen().root.query_tree().children:
            if window.get_attributes().map_state == X.IsViewable:
                at = window.get_geometry()
                if (at.x, at.y, at.width, at.height, at.border_width) == (0, 0, *self.screen, 0):
                    return True
        if self.fits:
            self.fit()
        return False

    def fit(self):
        """Gives the compositor's window the size of the screen, and the keyboard. There is no window manager that would."""
        for window in self.x.screen().root.query_tree().children:
            if window.get_attributes().map_state == X.IsViewable:
                window.configure(x=0, y=0, width=self.screen[0], height=self.screen[1], border_width=0)
                window.set_input_focus(X.RevertToParent, X.CurrentTime)
        self.x.sync()

    def picture(self, path):
        """What the compositor shows. The pointer that the X server draws is not in it."""
        Image.frombytes('RGB', self.screen, self.seen(), 'raw', 'BGRX').save(path)

    def seen(self):
        return self.x.screen().root.get_image(0, 0, *self.screen, X.ZPixmap, 0xffffffff).data

    def watch(self, seconds, folder, act):
        act()
        looks, seen, until = 1, [(time.monotonic_ns(), self.seen())], time.monotonic() + seconds
        while time.monotonic() < until:
            looks += 1
            now = time.monotonic_ns(), self.seen()
            if now[1] != seen[-1][1]:
                seen.append(now)
        for at, pixels in seen:
            Image.frombytes('RGB', self.screen, pixels, 'raw', 'BGRX').save(f'{folder}/{at}.png')
        return looks

    def inject(self, *event, **where):
        xtest.fake_input(self.x, *event, **where)
        self.x.sync()

    def move(self, x, y):
        self.inject(X.MotionNotify, x=int(x), y=int(y))

    def button(self, code, down):
        self.inject(X.ButtonPress if down else X.ButtonRelease, self.BUTTONS[code])

    def wheel(self, down, right):
        # A step is a button of its own there: up, down, left and right are the fourth to the seventh.
        for button, steps in (5 if down > 0 else 4, down), (7 if right > 0 else 6, right):
            for _ in range(abs(steps)):
                self.inject(X.ButtonPress, button)
                self.inject(X.ButtonRelease, button)

    def key(self, code, down):
        # An X server numbers keys eight above the kernel.
        self.inject(X.KeyPress if down else X.KeyRelease, code + 8)


def managed(name, auth, process):
    """Waits until a window manager is there. One that comes with the X server a program starts by connecting to it may
    come after the program's first window, and never shows that."""
    os.environ['XAUTHORITY'] = str(auth or '')
    server = display.Display(name)
    try:
        check = server.intern_atom('_NET_SUPPORTING_WM_CHECK')
        wait_for('the window manager', lambda: server.screen().root.get_full_property(check, X.AnyPropertyType), process)
    finally:
        server.close()


def fitted(name, auth, process, screen):
    """The hand of a compositor that opens a window of a size of its own."""
    return XTest(name, auth, process, screen, fits=True)
