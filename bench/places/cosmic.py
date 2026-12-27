"""A private COSMIC, which is made with Smithay, in a container and driven through XTEST: see `contained.py`.

The image is built once: `podman build -t xen-others -f bench/places/others.Containerfile`.
"""

from contextlib import contextmanager

from .contained import SMITHAY, compositor
from .nested import fitted

IMAGE = 'localhost/xen-others'


@contextmanager
def place(logs):
    env = {'COSMIC_BACKEND': 'winit', **SMITHAY}
    with compositor('COSMIC', logs, IMAGE, ['cosmic-comp'], 'wayland-*', env, hand=fitted) as (place, _, _):
        yield place
