"""A private KWin in a container, in a window of a private X server outside, driven through XTEST.

The image is built once: `podman build -t xen-kwin -f bench/places/kwin.Containerfile`. The container has no network. It
is given the runtime directory of the run, where KWin puts the socket its clients outside use, and the one socket of the
private X server.
"""

import os
import subprocess as sp
from contextlib import contextmanager

from . import SCREEN, Place, environment, private, running, wait_for
from .nested import XTest, xvfb

IMAGE = 'localhost/xen-kwin'
# Runs what it is given until that ends or the input does. The input is held by this process alone, so the container
# does not outlive it: podman, which changes its domain and has to gain rights, cannot be told as the others are.
WATCH = 'exec 3<&0; "$@" 3<&- </dev/null & main=$!; (read -r _ <&3; kill $$) & wait $main'


@contextmanager
def place(logs):
    with private() as run, xvfb(run, logs) as (name, auth):
        inside, screen, container = '/run/xen', f'/tmp/.X11-unix/X{name[1:]}', run.name
        env = {'XDG_RUNTIME_DIR': inside, 'HOME': f'{inside}/home', 'LANG': 'C.UTF-8',
               'XAUTHORITY': f'{inside}/{auth.name}', 'KWIN_COMPOSE': 'Q'}
        args = ['podman', 'run', '--rm', '--init', '--interactive', '--pull=never', '--name', container,
                '--network=none', '--http-proxy=false', '--userns=keep-id', '--security-opt=label=disable',
                f'--volume={run}:{inside}', f'--volume={screen}:{screen}',
                *(f'--env={key}={value}' for key, value in env.items()), IMAGE, 'sh', '-c', WATCH, 'sh',
                'dbus-run-session', '--', 'kwin_wayland', f'--x11-display={name}', f'--width={SCREEN[0]}',
                f'--height={SCREEN[1]}', '--socket=kwin', '--no-lockscreen', '--no-global-shortcuts',
                '--no-kactivities']
        # Podman itself keeps its own runtime directory: only what it starts belongs to the run.
        try:
            with running('kwin', args, dict(os.environ), logs, guard=(), stdin=sp.PIPE) as process:
                wait_for('the socket of KWin', (run / 'kwin').is_socket, process, 60)
                hand = XTest(name, auth, process)
                yield Place('KWin', environment(run, WAYLAND_DISPLAY='kwin'), logs, hand, hand.picture)
        finally:
            sp.run(['podman', 'rm', '--force', '--ignore', '--time=2', container], stdout=sp.DEVNULL, check=True)

