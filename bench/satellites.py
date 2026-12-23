"""Drive the `satellites` example on Wayland in a private Weston and read its pixels; see docs/development.md.

A private Xvfb holds a Weston. Input is injected into the outer server, the example says on its standard output what
reached it, and where the palette stands is read from the composed picture: against which side of the window, at which
size, and with which corners cut.
"""

import argparse
import os
import queue
import subprocess as sp
import sys
import threading
import time
from pathlib import Path

from PIL import ImageChops, Image

import repaint
from repaint import screen, weston, xdo

WINDOW, CAPTION = (0x20, 0x30, 0x40), (0x40, 0x60, 0xa0)
PALETTE, PREVIEW = (0x88, 0x44, 0x22), (0x55, 0x77, 0xff)
SIZE = (150, 90)


class Example:
    """The example, told on its standard input and read on its standard output."""

    def __init__(self, binary, backend, env, log):
        self.log = log.open('w')
        self.process = sp.Popen([binary, backend], env=env, stdin=sp.PIPE, stdout=sp.PIPE, stderr=self.log, text=True)
        self.lines = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            self.log.write(line)
            self.log.flush()
            self.lines.put(line.strip())

    def tell(self, line):
        self.process.stdin.write(line + '\n')
        self.process.stdin.flush()

    def until(self, what, holds, timeout=6):
        deadline, seen = time.monotonic() + timeout, []
        while (left := deadline - time.monotonic()) > 0:
            try:
                line = self.lines.get(timeout=left)
            except queue.Empty:
                break
            seen.append(line)
            if holds(line):
                return line
        raise AssertionError(f'{what}: not reported; last lines {seen[-4:]}')

    def quiet(self):
        """What was said up to now."""
        said = []
        while not self.lines.empty():
            said.append(self.lines.get())
        return said

    def close(self):
        if self.process.poll() is None:
            self.tell('close')
            self.process.wait(5)
        self.log.close()
        assert self.process.returncode == 0, f'the example ended with {self.process.returncode}'


def box(picture, *colours):
    """The smallest rectangle that holds every pixel of these colours."""
    found = None
    for colour in colours:
        channels = ImageChops.difference(picture, Image.new('RGB', picture.size, colour)).split()
        worst = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
        part = worst.point(lambda p: 255 if p == 0 else 0).getbbox()
        if part:
            found = part if not found else (min(found[0], part[0]), min(found[1], part[1]),
                                            max(found[2], part[2]), max(found[3], part[3]))
    return found


class Probe:
    def __init__(self, example, out):
        self.example, self.out, self.step, self.late = example, out, 0, 0.

    def shot(self, name, holds=lambda picture: None, timeout=5):
        """The composed picture once `holds` has nothing against it. A change that comes late is waited for and one
        that never comes is not: what was wrong with the last picture is raised at the end."""
        self.step += 1
        path, deadline = self.out / f'{self.step:02}-{name}.png', time.monotonic() + timeout
        while True:
            time.sleep(.1)
            picture = screen(path)
            try:
                holds(picture)
                return picture
            except AssertionError:
                if time.monotonic() > deadline:
                    raise
                self.late = max(self.late, timeout - (deadline - time.monotonic()))

    def stands(self, name, side, offset, size=(480, 320), colour=PALETTE):
        """Checks where the palette (or the preview) is around the window, and returns both rectangles."""
        found = []

        def holds(picture):
            found[:] = self.check(picture, name, side, offset, size, colour)
        self.shot(name, holds)
        return found

    def check(self, picture, name, side, offset, size, colour):
        window, palette = box(picture, WINDOW, CAPTION), box(picture, colour)
        assert window and palette, f'{name}: window {window}, palette {palette}'
        (l, t, r, b), (x, y, right, bottom) = window, palette
        assert (r - l, b - t) == size, f'{name}: the window is {r - l}x{b - t}, not {size}'
        assert (right - x, bottom - y) == SIZE, f'{name}: the palette is {right - x}x{bottom - y}'
        expected = {'right': (r, t + offset), 'left': (l - SIZE[0], t + offset),
                    'top': (l + offset, t - SIZE[1]), 'bottom': (l + offset, b)}[side]
        assert (x, y) == expected, f'{name}: at {(x, y)}, not {expected}; the window is {window}'
        # The two corners against the window are square and the two free ones show what is behind.
        corners = {'top left': (x, y), 'top right': (right - 1, y),
                   'bottom right': (right - 1, bottom - 1), 'bottom left': (x, bottom - 1)}
        free = {'right': ('top right', 'bottom right'), 'left': ('top left', 'bottom left'),
                'top': ('top left', 'top right'), 'bottom': ('bottom right', 'bottom left')}[side]
        for corner, at in corners.items():
            cut = picture.getpixel(at) != colour
            assert cut == (corner in free), f'{name}: the {corner} corner is {"cut" if cut else "square"}'
        return window, palette

    def move(self, name, to):
        """Moves the window by its caption: the compositor places it where it likes at first, often with no room on
        the screen for a palette beside it. A move asked for after the button came up is not carried out, and one
        carried out late begins where the pointer is by then, so the pointer creeps until the window follows it."""
        def corner(holds=lambda at: True):
            def shown(picture):
                window = box(picture, WINDOW, CAPTION)
                assert window and holds(window[:2]), f'{name}: the window is at {window}'
            return box(self.shot(name, shown), WINDOW, CAPTION)[:2]
        first = corner()
        x, y = first[0] + 200, first[1] + 18
        xdo('mousemove', x, y, 'sleep', '.1', 'mousedown', 1)
        try:
            at = first
            for _ in range(50):
                x += 1
                xdo('mousemove', x, y, 'sleep', '.1')
                at = box(screen(self.out / 'creep.png'), WINDOW, CAPTION)[:2]
                if at != first:
                    break
            at = corner(lambda now: now != first)
            xdo('mousemove', to[0] + x - at[0], to[1] + y - at[1])
            corner(lambda now: now == to)
        finally:
            xdo('mouseup', 1)


def exercise(binary, backend, env, out):
    out.mkdir()
    example = Example(binary, backend, env, out / 'example.log')
    probe = Probe(example, out)
    try:
        # A driver may build its programs first.
        example.until('satellites are shown', lambda line: 'satellites=1' in line, 30)
        probe.move('opened', (380, 260))
        window, palette = probe.stands('right', 'right', 110)
        assert window[:2] == (380, 260), f'the window is at {window[:2]}'
        # A press in the palette reaches the application, and the window keeps the keyboard.
        example.quiet()
        xdo('mousemove', palette[0] + 75, palette[1] + 52, 'sleep', '.1', 'click', 1)
        example.until('a press in the palette', lambda line: line == 'press 1')
        xdo('sleep', '.2', 'click', 1)
        example.until('a second press', lambda line: line == 'press 2')
        said = example.quiet()
        assert not any('focused=0' in line for line in said), f'the window lost the keyboard: {said}'
        # Carried by its strip it stays where it is and a preview shows where it would stand; let go, it is there.
        grip = (palette[0] + 75, palette[1] + 8)
        xdo('mousemove', *grip, 'sleep', '.1', 'mousedown', 1)
        for step in range(1, 9):
            xdo('mousemove', grip[0], grip[1] + 10 * step, 'sleep', '.03')
        example.until('the carry', lambda line: line.startswith('carry') and line.endswith('Right 190'))
        probe.stands('sliding', 'right', 190, colour=PREVIEW)
        xdo('mouseup', 1)
        example.until('the slide', lambda line: line == 'stand Right 190')
        _, palette = probe.stands('slid', 'right', 190)
        # To another side, over the window and past its edge, in one coordinate system.
        grip = (palette[0] + 75, palette[1] + 8)
        goal = (window[0] + 40 + 75, window[3] + 30 + 8)
        xdo('mousemove', *grip, 'sleep', '.1', 'mousedown', 1)
        for step in range(1, 13):
            xdo('mousemove', grip[0] + (goal[0] - grip[0]) * step // 12,
                grip[1] + (goal[1] - grip[1]) * step // 12, 'sleep', '.03')
        xdo('sleep', '.1', 'mouseup', 1)
        example.until('the other side', lambda line: line == 'stand Bottom 40')
        window, palette = probe.stands('bottom', 'bottom', 40)
        for side in ('left', 'top'):
            example.tell(f'palette {side} 60')
            window, palette = probe.stands(side, side, 60)
        # The compositor moves the two together: the palette is where it was from the window's corner.
        probe.move('before', (440, 300))
        moved, _ = probe.stands('moved', 'top', 60)
        assert moved[:2] == (440, 300), f'the window went to {moved[:2]}'
        probe.move('back', (380, 260))
        # It follows the side it stands against when the window changes size.
        example.tell('palette right 60')
        probe.stands('right-again', 'right', 60)
        for size in ((400, 260), (560, 360), (480, 320)):
            example.tell(f'size {size[0]} {size[1]}')
            probe.stands(f'resized-{size[0]}', 'right', 60, size)
        example.tell('palette off')

        def gone(picture):
            assert not box(picture, PALETTE), 'a palette nobody names is still shown'
        probe.shot('off', gone)
        example.tell('palette left 0')
        probe.stands('again', 'left', 0)
    finally:
        example.close()
    print(f'{backend} ok: {probe.step} pictures; the latest change came after {probe.late:.2f} s', flush=True)


def main():
    if sys.argv[1:2] != ['--private']:
        if '--accelerated' in sys.argv[1:]:
            sys.exit(repaint.accelerated([arg for arg in sys.argv[1:] if arg != '--accelerated'], __file__))
        os.execvp('xvfb-run', ['xvfb-run', '-a', '-s', '-screen 0 1360x1024x24',
                               sys.executable, __file__, '--private', *sys.argv[1:]])
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--backends', nargs='+', default=repaint.BACKENDS)
    parser.add_argument('--accelerated', action='store_true', help='on a private display that has the GPU: Vulkan needs it')
    args = parser.parse_args(sys.argv[2:])
    args.out.mkdir(parents=True)
    for key in ('WAYLAND_DISPLAY', 'WAYLAND_SOCKET'):
        os.environ.pop(key, None)
    runtime = args.out.resolve() / 'runtime'
    runtime.mkdir(mode=0o700)
    os.environ['XDG_RUNTIME_DIR'] = str(runtime)
    with weston(args) as env:
        for backend in args.backends:
            exercise(args.binary.resolve(), backend, env, args.out / backend)


if __name__ == '__main__':
    main()
