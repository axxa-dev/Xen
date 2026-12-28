"""A private labwc, which is made with wlroots, in a container and driven through XTEST: see `contained.py`.

The image is built once, in this folder: `podman build -t xen-others -f others.Containerfile`.
"""

from contextlib import contextmanager

from . import SCREEN
from .contained import compositor
from .nested import fitted

IMAGE = 'localhost/xen-others'
SETTINGS = '''<?xml version="1.0"?>
<labwc_config>
  <core><gap>0</gap></core>
  <placement><policy>cascade</policy></placement>
  <resistance><screenEdgeStrength>0</screenEdgeStrength><windowEdgeStrength>0</windowEdgeStrength></resistance>
  <snapping><range>0</range></snapping>
</labwc_config>
'''


@contextmanager
def place(logs, screen=SCREEN):
    env = {'WLR_BACKENDS': 'x11', 'WLR_RENDERER': 'pixman', 'WLR_X11_OUTPUTS': 1}
    with compositor('labwc', logs, screen, IMAGE, ['labwc'], 'wayland-*', {'DISPLAY': '{display}', **env},
                    {'.config/labwc/rc.xml': SETTINGS}, hand=fitted) as (place, _, _):
        yield place
