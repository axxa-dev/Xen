"""A private GNOME Shell without a screen: Mutter with the panel, the overview, and the extensions it is given; see
`mutter.py`, whose options it takes as well."""

import shutil
from contextlib import contextmanager
from pathlib import Path

from gi.repository import GLib

from . import mutter, wait_for

NAME, PATH = 'org.gnome.Shell', '/org/gnome/Shell'
# A black desktop that nothing comes up on by itself: `show-banners` is to be chosen for a program that tells a person
# something.
SETTINGS = '''[org/gnome/shell]
welcome-dialog-last-shown-version='999'
enabled-extensions={extensions}

[org/gnome/desktop/interface]
enable-animations={animated}

[org/gnome/desktop/notifications]
show-banners=false

[org/gnome/desktop/background]
picture-options='none'
primary-color='#000000'
color-shading-type='solid'
'''


@contextmanager
def place(logs, extensions=(), animated=False, **options):
    """`extensions` are folders, each with the name its extension has."""
    folders = [Path(folder) for folder in extensions]

    def prepare(home):
        for folder in folders:
            shutil.copytree(folder, home / '.local/share/gnome-shell/extensions' / folder.name)
        file = home / '.config/glib-2.0/settings/keyfile'
        file.parent.mkdir(parents=True)
        file.write_text(SETTINGS.format(extensions=[folder.name for folder in folders], animated=str(animated).lower()))
    with mutter.place(logs, animated=animated, program='gnome-shell', prepare=prepare, **options) as opened:
        opened.name, ask = 'GNOME', opened.hand.call
        wait_for('the shell', lambda: opened.hand.owned(NAME))

        def overview(*left):
            method, types = ('Set', '(ssv)') if left else ('Get', '(ss)')
            return ask(PATH, 'org.freedesktop.DBus.Properties', method, types, NAME, 'OverviewActive', *left, to=NAME)
        # A session begins in the overview, where no window has its own place.
        wait_for('the overview', lambda: overview()[0])
        overview(GLib.Variant('b', False))
        wait_for('the desktop', lambda: not overview()[0])
        yield opened
