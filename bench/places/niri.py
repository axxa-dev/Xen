"""A private niri, which is made with Smithay, in a container and driven through XTEST: see `contained.py`. Its windows
float: it would put them into columns, and nobody could stand them beside each other.

The image is built once, in this folder: `podman build -t xen-others -f others.Containerfile`.
"""

from contextlib import contextmanager

from . import SCREEN
from .contained import compositor, smithay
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
def place(logs, screen=SCREEN):
    with compositor('niri', logs, screen, IMAGE, ['niri'], 'wayland-*', smithay(screen),
                    {'.config/niri/config.kdl': SETTINGS}, hand=fitted) as (place, _, _):
        yield place
