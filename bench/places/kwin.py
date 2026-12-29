"""A private KWin in a container, driven through XTEST: see `contained.py`.

The image is built once, in this folder: `podman build -t xen-kwin -f kwin.Containerfile`. The sockets of an X server that
KWin starts itself lie in a directory of the run too.
"""

from contextlib import contextmanager

from . import SCREEN, environment, wait_for
from .contained import compositor

IMAGE = 'localhost/xen-kwin'
# How many pictures a second the X server counts. KWin gives it one shortly before it wants it shown and waits until it
# is, and a server without a screen counts a picture as begun half its time before: at 60 a second each is shown one too
# late, and every window has 30.
PICTURES = '-fakescreenfps', 600
# A pointer that is led to and fro grows until it covers the screen, for a person who looks for it.
SETTINGS = '[Plugins]\nshakecursorEnabled=false\n'


@contextmanager
def place(logs, screen=SCREEN, x11=False):
    command = ['kwin_wayland', '--x11-display={display}', f'--width={screen[0]}', f'--height={screen[1]}',
               '--socket=kwin', '--no-lockscreen', '--no-global-shortcuts', '--no-kactivities',
               *(['--xwayland'] if x11 else [])]
    with compositor('KWin', logs, screen, IMAGE, command, 'kwin', {'KWIN_COMPOSE': 'Q'}, {'.config/kwinrc': SETTINGS},
                    PICTURES, {'x11': '/tmp/.X11-unix'} if x11 else None) as (place, run, process):
        if x11:
            # Its number means nothing out here, so the socket is named by its path. It asks for no secret.
            server = run / 'x11' / 'X0'
            wait_for('the socket of its X server', server.is_socket, process)
            place.env = environment(run, DISPLAY=server)
        yield place
