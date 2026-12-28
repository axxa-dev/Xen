"""Drive the `front` example on private compositors: a window of one program comes to the front because of what a person
pressed in another (D-0061); see docs/development.md.

The first program is pressed and starts the second, whose window has the keyboard at once. Then it is pressed again: the
second asks something in a new window, shows one that it had ready, and brings forward the one it has, by the leave of the
first. What a window is for is done in between: it closes, or hides, and has the other one of its program come to the
front. Then it is started while it runs. Once more without leave, which only says what that desktop does then.
"""

import argparse
import sys
import time
from pathlib import Path

import places
from windows import Windows

FIRST, SECOND, QUESTION, SEARCH = 0x203040, 0x703020, 0x207030, 0x205070
SIZE = {FIRST: (360, 300), SECOND: (360, 300), QUESTION: (320, 160), SEARCH: (320, 130)}
TITLE = {FIRST: 'First', SECOND: 'Second', QUESTION: 'Question', SEARCH: 'Search'}
ROW = 40
START, ASK, SHOW, LEAVE, LOOK = range(5)


class Front(Windows):
    def see(self, colour, timeout=8):
        """Waits until the whole of a window is to be seen, and returns where."""
        deadline = time.monotonic() + timeout
        while True:
            box = self.bounds(self.picture(TITLE[colour]), colour)
            if box and all(0 <= whole - seen <= 2 * self.lined for whole, seen in
                           zip(SIZE[colour], (box[2] - box[0], box[3] - box[1]))):
                return box
            assert time.monotonic() < deadline, f'{TITLE[colour]} is seen at {box}'
            time.sleep(.05)

    def put(self, colour, x, y):
        """Moves a window there by its strip, as a person does."""
        left, top, *_ = self.see(colour)
        if hasattr(self.place, 'stand'):
            self.place.stand(TITLE[colour], x, y)
        else:
            self.reach(left + 200, top + ROW // 2)
            self.place.press()
            time.sleep(.05)
            self.place.glide(200 + x, ROW // 2 + y)
            time.sleep(.05)
            self.place.release()
        deadline = time.monotonic() + 5
        while True:
            box = self.see(colour)
            if abs(box[0] - x) < 12 and abs(box[1] - y) < 12:
                return box
            assert time.monotonic() < deadline, f'{TITLE[colour]} was moved to {x},{y} and is at {box}'

    def press(self, x, y):
        self.reach(x, y)
        self.place.press()
        time.sleep(.03)
        self.place.release()

    def row(self, box, row):
        return box[0] + 60, box[1] + ROW + row * (ROW + 8) + ROW // 2

    def typed_in(self, name, timeout=8):
        self.until(f'{name} has the keyboard', lambda line: line == f'{name} focused true', timeout)


def scenario(front):
    first = front.put(FIRST, 40, 80)
    # Where nothing manages windows none has the keyboard before it is asked for.
    front.settle()

    def press(row):
        # The person comes to the first program and works there, and nowhere else since. For niri whatever had the keyboard
        # since the pointer came to where it is may come forward.
        front.place.move(4, 4)
        front.press(first[0] + 200, first[1] + ROW // 2)
        front.settle()
        front.press(*front.row(first, row))

    press(START)
    front.typed_in('second')
    front.put(SECOND, 40, 520)
    press(ASK)
    front.typed_in('question 1')
    # Weston lets every new window come to the front, and has no way to bring one there that is behind.
    grants = front.place.name != 'Weston'

    def done(colour):
        left, top, *_ = front.see(colour)
        front.press(*front.row((left, top), 0))
        if grants:
            front.typed_in('second')

    done(QUESTION)
    # It has been there all along and nobody saw it, or it was hidden since.
    for _ in range(2):
        press(LOOK)
        front.typed_in('search')
        done(SEARCH)
    # Started while it runs, it hands on what it was started with and ends.
    for row in (SHOW, START):
        press(row)
        if grants:
            front.typed_in('second')

    press(LEAVE)
    press(ASK)
    asks = 'question 2 focused true' in front.settle(1.5)
    press(SHOW)
    shows = 'second focused true' in front.settle(1.5)
    says = {True: 'comes', False: 'stays'}
    # macOS lets a program that the one in front started come there by itself.
    assert shows == (front.place.name == 'macOS'), f'without leave the window that is there {says[shows]}'
    return f'without leave a new window {says[asks]}'


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('example', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--places', default='weston,mutter,mutter-x11,kwin,x11')
    parser.add_argument('--backends', default='software')
    asked = parser.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                        without = scenario(Front(place, client, out))
                    print(f'{name} {backend}: ok; {without}', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
