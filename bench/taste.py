"""Drive the examples `window` and `windows` on private desktops where a person chooses dark or light and moves the buttons
of a window; see docs/development.md.

The portal is the system's own on a private bus, and the person's settings lie in a file of the run; see
`places/portal.py`.
"""

import argparse
import os
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

import places
from places import portal
from places.portal import BUTTONS, SCHEME, choose

# The ground of the bar that the engine paints, by whether programs are dark, in a window a person works in and in another.
BARS = {'yes': {(0x30,) * 3, (0x24,) * 3}, 'no': {(0xeb,) * 3, (0xf6, 0xf5, 0xf4)}}
PAGE = (0x20, 0x30, 0x40)
THREE = ':Minimize,Maximize,Close'


class Shown:
    """The example in a place, and what it said last of its window."""

    def __init__(self, place, client):
        self.place, self.client, self.said = place, client, {}

    def until(self, what, timeout=5, **words):
        def holds(line):
            if line.startswith('window '):
                self.said = dict(word.split('=', 1) for word in line.split()[1:])
            return all(self.said.get(key) == value for key, value in words.items())
        return self.client.until(what, holds, timeout)

    def bar(self, name):
        """What is painted right above the page, where the engine paints the frame, at the left, in the middle and at the
        right."""
        path = self.place.logs / f'{name}.png'
        self.place.eye(path)
        with Image.open(path) as image:
            picture = image.convert('RGB')
        apart = ImageChops.difference(picture, Image.new('RGB', picture.size, PAGE)).convert('L')
        page = apart.point(lambda value: 255 if value == 0 else 0).getbbox()
        assert page, f'no window is seen in {path}'
        left, top, right, _ = page
        # Above the page is a strip of 40 units that belongs to it.
        return [picture.getpixel((x, top - 40 - 30)) for x in (left + 3, (left + right) // 2, right - 4)]


def scenario(place, example, backend):
    with place.session():
        with place.client(example, backend, RUST_BACKTRACE='1') as client:
            Shown(place, client).until('a desktop without the portal', dark='none', buttons=THREE)
        choose(place, SCHEME, 'prefer-dark')
        choose(place, BUTTONS, 'close:minimize')
        with portal.opened(place):
            # A run that begins without a window opens its first by another way.
            for program, begins, told in ((example, 'window ', 'dark=yes buttons=Close:Minimize'),
                                          (example.with_name('windows'), '0 state ', ' dark=1 ')):
                with place.client(program, backend, RUST_BACKTRACE='1') as client:
                    _, first, _ = client.until('the first word of the window', lambda line: line.startswith(begins))
                    assert told in first, f'{program.name} was not told at first: {first}'
            with place.client(example, backend, RUST_BACKTRACE='1') as client:
                changes(place, Shown(place, client))


def changes(place, shown):
    """What the person changes reaches a window that is open."""
    shown.until('dark', dark='yes')
    looks(shown, 'dark', 'yes')
    choose(place, SCHEME, 'prefer-light')
    shown.until('light', dark='no', buttons='Close:Minimize')
    looks(shown, 'light', 'no')
    choose(place, SCHEME, 'default')
    shown.until('no choice', dark='none')
    choose(place, BUTTONS, 'appmenu:minimize,maximize,close')
    shown.until('the usual buttons', buttons=THREE)
    choose(place, BUTTONS, ':')
    shown.until('no buttons', buttons=':')
    assert not shown.client.quiet(1), 'something is said at rest'
    rests(shown.client)


def looks(shown, name, dark):
    """The bar is painted in the colours of the choice, where the engine paints one."""
    if shown.place.name not in ('Weston', 'Mutter', 'GNOME'):
        return
    time.sleep(.5)
    bar = shown.bar(name)
    assert set(bar) <= BARS[dark], f'the bar of a {name} desktop is {bar}'


def rests(client):
    """Nothing wakes the program while nothing happens."""
    def turns():
        with open(f'/proc/{client.process.pid}/status') as status:
            return int(next(line for line in status if line.startswith('voluntary_ctxt_switches')).split()[1])
    before = turns()
    time.sleep(2)
    assert turns() - before <= 1, f'it woke {turns() - before} times in 2 s at rest'


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('example', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--places', default='x11,weston,mutter,shell')
    parser.add_argument('--backends', default='software')
    asked = parser.parse_args()
    example, failed = asked.example.resolve(), 0
    os.umask(0o077)
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    scenario(place, example, backend)
                    print(f'{name} {backend}: ok', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
