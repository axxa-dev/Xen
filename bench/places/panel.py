"""A strip reserved at the foot of a private screen, as a panel has it: `python3 panel.py HEIGHT` as a client of a place."""

import os
import sys


def layer(height):
    """KWin leaves room for a layer surface."""
    import gi
    gi.require_version('Gtk', '3.0')
    gi.require_version('GtkLayerShell', '0.1')
    from gi.repository import Gtk, GtkLayerShell as shell

    window = Gtk.Window()
    shell.init_for_window(window)
    shell.set_layer(window, shell.Layer.TOP)
    for edge in (shell.Edge.LEFT, shell.Edge.RIGHT, shell.Edge.BOTTOM):
        shell.set_anchor(window, edge, True)
    shell.auto_exclusive_zone_enable(window)
    window.set_size_request(-1, height)
    window.show_all()
    Gtk.main()


def dock(height):
    """Mutter takes the strut of a dock on its X server into account for both kinds of window."""
    from Xlib import X, Xatom, display

    x = display.Display()
    root = x.screen().root
    width, end = x.screen().width_in_pixels, x.screen().height_in_pixels - height
    window = root.create_window(0, end, width, height, 0, X.CopyFromParent, background_pixel=0x806040)
    atom = x.intern_atom
    window.change_property(atom('_NET_WM_WINDOW_TYPE'), Xatom.ATOM, 32, [atom('_NET_WM_WINDOW_TYPE_DOCK')])
    window.change_property(atom('_NET_WM_STRUT_PARTIAL'), Xatom.CARDINAL, 32,
                           [0, 0, 0, height, 0, 0, 0, 0, 0, 0, 0, width - 1])
    window.map()
    while True:
        x.next_event()


if __name__ == '__main__':
    (layer if 'WAYLAND_DISPLAY' in os.environ else dock)(int(sys.argv[1]))
