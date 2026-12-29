"""Pictures of the screen of the private Mutter, told on standard input: `shot FILE`, answered with `done FILE`, or
`watch SECONDS FOLDER`, answered with `done FOLDER`: every picture there is in that time, by its moment.

It runs in the environment of the place, records the screen through Mutter's own interface and the private PipeWire,
and keeps the newest picture. There is no session manager there, so it links the two ends itself.
"""

import json
import subprocess as sp
import sys
import threading
import time

import gi
gi.require_version('Gst', '1.0')
gi.require_version('GstApp', '1.0')
from gi.repository import Gio, GLib, Gst, GstApp  # noqa: E402
from PIL import Image  # noqa: E402

NAME, ROOT = 'org.gnome.Mutter.ScreenCast', '/org/gnome/Mutter/ScreenCast'


def main():
    cursor = int(sys.argv[1]) if sys.argv[1:] else 0
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def call(path, interface, method, types, *values):
        return bus.call_sync(NAME, path, interface, method, GLib.Variant(types, values), None,
                             Gio.DBusCallFlags.NONE, 5000, None).unpack()
    session, = call(ROOT, NAME, 'CreateSession', '(a{sv})', {})
    stream, = call(session, NAME + '.Session', 'RecordMonitor', '(sa{sv})', 'Meta-0',
                   {'cursor-mode': GLib.Variant('u', cursor)})
    loop, node = GLib.MainLoop(), []

    def added(*args):
        node.append(args[5].unpack()[0])
        loop.quit()
    bus.signal_subscribe(NAME, NAME + '.Stream', 'PipeWireStreamAdded', stream, None, Gio.DBusSignalFlags.NONE, added)
    call(session, NAME + '.Session', 'Start', '()')
    GLib.timeout_add_seconds(5, loop.quit)
    loop.run()
    assert node, 'Mutter offers no stream'

    Gst.init(None)
    pipeline = Gst.parse_launch(f'pipewiresrc name=in path={node[0]} ! video/x-raw,format=BGRx ! '
                                'appsink name=out max-buffers=1 drop=true sync=false')
    out = pipeline.get_by_name('out')
    # This returns only when the picture flows, and it cannot before the ends are linked below.
    threading.Thread(target=pipeline.set_state, args=(Gst.State.PLAYING,), daemon=True).start()

    def objects():
        return json.loads(sp.check_output(['pw-dump'], text=True))

    def port(of, direction):
        for thing in objects():
            info = thing.get('info') or {}
            if thing['type'].endswith(':Port') and info.get('direction') == direction and \
                    info.get('props', {}).get('node.id') == of:
                return thing['id']

    def mine():
        for thing in objects():
            props = (thing.get('info') or {}).get('props') or {}
            if thing['type'].endswith(':Node') and thing['id'] != node[0] and 'Video' in props.get('media.class', ''):
                return thing['id']
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        end = mine()
        ports = (port(node[0], 'output'), end and port(end, 'input'))
        if all(ports):
            break
        time.sleep(.05)
    else:
        raise RuntimeError(f'nothing to link: {[(o["id"], o["type"]) for o in objects()]}')
    sp.run(['pw-cli', 'create-link', str(node[0]), str(ports[0]), str(end), str(ports[1]), 'object.linger=1'],
           check=True, stdout=sp.DEVNULL)

    last = out.try_pull_sample(5 * Gst.SECOND)
    assert last, 'no picture came'

    def read(sample):
        shape = sample.get_caps().get_structure(0)
        size = shape.get_value('width'), shape.get_value('height')
        buffer = sample.get_buffer()
        ok, view = buffer.map(Gst.MapFlags.READ)
        seen = Image.frombuffer('RGB', size, bytes(view.data), 'raw', 'BGRX', len(view.data) // size[1], 1)
        buffer.unmap(view)
        return seen
    print('ready', flush=True)
    for line in sys.stdin:
        verb, path = line.split(maxsplit=1)
        if verb == 'watch':
            seconds, path = path.split(maxsplit=1)
            seen, until = [(time.monotonic_ns(), read(last))], time.monotonic() + float(seconds)
            while (left := until - time.monotonic()) > 0:
                if (newer := out.try_pull_sample(int(left * Gst.SECOND))) is not None:
                    last = newer
                    seen.append((time.monotonic_ns(), read(last)))
            for at, picture in seen:
                picture.save(f'{path.strip()}/{at}.png')
            print('done', path.strip(), flush=True)
            continue
        # What the screen shows now may still be on its way.
        # Until nothing changes any more, or not for much longer where something always does.
        enough = time.monotonic() + .5
        while time.monotonic() < enough and (newer := out.try_pull_sample(80 * Gst.MSECOND)) is not None:
            last = newer
        read(last).save(path.strip())
        print('done', path.strip(), flush=True)


main()
