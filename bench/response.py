"""How soon the screen answers when something is carried, let go or opened; see docs/development.md.

Time runs from the injected input, or from the command, to the first picture of the screen that shows the answer, read
back point by point from the X server the compositor draws in. So it has everything in it: the way through the server
and the compositor, the engine, the paint and the compositor's own cycle. `x11` is a bare X server, where nothing waits
for a cycle and what is left is the engine; `weston` and `kwin` draw sixty pictures a second.
"""

import argparse
import statistics
import sys
import time
from pathlib import Path

from Xlib import X

import carry
import places

NEVER, SLOW = 100, 16.7


class Eye:
    """Points of the screen, read as fast as the server answers."""

    def __init__(self, place):
        self.x = place.hand.x
        self.root = self.x.screen().root

    def pixel(self, x, y):
        blue, green, red, _ = self.root.get_image(int(x), int(y), 1, 1, X.ZPixmap, 0xffffffff).data
        return red << 16 | green << 8 | blue

    def wait(self, what, x, y, colour, since, timeout=2):
        """The milliseconds since `since` until this colour is there."""
        while self.pixel(x, y) != colour:
            if time.monotonic() - since > timeout:
                raise AssertionError(f'{what}: {self.pixel(x, y):06x} at {x},{y}, not {colour:06x}')
        return (time.monotonic() - since) * 1000

    def anywhere(self, what, colour, since, timeout=5):
        """The same for a window that may open wherever the compositor puts it, looked for on a coarse grid."""
        width, height = places.SCREEN
        want = colour.to_bytes(3, 'little')
        while True:
            for y in range(20, height, 60):
                row = self.root.get_image(0, y, width, 1, X.ZPixmap, 0xffffffff).data
                if any(row[at:at + 3] == want for at in range(0, width * 4, 160)):
                    return (time.monotonic() - since) * 1000
            if time.monotonic() - since > timeout:
                raise AssertionError(f'{what}: {colour:06x} is nowhere')


def measure(shelves, eye, times):
    """Milliseconds by what was done."""
    place, took = shelves.place, {name: [] for name in ('take', 'follow', 'over', 'let go', 'tear off', 'open')}
    pages = [carry.PAGES[number][0] for number in range(4)]
    boxes = {number: shelves.seen(f'page {number}', lambda picture, number=number: shelves.box(picture, pages[number]))
             for number in (0, 1)}
    for turn in range(times):
        # The first tab of the row on page 0 goes to page 1, where it is alone, and back.
        for start, goal in ((0, 1), (1, 0)):
            left, top, *_ = boxes[start]
            x, y = left + 8 + 60, top + 8 + 24
            shelves.seen(f'tab 0 on page {start}', lambda picture: picture.getpixel((x, y)) == rgb(carry.TABS[0]))
            shelves.reach(x, y)
            place.press()
            time.sleep(.03)
            place.move(x + 5, y)
            time.sleep(.03)
            # The step that makes it a drag. What is carried shows its grip under the pointer.
            now = time.monotonic()
            place.move(x + 9, y)
            took['take'].append(eye.wait('taken', x + 9 - 20, y, carry.TAKEN, now))
            # Along the shelf below, where only it changes the picture.
            at = x + 9, y
            for step in range(4):
                at = at[0] + 4, at[1] + 14
                time.sleep(.025)
                now = time.monotonic()
                place.move(*at)
                took['follow'].append(eye.wait('followed', at[0] - 20, at[1], carry.TAKEN, now))
            goal_left, goal_top, goal_right, goal_bottom = boxes[goal]
            spot = goal_left + 150, goal_bottom - 60
            time.sleep(.03)
            place.move(spot[0], spot[1] + 4)
            time.sleep(.03)
            place.move(*shelves.bare())
            time.sleep(.05)
            now = time.monotonic()
            place.move(*spot)
            took['over'].append(eye.wait('over', goal_left + 20, goal_bottom - 3, carry.TAKEN, now))
            time.sleep(.03)
            now = time.monotonic()
            place.release()
            took['let go'].append(eye.wait('let go', goal_left + 8 + 60, goal_top + 8 + 24, carry.TABS[0], now))
            shelves.settle(.05)
        # Let go over nothing it becomes a window.
        left, top, *_ = boxes[0]
        shelves.reach(left + 68, top + 32)
        place.press()
        time.sleep(.03)
        place.glide(left + 90, top + 60, 4)
        place.glide(*shelves.bare(), 6)
        time.sleep(.05)
        now = time.monotonic()
        place.release()
        took['tear off'].append(eye.anywhere('torn off', pages[2], now))
        shelves.settle(.1)
        shelves.stand(2, (380, 560))
        shelves.take(0)
        shelves.put(0, 'page 0')
        shelves.settle(.1)
        # A window the application names.
        now = time.monotonic()
        shelves.tell('open 3')
        took['open'].append(eye.anywhere('opened', pages[3], now))
        shelves.settle(.1)
        shelves.tell('drop 3')
        shelves.settle(.2)
    return took


def rgb(value):
    return tuple(value >> shift & 255 for shift in (16, 8, 0))


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='x11,weston')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    arguments.add_argument('--times', type=int, default=20)
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    with place.client(example, backend, RUST_BACKTRACE='1') as client:
                        shelves = carry.Shelves(place, client, out)
                        shelves.until('the first window', 'first 0', 20)
                        shelves.settle()
                        shelves.stand(0, (40, 110))
                        shelves.tell('open 1')
                        shelves.until('the second window', 'first 1')
                        shelves.stand(1, (620, 110))
                        shelves.settle()
                        # Tab 0 is alone on the shelf it is taken from: its place in the row is known.
                        shelves.tell('put 1 side 1')
                        shelves.settle()
                        took = measure(shelves, Eye(place), asked.times)
                    for what, values in took.items():
                        values.sort()
                        worst = values[-1]
                        failed += worst > NEVER
                        print(f'{name} {backend} {what}: {statistics.median(values):.1f} ms, '
                              f'95 of 100 in {values[int(len(values) * .95)]:.1f}, at most {worst:.1f}'
                              + (' TOO SLOW' if worst > NEVER else ''), flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
