"""The repaint check of `bench/repaint.py` for a macOS guest, driven from the machine that runs it.

usage: python3 bench/macos/repaint.py BINARY_IN_GUEST BACKEND OUT_DIR [held]

BINARY_IN_GUEST is a `pulse` built in the guest with `--features frame-metrics`; BACKEND is software, metal or
vulkan. The guest has no probe of its own: the pointer and the keys go in through the hypervisor's input devices
(QMP through `virsh`), the pixels are read with `screencapture` in the guest, and the example names its
presentations in a file read over a remote shell. A person must be signed in at the guest's desktop.

Environment:
  XEN_MAC_GUEST   command that runs a shell command in the guest as the signed-in user, e.g. "ssh -p 2222 me@host"
  XEN_MAC_HOST    command that runs a shell command where libvirt runs, e.g. "ssh host"; unset: this machine
  XEN_MAC_VIRSH   virsh there, "sudo -n virsh -c qemu:///system" by default
  XEN_MAC_DOMAIN  libvirt domain of the guest
  DENSITY         pixels per point of the guest's display, 1 by default
  TOLERANCE       per-channel tolerance when finding the content, 2 by default
"""
import base64
import io
import os
import shlex
import subprocess as sp
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

GUEST = shlex.split(os.environ['XEN_MAC_GUEST'])
HOST = shlex.split(os.environ.get('XEN_MAC_HOST', ''))
VIRSH = os.environ.get('XEN_MAC_VIRSH', 'sudo -n virsh -c qemu:///system')
DOMAIN = os.environ['XEN_MAC_DOMAIN']
binary, backend, out = sys.argv[1], sys.argv[2], Path(sys.argv[3])
out.mkdir(parents=True, exist_ok=True)
NAME = shlex.quote(os.path.basename(binary))


def host(script):
    command = [*HOST, script] if HOST else ['sh', '-c', script]
    return sp.run(command, capture_output=True, text=True, timeout=120).stdout


def guest(script):
    return sp.run([*GUEST, script], capture_output=True, text=True, timeout=120).stdout.strip()


def screen(name):
    # From inside the guest: a guest that has a passed-through card shows nothing on the hypervisor's console.
    data = sp.run([*GUEST, 'rm -f /tmp/cap.png; screencapture -x -t png /tmp/cap.png && base64 < /tmp/cap.png'],
                  capture_output=True, timeout=120).stdout
    image = Image.open(io.BytesIO(base64.b64decode(data))).convert('RGB')
    image.save(out / (name + '.png'))
    return image


SIZE = None
TOLERANCE = int(os.environ.get('TOLERANCE', '2'))
# Without a graphics card the window server rounds a picture anew each time it composes it: two captures of a window that
# presented nothing between them are up to this many levels apart.
ROUNDING = 2 if backend == 'software' else 0


def events(*batches, gap=.03):
    # One remote shell for a run of input events: each batch is a list of QMP input events.
    script = []
    for batch in batches:
        payload = '{"execute":"input-send-event","arguments":{"events":[' + ','.join(batch) + ']}}'
        script.append(f"{VIRSH} qemu-monitor-command {DOMAIN} '{payload}' >/dev/null; sleep {gap}")
    host('; '.join(script))


def at(x, y):
    return ['{"type":"abs","data":{"axis":"x","value":%d}}' % (x * 32767 // SIZE[0]),
            '{"type":"abs","data":{"axis":"y","value":%d}}' % (y * 32767 // SIZE[1])]


def button(down):
    return ['{"type":"btn","data":{"down":%s,"button":"left"}}' % ('true' if down else 'false')]


def keys(*names):
    host(f'{VIRSH} send-key {DOMAIN} ' + ' '.join(names) + ' >/dev/null')
    time.sleep(.8)


def content(image):
    # The text workload paints its row backgrounds in one colour. A wallpaper has stray pixels of it too: keep the
    # rows and columns where it fills a good part of the window.
    near = lambda band, value: band.point(lambda p: 255 if abs(p - value) <= TOLERANCE else 0)
    r, g, b = image.split()
    mask = ImageChops.multiply(ImageChops.multiply(near(r, 32), near(g, 48)), near(b, 64))
    width, height = mask.size
    rows = [y for y, v in enumerate(mask.resize((1, height), Image.BOX).getdata()) if v * width / 255 > 300]
    columns = [x for x, v in enumerate(mask.resize((width, 1), Image.BOX).getdata()) if v * height / 255 > 200]
    if not rows or not columns:
        return None
    return columns[0], rows[0], columns[-1] + 1, rows[-1] + 1


def frames():
    return int(guest("grep -c '^frame_ns ' /tmp/pulse.log || true") or 0)


def start(mode, workload='PULSE_TEXT'):
    guest(f'pkill -x {NAME}; pkill -x xen-cover; rm -f /tmp/pulse.log; true')
    guest(f'PULSE_REPAINT={mode} {workload}=1 nohup {binary} {backend} > /tmp/pulse.log 2>&1 < /dev/null &')
    deadline = time.monotonic() + 30
    while not frames():
        assert time.monotonic() < deadline, 'no frame: ' + guest('cat /tmp/pulse.log | head -5')
        time.sleep(.5)
    time.sleep(2)


def apart(one, other):
    """Where two pictures differ by more than that."""
    return ImageChops.difference(one, other).point(lambda level: 255 if level > ROUNDING else 0).getbbox()


def same(reference, current, step, box=None):
    if box:
        reference, current = reference.crop(box), current.crop(box)
    assert current.size == reference.size, f'another size after {step}: {current.size}, not {reference.size}'
    difference = apart(reference, current)
    assert not difference, f'pixel mismatch after {step}: {difference}'


def exercise():
    start('hover')
    park = (SIZE[0] - 6, SIZE[1] // 2)

    def shot(step):
        events(at(*park))
        time.sleep(.9)
        return screen(step)

    before = shot('reference')
    box = content(before)
    x, y, right, bottom = box
    print('content', box, 'size', (right - x, bottom - y), guest("grep -m1 '^renderer' /tmp/pulse.log"), flush=True)
    reference = before.crop(box)
    sweep = [at(x + 55 + i * 7, y + 81) for i in range(18)]
    count = frames()
    events(*sweep)
    time.sleep(.5)
    same(reference, shot('hover').crop(box), 'hover')
    unchanged = frames() - count
    print('stationary-content hover presents:', unchanged, flush=True)

    # Another window over it, then gone.
    guest(f'cp {binary} /tmp/xen-cover; PULSE_GRID=1 nohup /tmp/xen-cover software > /tmp/cover.log 2>&1 < /dev/null &')
    time.sleep(3)
    covered = shot('covered').crop(box)
    assert ImageChops.difference(reference, covered).getbbox(), 'not covered'
    events(*sweep)
    guest('pkill -x xen-cover; true')
    time.sleep(1.5)
    events(*sweep)
    same(reference, shot('uncovered').crop(box), 'uncover')

    # Smaller, by the corner: the system holds the loop while the mouse is down.
    count = frames()
    corner = (right - 3, bottom - 3)
    drag = [at(*corner), button(True)] + [at(corner[0] - 100 * i // 10, corner[1] - 80 * i // 10)
                                          for i in range(1, 11)] + [button(False)]
    events(*drag, gap=.08)
    time.sleep(1)
    resized = shot('resized')
    box = content(resized)
    x, y, right, bottom = box
    print('resized content', box, 'size', (right - x, bottom - y), 'presents', frames() - count, flush=True)
    cropped = resized.crop(box)
    width, height = cropped.size
    # The window's lower corners are rounded by the system: leave the last rows out of the comparison.
    same(reference.crop((0, 0, width, height - 14)), cropped.crop((0, 0, width, height - 14)), 'resize')
    assert frames() > count, 'no presentation on resize'

    # Hidden and shown again: the application is made the active one by its caption first.
    events(at(x + width // 2, y - 14), button(True), button(False))
    time.sleep(.6)
    keys('KEY_LEFTMETA', 'KEY_H')
    assert ImageChops.difference(cropped, shot('hidden').crop(box)).getbbox(), 'not hidden'
    keys('KEY_LEFTMETA', 'KEY_TAB')
    time.sleep(1)
    events(*sweep)
    shown = shot('shown')
    assert content(shown) == box, ('came back elsewhere', content(shown), box)
    same(cropped, shown.crop(box), 'hide and show')

    # A press changes one row; a second puts it back.
    events(at(x + 80, y + 100), button(True), button(False))
    time.sleep(.6)
    changed = shot('changed').crop(box)
    edit = apart(cropped, changed)
    assert edit and edit[3] - edit[1] <= 40, ('wrong edit', edit)
    events(at(x + 80, y + 100), button(True), button(False))
    time.sleep(.6)
    same(cropped, shot('reverted').crop(box), 'edit put back')
    exact = f'exact to {ROUNDING} levels of colour' if ROUNDING else 'exact'
    print(f'{backend} {exact}; stationary-content hover presents: {unchanged}', flush=True)
    return unchanged


def held():
    start('animate')
    box = content(screen('animate'))
    x, y, right, bottom = box
    count = frames()
    time.sleep(3)
    free = (frames() - count) / 3
    corner = (right - 3, bottom - 3)
    events(at(*corner), button(True), at(corner[0] - 4, corner[1] - 4))
    time.sleep(.5)
    count = frames()
    began = time.monotonic()
    events(*[at(corner[0] - 4 - i % 30, corner[1] - 4 - i % 20) for i in range(40)], gap=.05)
    rate = (frames() - count) / (time.monotonic() - began)
    events(button(False))
    print(f'{backend} animation presents per second: {free:.0f}; while the system resizes the window: {rate:.0f}',
          flush=True)


try:
    first = screen('first')
    # The pointer is placed in points; a dense display has more pixels than points.
    DENSITY = int(os.environ.get('DENSITY', '1'))
    SIZE = (first.size[0] // DENSITY, first.size[1] // DENSITY)
    print('screen', first.size, 'points', SIZE, flush=True)
    if sys.argv[4:] == ['held']:
        held()
    else:
        unnecessary = exercise()
        if unnecessary:
            sys.exit(f'FAILED {backend}: {unnecessary} unnecessary presents')
finally:
    guest(f'pkill -x {NAME}; pkill -x xen-cover; true')
