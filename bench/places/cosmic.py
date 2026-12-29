"""A private COSMIC, which is made with Smithay, in a container and driven through XTEST: see `contained.py`.

The image is built once, in this folder: `podman build -t xen-others -f others.Containerfile`.
"""

from contextlib import contextmanager

from . import SCREEN
from .contained import compositor, smithay
from .nested import fitted

IMAGE = 'localhost/xen-others'


@contextmanager
def place(logs, screen=SCREEN):
    env = {'COSMIC_BACKEND': 'winit', **smithay(screen)}
    with compositor('COSMIC', logs, screen, IMAGE, ['cosmic-comp'], 'wayland-*', env, hand=fitted) as (place, _, _):
        yield place
