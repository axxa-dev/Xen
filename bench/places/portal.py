"""What a person chose for every program, as it reaches them: the portal that says it is the system's own, on a private bus,
with the backend for GTK behind it.

    with place.session(), portal.opened(place): portal.choose(place, portal.SCHEME, 'prefer-dark')

The settings lie in a file of the run, so what is chosen here reaches a program the way it does on any desktop.
"""

import subprocess as sp
from contextlib import contextmanager
from pathlib import Path

from . import running, wait_for

PORTAL, BACKEND = 'org.freedesktop.portal.Desktop', 'org.freedesktop.impl.portal.desktop.gtk'
PROGRAMS = Path('/usr/libexec')
SCHEME = ('org.gnome.desktop.interface', 'color-scheme')
BUTTONS = ('org.gnome.desktop.wm.preferences', 'button-layout')


def choose(place, setting, value):
    sp.run(['gsettings', 'set', *setting, value], env=place.env, check=True, capture_output=True, timeout=20)


def owned(place, name):
    said = sp.run(['gdbus', 'call', '--session', '-d', 'org.freedesktop.DBus', '-o', '/', '-m',
                   'org.freedesktop.DBus.NameHasOwner', name], env=place.env, capture_output=True, text=True, timeout=20)
    return 'true' in said.stdout


@contextmanager
def opened(place):
    """The portal and what it asks, for as long as the block. The place has to have a session bus."""
    place.env['XDG_CURRENT_DESKTOP'] = 'GNOME'
    with running('backend', [PROGRAMS / 'xdg-desktop-portal-gtk'], place.env, place.logs) as backend:
        wait_for('the backend', lambda: owned(place, BACKEND), backend)
        with running('portal', [PROGRAMS / 'xdg-desktop-portal'], place.env, place.logs) as program:
            wait_for('the portal', lambda: owned(place, PORTAL), program)
            yield
