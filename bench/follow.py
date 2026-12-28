"""Carry whole windows of the `windows` example by hand on private compositors (D-0051, D-0056), and read the pixels; see
docs/development.md.

A window is taken by its strip from wherever it stands and is under the pointer from then on, where the system can have
it there: it stands against a side of another window or goes into it while it is held over that one, comes out again,
stays where it is let go, and goes back with Escape. What is typed in it and what is attached to it stay with it all the
way. Where the system cannot (Weston), a picture is under the pointer instead. While the hand is still, and after it let
go, the example sleeps. With `--foreign`, the program in `bench/foreign` stands beside it, and the window that is carried
is a text to it (D-0055).
"""

import argparse
import sys
import time
from pathlib import Path

import places
from carry import Other, Shelves
from together import CHILD, Together
from windows import A, B, SIZE, STRIP

ESCAPE = 1
# Where in its strip a window is taken: right of its name and away from its edges. Near a side of the other window the
# picture under the pointer then hides nothing of what is shown beside it.
GRIP = (130, 20)
FREE = 'Alone'
# The other program's colour, and the names under which a text is given.
STRANGER = 0x884400
NAMES = 'text/plain;charset=utf-8', 'UTF8_STRING', 'text/plain'


class Follow(Together):
    # How far a window is from where it is held, since it opened.
    off = None

    @property
    def placed(self):
        """Whether a program knows where its windows are. On Wayland none does."""
        return self.x11

    def follows(self, name, number, others, timeout=5):
        """Waits until a window is under the pointer, held at the grip, and returns where the windows are. One that opens
        while the pointer is on its way is put where that was a moment before, by a step of it, and keeps to that."""
        deadline = time.monotonic() + timeout
        x, y = self.place.at
        while True:
            boxes = self.boxes(self.picture(name))
            problem = f'{sorted(boxes)} on the screen'
            if number in boxes and set(others) <= set(boxes):
                left, top = boxes[number][:2]
                off = left - (x - GRIP[0]), top - STRIP - (y - GRIP[1])
                problem = f'window {number} is {off} from where it is held'
                if self.off is None and max(map(abs, off)) <= 40:
                    self.off = off
                if self.off is not None:
                    if max(abs(a - b) for a, b in zip(off, self.off)) <= 1:
                        return boxes
                    problem += f', and was {self.off}'
            assert time.monotonic() < deadline, f'{name}: {problem}'
            time.sleep(.05)

    def hold(self, name, number, corner):
        """Takes hold of a window by its strip and leaves the place it was pressed in."""
        self.reach(corner[0] + GRIP[0], corner[1] + GRIP[1])
        self.place.press()
        time.sleep(.05)
        self.place.glide(corner[0] + GRIP[0] + 24, corner[1] + GRIP[1] + 12, 8)
        self.until(f'{name}: it is carried', lambda line: line == f'{number} carried')
        self.off = None

    def back(self, name, boxes, timeout=5):
        """Waits until every window is where it was."""
        deadline = time.monotonic() + timeout
        while (seen := self.boxes(self.picture(name))) != boxes:
            assert time.monotonic() < deadline, f'{name}: {seen}, and they stood at {boxes}'
            time.sleep(.05)

    def woken(self):
        """How often the threads of the example were woken so far."""
        tasks = Path(f'/proc/{self.client.process.pid}/task')
        lines = (line for one in tasks.glob('*/status') for line in one.read_text().splitlines())
        return sum(int(line.split()[1]) for line in lines if 'ctxt_switches' in line)

    def rests(self, name):
        """Nothing happens, so nothing is done: for a whole second no thread of the example is woken. What was to come
        after the last thing that did happen may take a moment."""
        found = []
        for _ in range(15):
            before = self.woken()
            time.sleep(1)
            found.append(self.woken() - before)
            if not found[-1]:
                return
        raise AssertionError(f'{name}: it is woken {found} times a second while nothing happens')

    def go(self, x, y, steps=14):
        self.place.glide(round(x), round(y), steps)
        time.sleep(.1)

    def ended(self, name, number, how):
        line = self.until(f'{name}: it ended', lambda line: line.startswith(f'{number} ended'))
        assert line.startswith(f'{number} ended {how}'), f'{name}: {line}'
        return self.until(f'{name}: it stands', lambda line: line.startswith(f'{number} stands'))


def scenario(windows):
    """Returns whether windows follow the pointer here."""
    w, h = CHILD
    width, height = SIZE
    windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
    windows.settle()
    windows.stand(0, [0])
    windows.tell('carry on')
    moves = windows.state[0]['carries'] == '1'

    # Attached to begin with, typed in, and turning something round all the while.
    windows.tell('show 1')
    windows.tell(f'1 on 0 {width} 40 {w} {h}')
    page = windows.stands('attached', {1: (width, 40, w, h)})
    corner = page[0] + width, page[1] - STRIP + 40
    windows.press_in('press', 1, (corner[0] + w - 30, corner[1] + h - 20))
    assert windows.type('type', A) == '1 text "a"'
    windows.settle()

    # Pulled it comes out, and is under the pointer wherever that goes.
    windows.hold('out', 1, corner)
    for spot in ((900, 200), (980, 640), (1277, 500), (760, 560)):
        windows.go(*spot)
        # Some window managers stop it at the edge of the screen. Once there is room it is under the hand again.
        if moves and spot[0] < 1200:
            windows.follows(f'under-{spot[0]}', 1, [0])
    windows.settle()
    if moves:
        assert windows.state[1]['stands'] == FREE, windows.state[1]
    windows.rests('held')
    # Let go over nothing it stays there.
    windows.place.release()
    line = windows.ended('left', 1, 'Left')
    assert line == '1 stands Alone', line
    windows.rests('left')
    if moves:
        boxes = windows.follows('stays', 1, [0])
    else:
        _, boxes = windows.shown('stays', [0, 1])

    # Where a program knows where its windows are, Escape puts back one that stood alone, right out of the movement and
    # also when it was closed meanwhile, inside the other one. And one that is let go before it can have opened stands
    # where that was.
    if moves and windows.placed:
        for name, spot in ('up', (560, 860)), ('in', (page[0] + 170, page[1] + 70)):
            windows.settle()
            windows.hold(name, 1, (boxes[1][0], boxes[1][1] - STRIP))
            windows.go(*spot)
            windows.place.move(spot[0] + 2, spot[1] + 1)
            windows.place.tap(ESCAPE)
            line = windows.ended(name, 1, 'Cancelled')
            assert line == '1 stands Alone', line
            windows.place.release()
            windows.back(name, boxes)
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        windows.stands('flick-from', {1: (width, 40, w, h)})
        windows.settle()
        windows.reach(corner[0] + GRIP[0], corner[1] + GRIP[1])
        windows.place.press()
        time.sleep(.05)
        windows.place.glide(880, 600, 4, 0)
        windows.place.release()
        windows.ended('flick', 1, 'Left')
        windows.off = 0, 0
        boxes = windows.follows('flick', 1, [0])

    # A window of its own is carried like that too: against the right side of the other one, away again, and back.
    if not moves:
        # It opened wherever the compositor likes, over the other one for all anybody knows.
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        windows.stands('again', {1: (width, 40, w, h)})
        boxes = windows.boxes(windows.picture('again'))
    windows.settle()
    windows.hold('again', 1, (boxes[1][0], boxes[1][1] - STRIP))
    if moves:
        windows.go(1000, 640)
        windows.follows('taken', 1, [0])
    side = page[0] + width - 40, page[1] + 60
    windows.go(*side)
    windows.until('over the side', lambda line: line == '1 over 0')
    windows.stands('shown-there', {1: (width, 60 + STRIP - 20, w, h)})
    if moves:
        windows.go(page[0] + width + 260, page[1] + 160)
        windows.until('gone from the side', lambda line: line == '1 gone 0')
        windows.off = None
        windows.follows('away', 1, [0])
        windows.go(page[0] + width + 300, page[1] + 400)
        windows.follows('further', 1, [0])
        windows.go(*side)
        windows.stands('there-again', {1: (width, 60 + STRIP - 20, w, h)})
    windows.place.release()
    line = windows.ended('against', 1, 'Taken')
    assert line.startswith('1 stands On(0'), line
    beside = {1: (width, 60 + STRIP - 20, w, h)}
    windows.stands('against', beside)
    windows.settle()
    assert windows.lit() == [0, 1] and windows.focused() == [1], windows.state
    assert windows.type('type-against', B) == '1 text "ab"', windows.state

    # From there into the page, and out of it with Escape: it is back inside.
    windows.settle()
    windows.hold('into', 1, (page[0] + width, page[1] + 60 - 20))
    windows.go(page[0] + 170, page[1] + 70)
    windows.until('over the page', lambda line: line == '1 over 0')
    inside = {1: (170 - w // 2, 70 + STRIP - STRIP // 2, w, h)}
    windows.place.release()
    line = windows.ended('inside', 1, 'Taken')
    assert line.startswith('1 stands In(0'), line
    windows.stands('inside', inside)
    windows.settle(.7)
    assert windows.type('type-inside', A) == '1 text "aba"'
    windows.settle()
    if windows.place.gives_up():
        corner = page[0] + 170 - w // 2, page[1] + 70 - STRIP // 2
        windows.hold('escape', 1, corner)
        windows.go(900, 600)
        if moves:
            windows.follows('escaping', 1, [0])
        windows.place.tap(ESCAPE)
        line = windows.ended('escape', 1, 'Cancelled')
        assert line.startswith('1 stands In(0'), line
        windows.place.release()
        windows.stands('back', inside)
        windows.settle()

    # What is attached to it goes with it, and is no place to let go over.
    windows.tell(f'1 on 0 {width} 40 {w} {h}')
    windows.tell('show 2')
    windows.tell(f'2 on 1 {w} 20 120 100')
    windows.stands('two', {1: (width, 40, w, h), 2: (width + w, 60, 120, 100)})
    windows.settle()
    windows.hold('both', 1, (page[0] + width, page[1] - STRIP + 40))
    windows.go(800, 620)
    if moves:
        boxes = windows.follows('both', 1, [0, 2])
        apart = boxes[2][0] - boxes[1][0], boxes[2][1] - boxes[1][1]
        assert apart == (w, 20), f'the window attached to it is {apart} from it'
    windows.place.release()
    windows.ended('both', 1, 'Left')
    windows.settle()
    windows.shown('both-left', [0, 1, 2])
    windows.tell('drop 2')
    windows.tell('drop 1')
    windows.shown('dropped', [0])
    windows.tell('0 close')
    assert windows.client.process.wait(5) == 0
    windows.settle(.05)
    return moves


def given(windows, foreign):
    """What another program hears of a window that is carried over it: nothing if it is nothing to others, and otherwise
    that it is there, as if no window lay between them, and all of it once it is let go there."""
    place, shelves = windows.place, Shelves(windows.place, windows.client, windows.out)
    (w, h), width = CHILD, SIZE[0]
    windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
    windows.settle()
    windows.stand(0, [0])
    windows.tell('carry on')
    moves = windows.state[0]['carries'] == '1'

    def taken(name):
        """Has it stand against the first window, and takes it from there. Returns where that one's page is."""
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        page = windows.stands(name, {1: (width, 40, w, h)})
        windows.settle()
        windows.hold(name, 1, (page[0] + width, page[1] - STRIP + 40))
        return page

    with place.client(foreign, f'{STRANGER:06x}') as client:
        other = Other(shelves, client, STRANGER, (760, 460))
        windows.tell('show 1')

        def over(name):
            line = client.until(f'{name}: it hears of it', lambda line: line.startswith('types '))[1]
            assert set(NAMES) <= set(line.split()), f'{name}: {line}'

        taken('nothing')
        windows.go(*other.middle)
        place.release()
        windows.ended('nothing', 1, 'Left')
        said = [line for line in client.quiet() if any(name in line for name in NAMES)]
        assert not said, f'it is nothing to others, and one was told {said}'

        # Slowly the pointer never leaves the window on its way there.
        windows.tell('give words')
        for steps in 14, 160:
            page = taken('over')
            windows.go(*other.middle, steps)
            over('over')
            if moves:
                windows.follows('over', 1, [0])
            windows.go(560, 900)
            client.until('past it', lambda line: line == 'gone')
            windows.go(*other.middle, steps)
            over('back')
            assert not other.heard('read'), 'it has it before it is let go'
            place.release()
            windows.ended('given', 1, 'Given')
            found = other.told('read', len(NAMES) + (not shelves.x11))
            assert [found.get(name) for name in NAMES] == [len('words')] * len(NAMES), found
        # KWin brings to the front what something is let go over, and a window from the X server inside it is beneath then.
        if moves and not (shelves.x11 and place.name == 'KWin'):
            # It stays there. Taken again, right over that program, it is something to it once more; and it is not given
            # what goes into the page instead.
            boxes = windows.follows('stays', 1, [0])
            windows.settle()
            windows.hold('again', 1, (boxes[1][0], boxes[1][1] - STRIP))
            windows.go(*other.middle, 24)
            over('again')
            windows.go(page[0] + 170, page[1] + 70)
            client.until('gone into the page', lambda line: line == 'gone')
            windows.until('over the page', lambda line: line == '1 over 0')
            place.release()
            windows.ended('taken', 1, 'Taken')
            assert not other.heard('read'), 'it has what was put somewhere else'
    windows.tell('drop 1')
    windows.tell('0 close')
    assert windows.client.process.wait(5) == 0


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,kwin')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    arguments.add_argument('--foreign', type=Path, help='the program built from bench/foreign')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                        moves = scenario(Follow(place, client, out))
                    how = 'the window is under the pointer' if moves else 'a picture is under the pointer'
                    if asked.foreign:
                        with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                            given(Follow(place, client, out), asked.foreign.resolve())
                        how += '; another program is given what it is to others'
                    print(f'{name} {backend}: ok; {how}', flush=True)
                except (AssertionError, RuntimeError, BrokenPipeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
