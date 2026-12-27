"""A private niri, which is made with Smithay, in a container and driven through XTEST: see `contained.py`. Its windows
float: it would put them into columns, and nobody could stand them beside each other.

The image is built once: `podman build -t xen-others -f bench/places/others.Containerfile`.
"""

from contextlib import contextmanager

from .contained import SMITHAY, compositor
from .nested import fitted

IMAGE = 'localhost/xen-others'
SETTINGS = '''
output "winit" { scale 1; }
layout {
    gaps 0
    focus-ring { off; }
    border { off; }
    background-color "#000000"
}
window-rule { open-floating true; }
animations { off; }
hotkey-overlay { skip-at-startup; }
gestures { hot-corners { off; }; }
'''


@contextmanager
def place(logs):
    with compositor('niri', logs, IMAGE, ['niri'], 'wayland-*', SMITHAY, {'.config/niri/config.kdl': SETTINGS},
                    hand=fitted) as (place, _, _):
        yield place
