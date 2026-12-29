"""Let go of files over windows, over what stands against them and over what is inside, on private compositors (D-0044);
see docs/development.md.

The files are another program's: of the one in `bench/foreign`, or with --managers of the file managers people have, in a
container. On an X server alone they are what the XDND convention has a program say. The `windows` example says on its
standard output what it was told of them, and a satellite that would take them has another colour on the screen.
"""

import argparse
import sys
import time
from pathlib import Path

import places
from together import LABEL, Together
from windows import SIZE, STRIP

LIST, FOREIGN, TAKES = 'text/uri-list', 0x008888, 0xc0c040
CARD = (100, 90)


class Foreign:
    """The program in `bench/foreign`: a press in its window begins to drag."""

    def __init__(self, windows, client, path):
        self.windows, self.client = windows, client
        client.until('the other program', lambda line: line == 'ready')
        listed = windows.out / 'list'
        listed.write_text(f'{path.as_uri()}\r\n')
        for line in f'gives {LIST} {listed}', f'offer {LIST}', 'copies':
            client.tell(line)
        # It goes out of the way by the strip at its top.
        left, top, *_ = self.seen()
        windows.drag((left + 100, top - STRIP // 2), (40 - left, 110 - top))
        time.sleep(.3)

    def seen(self):
        return places.wait_for('the other program', lambda: self.windows.bounds(self.windows.picture('source'), FOREIGN))

    def take(self):
        left, top, right, bottom = self.seen()
        self.client.quiet(.1)
        self.windows.reach((left + right) // 2, (top + bottom) // 2)
        self.windows.place.press()
        self.client.until('its drag', lambda line: line == 'dragging')

    def move(self, x, y):
        self.windows.place.glide(x, y)

    def let_go(self):
        """Whether the files were taken."""
        self.windows.place.release()
        return self.client.until('the end', lambda line: line in ('ended finished', 'ended cancelled'))[1] == 'ended finished'


class Convention:
    """What a program says to the window it drags over on an X server, without a window and a pointer of its own."""

    def __init__(self, windows, path):
        from window import Source
        target = next(window for name, window in windows.place.hand.windows() if name == 'Window 0')
        self.source, self.entered = Source(windows.place.env['DISPLAY'], target.id, f'{path.as_uri()}\r\n'.encode()), False

    def take(self):
        self.entered = False

    def move(self, x, y):
        from Xlib import X
        if not self.entered:
            self.source.drag((x, y))
            self.entered = True
            return
        copy = self.source.atom('XdndActionCopy')
        self.source.send('XdndPosition', [0, x << 16 | y, X.CurrentTime, copy])
        self.source.answer('XdndStatus')

    def let_go(self):
        return self.source.drop() & 1 == 1


class Hand:
    """Files that are held, from the moment they are taken. Points are from the corner of window 0."""

    def __init__(self, windows, source, corner, path):
        self.windows, self.source, self.corner, self.path = windows, source, corner, path
        windows.settle(.1)
        source.take()

    def over(self, on, point, number=0, at=None):
        """Holds them there. Returns what was said of files before they were there."""
        self.windows.said.clear()
        self.source.move(self.corner[0] + point[0], self.corner[1] + point[1])
        told = '{} files {} {},{}'.format(number, on, *(at or point))
        self.windows.until(told, lambda line: line == told)
        return [line for line in self.windows.said[:-1] if ' files ' in line]

    def drop(self, on, point, number=0, at=None):
        """Lets go of them there, where they are taken."""
        self.over(on, point, number, at)
        # The answer has to be with whoever drags them, as it is with a hand that is not in a hurry.
        time.sleep(.2)
        assert self.source.let_go(), f'let go over {on} at {point} they were not taken'
        told = '{} dropped {} {},{} {}'.format(number, on, *(at or point), self.path)
        self.windows.until(told, lambda line: line == told)

    def refused(self):
        time.sleep(.2)
        assert not self.source.let_go(), 'they were taken'
        said = self.windows.settle()
        assert not any(' dropped ' in line for line in said), said


def scenario(windows, source, path):
    """Everywhere they can be let go."""
    (width, height), (w, h) = SIZE, CARD
    page = windows.stands('middle', {})
    corner = page[0], page[1] - STRIP

    def held():
        return Hand(windows, source, corner, path)

    held().drop('Page', (200, 150))
    # The strip takes none, and neither does it once they were taken a little before.
    hand = held()
    hand.over('Page', (200, 150))
    hand.over('Nothing', (200, 20))
    hand.refused()

    # What covers the page is asked before it: here a window inside.
    windows.tell('show 1')
    windows.tell('1 in 0 60 60 240 170')
    windows.stands('inside', {1: (60, 60, 240, 170)})
    hand = held()
    hand.over('Page', (30, 150))
    if '0 files gone' not in hand.over('Page', (80, 180), 1, (20, 120)):
        windows.until('they left what is around it', lambda line: line == '0 files gone')
    hand.drop('Page', (80, 180), 1, (20, 120))
    if windows.x11:
        return
    windows.tell('drop 1')

    # A satellite, on every side. Between it and the page they do not leave.
    for name, place in ('right', (width, 40)), ('left', (-w, 40)), ('top', (60, -h)), ('bottom', (60, height)):
        windows.tell(f'0 label {place[0]} {place[1]} {w} {h}')
        windows.labelled(name, (*place, w, h))
        on = place[0] + w // 2, place[1] + h // 2
        hand = held()
        hand.over('Page', (200, 150))
        before = hand.over('Label', on)
        assert not any(line.endswith('gone') for line in before), f'{name}: {before}'
        lit = windows.bounds(windows.picture(f'{name}-takes'), TAKES)
        wanted = corner[0] + place[0], corner[1] + place[1], corner[0] + place[0] + w, corner[1] + place[1] + h
        assert lit == wanted, f'{name}: it shows at {lit} that it takes them, not at {wanted}'
        hand.over('Page', (200, 150))
        hand.drop('Label', on)
        windows.labelled(f'{name}-after', (*place, w, h))

    # It covers the window inside as well, which hears nothing of what is over that.
    windows.tell('show 1')
    windows.tell('1 in 0 60 60 240 170')
    windows.tell(f'0 label 150 100 {w} {h}')
    windows.labelled('over', (150, 100, w, h))
    hand = held()
    hand.over('Page', (80, 180), 1, (20, 120))
    before = hand.over('Label', (200, 140))
    assert [line for line in before if line.startswith('1')][-1:] == ['1 files gone'], before
    hand.drop('Label', (200, 140))

    # One that goes while they are over it leaves them over what was under it.
    hand = held()
    hand.over('Label', (200, 140))
    windows.tell('0 label off')
    windows.labelled('gone', None)
    hand.over('Page', (202, 142), 1, (142, 82))
    hand.drop('Page', (80, 180), 1, (20, 120))

    # That of a window that is attached is told of that one.
    windows.tell(f'1 on 0 {width} 40 160 140')
    windows.tell(f'1 label 30 140 {w} 60')
    windows.stands('attached', {1: (width, 40, 160, 140)})
    windows.labelled('of-attached', (width + 30, 180, w, 60))
    hand = held()
    hand.over('Page', (200, 150))
    hand.over('Page', (width + 80, 120), 1, (80, 80))
    hand.drop('Label', (width + 80, 210), 1, (80, 170))
    windows.tell('drop 1')


class Manager:
    """A program people drag files from: `grip` is where it shows the one there is."""

    def __init__(self, windows, grip):
        self.windows, self.grip = windows, grip

    def take(self):
        self.windows.reach(*self.grip)
        self.windows.place.press()
        time.sleep(.1)

    def move(self, x, y):
        self.windows.place.glide(x, y, 24, .012)

    def let_go(self):
        """It does not say what became of them."""
        self.windows.place.release()
        return True


def managed(windows, name):
    """From a file manager onto a satellite, wherever that one leaves room for it, and onto the page beside it."""
    from desk import Screen, largest
    from places import SCREEN, desk

    screen = Screen(windows.place, windows.out)
    page = windows.stands('corner', {})
    corner, (width, height), (w, h) = (page[0], page[1] - STRIP), SIZE, CARD
    empty = screen.rests(.5)
    with desk.program(windows.place, name, windows.out) as other:
        screen.until(f'the window of {name}', lambda picture: largest(empty, picture))
        bare = screen.rests(1.5)
        left, top, right, bottom = largest(empty, bare)
        file = other.into / 'a file #1.txt'
        file.write_text(file.name)
        screen.until('the file', lambda picture: largest(bare, picture))
        # What is new there begins with its picture, over its name.
        x, y, *_ = largest(bare, screen.rests(1.))

        def free(x, y):
            x, y = x + corner[0], y + corner[1]
            beside = x >= right or x + w <= left or y >= bottom or y + h <= top
            return beside and 0 <= x and x + w <= SCREEN[0] and 0 <= y and y + h <= SCREEN[1]
        sides = [(-w, y) for y in range(height - h, -h, -30)] + [(x, -h) for x in range(width - w, -w, -30)]
        place = next((side for side in sides if free(*side)), None)
        assert place, f'{name} is at {(left, top, right, bottom)} and leaves no room'
        windows.tell(f'0 label {place[0]} {place[1]} {w} {h}')
        places.wait_for('the satellite', lambda: windows.bounds(windows.picture('satellite'), LABEL))
        path = f'{desk.INSIDE}/{other.home.name}/into/{file.name}'
        on = place[0] + w // 2, place[1] + h // 2
        for _ in range(2):
            Hand(windows, Manager(windows, (x + 34, y + 30)), corner, path).drop('Label', on)
            time.sleep(.5)
        assert file.exists(), 'the file is gone from where it was'


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('example', type=Path, help='the example windows')
    arguments.add_argument('out', type=Path, help='where the pictures and the logs go')
    arguments.add_argument('--places', default='weston,mutter,kwin,x11')
    arguments.add_argument('--backend', default='software')
    arguments.add_argument('--foreign', type=Path, help='the program built from bench/foreign, for every place but x11')
    arguments.add_argument('--managers', help='they come from these instead, onto a satellite: nautilus,dolphin,thunar')
    asked = arguments.parse_args()
    example, wrong = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for source in asked.managers.split(',') if asked.managers else [None]:
            called = f'{name}-{source}' if source else name
            out = asked.out.resolve() / called
            out.mkdir(parents=True, exist_ok=True)
            # A name that means something in a list of them.
            path = out / 'a file #1 100%.txt'
            path.write_text(path.name)
            try:
                with places.open(name, out) as place, \
                        place.client(example, asked.backend, 'frameless', RUST_BACKTRACE='1') as client:
                    windows = Together(place, client, out)
                    windows.until('the first frame', lambda line: line.startswith('0 first'), 20)
                    # In the middle, with room on every side, or in a corner, out of the way of a large window.
                    goal = (890, 700) if source else (500, 400)
                    left, top = windows.shown('home', [0])[1][0][:2]
                    windows.shift(0, (left, top), (goal[0] - left, goal[1] - top))
                    time.sleep(.3)
                    if source:
                        managed(windows, source)
                        taken = 'a satellite, twice'
                    elif windows.x11:
                        scenario(windows, Convention(windows, path), path)
                        taken = 'the page and a window inside it'
                    else:
                        with place.client(asked.foreign.resolve()) as foreign:
                            scenario(windows, Foreign(windows, foreign, path), path)
                        taken = 'the page, a satellite on each side, over it and at an attached window, and a window inside'
                    assert client.process.poll() is None, 'the example ended'
                print(f'{called}: files were taken by {taken}', flush=True)
            except (AssertionError, RuntimeError) as error:
                wrong += 1
                print(f'{called}: NOT AS EXPECTED: {str(error)[:600]}; see {out}', flush=True)
    return 1 if wrong else 0


if __name__ == '__main__':
    sys.exit(main())
