"""A private Weston in a window of a private X server, driven through XTEST."""

from contextlib import contextmanager

from . import SCREEN, Place, environment, private, running, said, wait_for
from .nested import XTest, managed, xvfb

CONFIG = '''[shell]
panel-position=none
binding-modifier=super
locking=false
animation=none
close-animation=none
startup-animation=none
'''


@contextmanager
def place(logs, screen=SCREEN, x11=False):
    with private() as run, xvfb(run, logs, screen) as (name, auth):
        config = run / 'weston.ini'
        config.write_text(CONFIG)
        args = ['weston', '--backend=x11', '--renderer=pixman', f'--width={screen[0]}',
                f'--height={screen[1]}', '--idle-time=0', '--socket=weston', f'--config={config}',
                *(['--xwayland'] if x11 else [])]
        with running('weston', args, environment(run, DISPLAY=name, XAUTHORITY=auth), logs) as process:
            wait_for('the socket of Weston', (run / 'weston').is_socket, process)
            hand = XTest(name, auth, process, screen)
            shown = {'WAYLAND_DISPLAY': 'weston'}
            if x11:
                shown = {'DISPLAY': said(logs / 'weston.log', 'xserver listening on display ', process)}
                managed(shown['DISPLAY'], None, process)
            yield Place('Weston', environment(run, **shown), logs, hand, hand.picture, hand.watch, screen)

