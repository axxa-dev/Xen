"""A compositor in a container, in a window of a private X server outside, driven through XTEST.

The container has no network. It is given the runtime directory of the run, where the compositor puts the socket its clients
outside use, and the one socket of the private X server.
"""

import os
import subprocess as sp
from contextlib import contextmanager

from . import Place, environment, private, running, wait_for
from .nested import XTest, xvfb

INSIDE = '/run/place'
# Runs what it is given until that ends or the input does. The input is held by this process alone, so the container
# does not outlive it: podman, which changes its domain and has to gain rights, cannot be told as the others are.
WATCH = 'exec 3<&0; "$@" 3<&- </dev/null & main=$!; (read -r _ <&3; kill $$) & wait $main'


def smithay(screen):
    """What a compositor made with Smithay is told. Its window opens 1280 by 800 times the scale, and nothing below that
    height is ever drawn in it, however large it is made. So it is as tall as the screen from the first."""
    return {'DISPLAY': '{display}', 'LIBGL_ALWAYS_SOFTWARE': 1, 'WINIT_X11_SCALE_FACTOR': screen[1] / 800}


@contextmanager
def container(name, image, command, env, volumes, logs, *more):
    """Runs `command` in a container for as long as the block, with these `volumes` and nothing else of the machine."""
    args = ['podman', 'run', '--rm', '--init', '--interactive', '--pull=never', '--name', name, '--network=none',
            '--http-proxy=false', '--userns=keep-id', '--security-opt=label=disable', *more,
            *(f'--volume={outside}:{within}' for outside, within in volumes.items()),
            *(f'--env={key}={value}' for key, value in env.items()), image, 'sh', '-c', WATCH, 'sh',
            'dbus-run-session', '--', *command]
    # Podman itself keeps its own runtime directory: only what it starts belongs to the run.
    try:
        with running(name.rpartition('-')[2], args, dict(os.environ), logs, guard=(), stdin=sp.PIPE) as process:
            yield process
    finally:
        sp.run(['podman', 'rm', '--force', '--ignore', '--time=2', name], stdout=sp.DEVNULL, check=True)


@contextmanager
def compositor(name, logs, screen, image, command, socket, env=(), files=(), server=(), volumes=None, hand=XTest):
    """The place `name`: `command` with the variables `env`, in whose home directory these `files` are, and that listens on
    the first `socket` the pattern finds. The X server is started with `server` as well, and is worked by such a `hand`.
    `{display}` in the command and in a variable is its number."""
    with private() as run, xvfb(run, logs, screen, *server) as (number, auth):
        for path, text in dict(files).items():
            file = run / 'home' / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)
        inside = {'XDG_RUNTIME_DIR': INSIDE, 'HOME': f'{INSIDE}/home', 'LANG': 'C.UTF-8',
                  'XAUTHORITY': f'{INSIDE}/{auth.name}', **dict(env)}
        door = f'/tmp/.X11-unix/X{number[1:]}'
        shared = {run: INSIDE, door: door, **{run / own: within for own, within in (volumes or {}).items()}}
        for own in volumes or {}:
            # Never the machine's own directory: a socket in it that has the number the compositor takes would be gone.
            (run / own).mkdir()
            (run / own).chmod(0o1777)
        command = [part.replace('{display}', number) for part in command]
        inside = {key: str(value).replace('{display}', number) for key, value in inside.items()}
        with container(f'{run.name}-{name.lower()}', image, command, inside, shared, logs) as process:
            def ready():
                return next((one for one in sorted(run.glob(socket)) if one.is_socket()), None)
            found = wait_for(f'the socket of {name}', ready, process, 60)
            does = hand(number, auth, process, screen)
            env = environment(run, WAYLAND_DISPLAY=found.name)
            yield Place(name, env, logs, does, does.picture, screen=screen), run, process


__all__ = ['INSIDE', 'compositor', 'container', 'environment', 'smithay']
