"""A private Mutter without a screen, driven through its remote desktop interface on a private bus."""

import contextlib
import sys
from contextlib import contextmanager
from pathlib import Path

from gi.repository import Gio, GLib

from . import SCREEN, Client, Place, environment, private, running, said, wait_for

NAME, ROOT = 'org.gnome.Mutter.RemoteDesktop', '/org/gnome/Mutter/RemoteDesktop'
LEFT_SHIFT = 42
# A bus that starts nothing: the services of a desktop are not wanted here.
BUS = '''<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>{address}</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
'''


# A PipeWire that has no devices and looks for none: it only carries pictures.
PIPES = '''context.properties = {
    core.daemon = true
    core.name = pipewire-0
    support.dbus = false
}
context.spa-libs = {
    support.* = support/libspa-support
}
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-spa-node-factory }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-access }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
]
'''


class RemoteDesktop:
    """The hand of Mutter: a session of its remote desktop interface, which ends with this connection to the bus."""

    def __init__(self, address, process):
        flags = Gio.DBusConnectionFlags
        self.bus = Gio.DBusConnection.new_for_address_sync(
            address, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None)
        wait_for('the remote desktop interface', self.offered, process)
        self.session, = self.call(ROOT, NAME, 'CreateSession')
        self.notify('Start')
        # An absolute position needs a recording of the screen. A relative one does not, and the pointer stops at the
        # edges: counted from the corner it is the same.
        self.notify('NotifyPointerMotionRelative', '(dd)', -2 * SCREEN[0], -2 * SCREEN[1])
        self.at = (0, 0)
        # The seat has a pointer and a keyboard only once they were used; elsewhere it has them from the beginning.
        self.key(LEFT_SHIFT, True)
        self.key(LEFT_SHIFT, False)

    def offered(self):
        owned, = self.call('/org/freedesktop/DBus', 'org.freedesktop.DBus', 'NameHasOwner', '(s)', NAME)
        return owned

    def call(self, path, interface, method, types=None, *values):
        to = interface if interface.startswith('org.freedesktop') else NAME
        given = GLib.Variant(types, values) if types else None
        return self.bus.call_sync(to, path, interface, method, given, None, Gio.DBusCallFlags.NONE, 5000, None).unpack()

    def notify(self, method, types=None, *values):
        self.call(self.session, NAME + '.Session', method, types, *values)

    def move(self, x, y):
        self.notify('NotifyPointerMotionRelative', '(dd)', x - self.at[0], y - self.at[1])
        self.at = (x, y)

    def button(self, code, down):
        self.notify('NotifyPointerButton', '(ib)', code, down)

    def key(self, code, down):
        self.notify('NotifyKeyboardKeycode', '(ub)', code, down)


@contextmanager
def recorded(run, logs, env):
    """What takes pictures of the screen, for a Mutter that was started with a private PipeWire beside it."""
    # Without its register of plugins GStreamer looks into every one there is, for many seconds: it is shown only these.
    plugins = run / 'plugins'
    plugins.mkdir()
    for name in ('coreelements', 'app', 'pipewire'):
        (plugins / f'libgst{name}.so').symlink_to(f'/usr/lib64/gstreamer-1.0/libgst{name}.so')
    env = dict(env, GST_PLUGIN_SYSTEM_PATH_1_0=str(plugins), GST_REGISTRY_1_0=str(run / 'plugins.bin'))
    camera = Client([sys.executable, Path(__file__).with_name('camera.py')], env, logs / 'camera.log')
    try:
        camera.until('the first picture', lambda line: line == 'ready', 15)

        def picture(path):
            camera.tell(f'shot {path}')
            camera.until('a picture', lambda line: line == f'done {path}')

        def watch(seconds, folder, act):
            camera.tell(f'watch {seconds} {folder}')
            act()
            camera.until('the pictures', lambda line: line == f'done {folder}', seconds + 30)
        yield picture, watch
    finally:
        camera.close()


@contextmanager
def place(logs, animated=False, pictures=True, x11=False, beside=None):
    """`animated` leaves a window its opening, in which it grows for a quarter of a second: until it ends the window is
    told of the pointer in the size it is drawn at, not in its own. `pictures` records the screen. A second one of the
    size `beside` lies to the right of it, and of that there are no pictures."""
    with private() as run:
        address = f'unix:path={run}/bus'
        config = run / 'bus.conf'
        config.write_text(BUS.format(address=address))
        with running('bus', ['dbus-daemon', '--nofork', f'--config-file={config}'], environment(run), logs) as bus:
            wait_for('the private bus', (run / 'bus').is_socket, bus)
            # The bus of the system is the private one too: Mutter would tell its services about a screen that is not.
            env = environment(run, DBUS_SESSION_BUS_ADDRESS=address, DBUS_SYSTEM_BUS_ADDRESS=address,
                              GSETTINGS_BACKEND='memory', MUTTER_DEBUG_DISABLE_ANIMATIONS=int(not animated))
            with contextlib.ExitStack() as opened:
                if pictures:
                    (run / 'pipewire.conf').write_text(PIPES)
                    pipes = opened.enter_context(running('pipewire', ['pipewire', '-c', run / 'pipewire.conf'], env, logs))
                    wait_for('the private PipeWire', (run / 'pipewire-0').is_socket, pipes)
                screens = ['--virtual-monitor={}x{}'.format(*size) for size in (SCREEN, beside) if size]
                args = ['mutter', '--headless', '--wayland', *screens, '--wayland-display=mutter',
                        *([] if x11 else ['--no-x11'])]
                process = opened.enter_context(running('mutter', args, env, logs))
                wait_for('the socket of Mutter', (run / 'mutter').is_socket, process)
                hand = RemoteDesktop(address, process)
                eye, watch = opened.enter_context(recorded(run, logs, env)) if pictures else (None, None)
                shown = {'WAYLAND_DISPLAY': 'mutter'}
                if x11:
                    shown = {'DISPLAY': said(logs / 'mutter.log', 'public X11 display ', process),
                             'XAUTHORITY': next(run.glob('.mutter-Xwaylandauth.*'))}
                wide = SCREEN[0] + (beside[0] if beside else 0)
                yield Place('Mutter', environment(run, **shown), logs, hand, eye, watch, wide)

