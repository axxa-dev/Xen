"""A private X server for a compositor that can live in a window, and input injected into it through XTEST."""

import os
import secrets
import select
import socket
import struct
from contextlib import contextmanager

from PIL import Image
from Xlib import X, display
from Xlib.ext import xtest

from . import LEFT, MIDDLE, RIGHT, SCREEN, environment, running, wait_for


@contextmanager
def xvfb(run, logs):
    """The name of a private X server exactly as large as the screen of the compositor, so the pointer cannot leave
    it, and the file that lets a client in. The server picks its own number and cannot take one that is in use."""
    cookie = secrets.token_bytes(16)

    def entry(family, address):
        parts = (address, b'', b'MIT-MAGIC-COOKIE-1', cookie)
        return struct.pack('>H', family) + b''.join(struct.pack('>H', len(part)) + part for part in parts)
    auth = run / 'xauthority'
    auth.touch(0o600)
    # One entry for any host, which a container needs, and one for this host, the only kind python-xlib looks for.
    auth.write_bytes(entry(0xffff, b'') + entry(256, socket.gethostname().encode()))
    ready, write = os.pipe()
    args = ['Xvfb', '-displayfd', write, '-screen', '0', '{}x{}x24'.format(*SCREEN), '-nolisten', 'tcp', '-noreset',
            '-auth', auth]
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

    BUTTONS = {LEFT: 1, MIDDLE: 2, RIGHT: 3}

    def __init__(self, name, auth, process):
        os.environ['XAUTHORITY'] = str(auth)
        self.x = display.Display(name)
        wait_for('the window of the compositor', self.covered, process)

    def covered(self):
        """Whether the compositor's window covers the X screen: then both have one system of coordinates."""
        for window in self.x.screen().root.query_tree().children:
            if window.get_attributes().map_state == X.IsViewable:
                at = window.get_geometry()
                if (at.x, at.y, at.width, at.height, at.border_width) == (0, 0, *SCREEN, 0):
                    return True
        return False

    def picture(self, path):
        """What the compositor shows. The pointer that the X server draws is not in it."""
        seen = self.x.screen().root.get_image(0, 0, *SCREEN, X.ZPixmap, 0xffffffff)
        Image.frombytes('RGB', SCREEN, seen.data, 'raw', 'BGRX').save(path)

    def inject(self, *event, **where):
        xtest.fake_input(self.x, *event, **where)
        self.x.sync()

    def move(self, x, y):
        self.inject(X.MotionNotify, x=int(x), y=int(y))

    def button(self, code, down):
        self.inject(X.ButtonPress if down else X.ButtonRelease, self.BUTTONS[code])

    def key(self, code, down):
        # An X server numbers keys eight above the kernel.
        self.inject(X.KeyPress if down else X.KeyRelease, code + 8)
