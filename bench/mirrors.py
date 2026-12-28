"""Drive the `windows` example on private compositors where one window is shown in several places at once (D-0057), and
read the pixels; see docs/development.md.

A window is attached to another, shown inside that one as well, and cloned into a third. It is pressed and typed in at
each of them, moves, and stands nowhere while the others still show it. What the places show is compared to the pixel,
and how often it was composed is counted.
"""

import argparse
import sys
import time
from pathlib import Path

from PIL import ImageChops

import places
from windows import A, B, COLOURS, SIZE, STRIP, Windows

CHILD = (160, 140)
# Where it is attached to window 0 and where it is shown inside of it, from that one's corner.
BESIDE, WITHIN = (SIZE[0], 40), (180, 90)


class Mirrors(Windows):
    def corner(self, number, numbers, name):
        """Where a window is on the screen. The strip it paints is not of its colour."""
        _, boxes = self.shown(name, numbers)
        return boxes[number][0] - self.lined, boxes[number][1] - STRIP

    def alike(self, name, corners, timeout=5):
        """Waits until the window is the same to the last pixel at all of these corners, and is seen there at all."""
        # The pointer is a part of the picture.
        self.place.move(4, 4)
        deadline = time.monotonic() + timeout
        ink = tuple(COLOURS[1] >> shift & 255 for shift in (16, 8, 0))
        while True:
            picture = self.picture(name)
            seen = [picture.crop((x, y, x + CHILD[0], y + CHILD[1])) for x, y in corners]
            shows = all(one.getpixel((CHILD[0] - 20, STRIP + 60)) == ink for one in seen)
            apart = [ImageChops.difference(seen[0], one).getbbox() for one in seen[1:]]
            if shows and not any(apart):
                return
            assert time.monotonic() < deadline, f'{name}: seen {shows}, apart at {apart}'
            time.sleep(.05)

    def moves(self, name, areas, timeout=5):
        """Waits until each of these parts of the screen has shown something else than before."""
        first, still = self.picture(f'{name}-0'), set(range(len(areas)))
        deadline = time.monotonic() + timeout
        while still:
            assert time.monotonic() < deadline, f'{name}: nothing moves at {[areas[at] for at in still]}'
            time.sleep(.03)
            now = self.picture(f'{name}-1')
            still = {at for at in still
                     if ImageChops.difference(first.crop(areas[at]), now.crop(areas[at])).getbbox() is None}

    def press_at(self, name, number, x, y):
        self.reach(x, y)
        self.place.press()
        time.sleep(.03)
        self.place.release()
        line = self.until(f'{name}: a press', lambda line: ' press ' in line)
        assert line.startswith(f'{number} press'), f'{name}: {line}'
        self.settle()


def scenario(windows):
    w, h = CHILD
    windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
    windows.settle()
    windows.stand(0, [0])
    home = windows.corner(0, [0], 'home')
    beside, within = ((home[0] + x, home[1] + y) for x, y in (BESIDE, WITHIN))

    # At home beside window 0, and seen in it too.
    windows.tell('show 1')
    windows.tell(f'1 on 0 {BESIDE[0]} {BESIDE[1]} {w} {h}')
    windows.tell(f'1 also 0 {WITHIN[0]} {WITHIN[1]} {w} {h}')
    windows.alike('both', [beside, within])

    # Pressed and typed in at either, it is one window with one text.
    free = w - 30, h - 20
    windows.press_at('press-within', 1, within[0] + free[0], within[1] + free[1])
    assert windows.focused() == [1], windows.state
    assert windows.type('type-within', A) == '1 text "a"'
    windows.alike('typed-within', [beside, within])
    # Who takes the window around it by its strip goes on writing in it.
    windows.reach(home[0] + 250, home[1] + STRIP // 2)
    windows.place.press()
    time.sleep(.05)
    windows.place.release()
    windows.settle()
    assert windows.focused() == [1], windows.state
    assert windows.type('type-on', B) == '1 text "ab"'
    windows.press_at('press-beside', 1, beside[0] + free[0], beside[1] + free[1])
    assert windows.type('type-beside', A) == '1 text "aba"'
    windows.alike('typed-beside', [beside, within])

    # A clone: a window that shows nothing else. It is larger there, and what is done there is done to it.
    windows.tell('clone 1')
    windows.until('the clone', lambda line: line.startswith('2 first'), 20)
    windows.settle()
    windows.stand(2, [0, 1, 2])
    clone = windows.corner(2, [0, 1, 2], 'clone')
    scale = min(SIZE[0] / w, (SIZE[1] - STRIP) / h)
    left, top = clone[0] + (SIZE[0] - w * scale) / 2, clone[1] + STRIP + (SIZE[1] - STRIP - h * scale) / 2
    windows.press_at('press-clone', 1, round(left + free[0] * scale), round(top + free[1] * scale))
    assert windows.focused() == [1], windows.state
    assert windows.type('type-clone', B) == '1 text "abab"'
    windows.alike('typed-clone', [beside, within])
    # What fills a window leaves it its edges: a person sizes it by one of them, and the window shown there hears nothing.
    if not hasattr(windows.place, 'stand'):
        height = SIZE[1]
        for by in (40, -40):
            windows.drag((clone[0] + SIZE[0] // 2, clone[1] + height - 3), (0, by))
            said, height = windows.settle(), height + by
            assert windows.state[2]['size'] == f'{SIZE[0]}x{height}', f'by its edge: {windows.state[2]}'
            assert not any(line.startswith('1 press') for line in said), said

    # A film that three places show is composed once.
    windows.tell('1 spin on')
    windows.until('a whole second', lambda line: line.startswith('1 pace'), 10)
    foot = lambda x, y, zoom: tuple(round(at) for at in (x, y + (h - 8) * zoom, x + w * zoom, y + h * zoom))
    windows.moves('film', [foot(*beside, 1), foot(*within, 1), foot(left, top, scale)])
    pace = int(windows.until('the pace', lambda line: line.startswith('1 pace'), 10).split()[2])
    assert pace <= 66, f'composed {pace} times in a second'
    windows.tell('1 spin off')
    windows.settle()
    windows.alike('rests', [beside, within])

    # Where it stands is another matter: here nobody shows the place it stands in, and the others go on.
    windows.tell('1 in 5 0 0 10 10')
    deadline = time.monotonic() + 5
    while windows.picture('away').getpixel((beside[0] + w - 20, beside[1] + STRIP + 60)) == (0x70, 0x30, 0x20):
        assert time.monotonic() < deadline, 'it is still attached'
        time.sleep(.05)
    windows.press_at('press-away', 1, within[0] + free[0], within[1] + free[1])
    assert windows.type('type-away', A) == '1 text "ababa"'
    windows.tell(f'1 on 0 {BESIDE[0]} {BESIDE[1]} {w} {h}')
    windows.alike('back', [beside, within])
    windows.tell('1 only')
    windows.tell('drop 2')
    deadline = time.monotonic() + 5
    while windows.picture('only').getpixel((within[0] + w - 20, within[1] + STRIP + 60)) == (0x70, 0x30, 0x20):
        assert time.monotonic() < deadline, 'it is still shown in window 0'
        time.sleep(.05)

    # The first window can be cloned as well, with all that is inside it.
    windows.tell(f'1 in 0 {WITHIN[0]} {WITHIN[1]} {w} {h}')
    windows.tell('clone 0')
    windows.until('the clone of the first', lambda line: line.startswith('2 first'), 20)
    windows.settle()
    windows.stand(2, [0, 1, 2])
    clone = windows.corner(2, [0, 1, 2], 'clone-0')
    scale = (SIZE[1] - STRIP) / SIZE[1]
    left = clone[0] + SIZE[0] * (1 - scale) / 2
    at = lambda x, y: (round(left + x * scale), round(clone[1] + STRIP + y * scale))
    windows.press_at('press-first', 0, *at(120, SIZE[1] - 20))
    windows.press_at('press-inner', 1, *at(WITHIN[0] + free[0], WITHIN[1] + free[1]))
    assert windows.type('type-inner', B) == '1 text "ababab"'
    return pace


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,kwin')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                        pace = scenario(Mirrors(place, client, out))
                    print(f'{name} {backend}: ok; composed {pace} times a second for three places', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
