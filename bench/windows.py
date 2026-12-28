"""Drive the `windows` example on private compositors and read their pixels; see docs/development.md.

The example names several windows from its state (D-0050) and is told on its standard input which. Input is injected
into the compositor, the example says on its standard output which window it reached, and what is on the screen is read
from the composed picture: each window has a colour of its own.
"""

import argparse
import os
import statistics
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

import places
from places import SCREEN

# By number, as the example paints them.
COLOURS = (0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070)
SIZE, STRIP = (360, 240), 40
LEFT_ALT, F4, A, B = 56, 62, 30, 48
LEFT_SUPER, LEFT, RIGHT = 125, 105, 106


class Windows:
    """The example in a place: what it said last of each window, and the windows on the screen."""

    def __init__(self, place, client, out):
        self.place, self.client, self.out, self.state, self.said = place, client, out, {}, []
        # COSMIC paints a line over the edge of a window, so its page is seen a pixel further in, and that of a popup is not.
        self.lined = int(place.name == 'COSMIC')

    def take(self, line):
        self.said.append(line)
        words = line.split()
        if len(words) > 1 and words[1] == 'state':
            self.state[int(words[0])] = dict(word.split('=') for word in words[2:])

    def until(self, what, holds, timeout=5):
        """Reads until a line satisfies `holds`, and returns it."""
        _, line, before = self.client.until(what, holds, timeout)
        for one in (*before, line):
            self.take(one)
        return line

    def tell(self, line):
        self.client.tell(line)

    def settle(self, pause=.3):
        """Reads until nothing is said for a while, and returns what was."""
        said = self.client.quiet(pause)
        for line in said:
            self.take(line)
        return said

    def picture(self, name):
        path = self.out / f'{name}.png'
        self.place.eye(path)
        with Image.open(path) as image:
            return image.convert('RGB')

    def bounds(self, picture, colour):
        """Where a colour is seen, if there is enough of it."""
        want = tuple(colour >> shift & 255 for shift in (16, 8, 0))
        apart = ImageChops.difference(picture, Image.new('RGB', picture.size, want)).convert('L')
        box = apart.point(lambda value: 255 if value == 0 else 0).getbbox()
        return box if box and box[2] - box[0] > 20 and box[3] - box[1] > 20 else None

    def boxes(self, picture):
        """Where each window's page is seen: the bounds of its colour."""
        found = {number: self.bounds(picture, colour) for number, colour in enumerate(COLOURS)}
        return {number: box for number, box in found.items() if box}

    def shown(self, name, numbers, timeout=5, maybe=()):
        """Waits until exactly these windows are on the screen, and returns where. Those in `maybe` may be hidden."""
        deadline = time.monotonic() + timeout
        while True:
            picture = self.picture(name)
            boxes = self.boxes(picture)
            if set(numbers) - set(maybe) <= set(boxes) <= set(numbers):
                return picture, boxes
            assert time.monotonic() < deadline, f'{name}: {sorted(boxes)} on the screen, not {sorted(numbers)}'
            time.sleep(.05)

    def point(self, name, number, numbers):
        """A point of a window's page that no other window covers, away from its text, buttons and edges."""
        picture, boxes = self.shown(name, numbers)
        want = tuple(COLOURS[number] >> shift & 255 for shift in (16, 8, 0))
        left, top, right, bottom = boxes[number]
        # An edge resizes the window.
        clear = [(x, y) for y in range(bottom - 24, top + 24, -7) for x in range(right - 24, left + 24, -7)
                 if all(picture.getpixel((x + dx, y + dy)) == want for dx in (-12, 0, 12) for dy in (-12, 0, 12))]
        assert clear, f'{name}: window {number} is covered'
        return clear[0]

    def reach(self, x, y):
        """Brings the pointer to a point as a hand does. An X server inside Weston loses a press that follows the very
        motion that brought the pointer over the window."""
        self.place.move(x - 12, y - 6)
        time.sleep(.05)
        self.place.glide(x, y, 4)
        time.sleep(.1)

    def drag(self, start, by, steps=16, hold=.15):
        """Takes hold of a point of the screen and lets it go somewhere else."""
        self.reach(*start)
        self.place.press()
        time.sleep(.05)
        self.place.glide(start[0] + by[0], start[1] + by[1], steps)
        time.sleep(hold)
        self.place.release()

    def shift(self, number, page, by):
        """Moves a window whose page was seen there, by its strip as a person does. Where there is no window manager
        nobody answers to that, and the place moves it as one would."""
        left, top = page[:2]
        if hasattr(self.place, 'stand'):
            self.place.stand(f'Window {number}', left + by[0], top - STRIP + by[1])
            return
        grip = left + 250, top - STRIP // 2
        self.reach(*grip)
        self.place.press()
        time.sleep(.05)
        self.place.glide(grip[0] + by[0], grip[1] + by[1])
        time.sleep(.05)
        self.place.release()

    def stand(self, number, numbers):
        """Moves the window on top to a place of its own, so that none covers another."""
        goal = 40 + 420 * (number % 3), 110 + 330 * (number // 3)
        _, boxes = self.shown(f'opened-{number}', numbers)
        left, top = boxes[number][:2]
        self.shift(number, boxes[number], (goal[0] - left, goal[1] - top))
        deadline = time.monotonic() + 5
        while True:
            _, boxes = self.shown(f'stands-{number}', numbers)
            if all(abs(at - to) < 12 for at, to in zip(boxes[number], goal)):
                return
            assert time.monotonic() < deadline, f'window {number} was dragged to {goal} and is at {boxes[number]}'

    def click(self, name, number, numbers):
        self.reach(*self.point(name, number, numbers))
        self.place.press()
        time.sleep(.03)
        self.place.release()
        return self.until(f'{name}: a press in window {number}', lambda line: ' press ' in line)

    def type(self, name, code):
        self.place.key(code, True)
        time.sleep(.03)
        self.place.key(code, False)
        return self.until(f'{name}: text', lambda line: ' text ' in line)

    def pace(self, number, seconds=2):
        """How many frames a second a window draws that always has something new."""
        self.settle(.02)
        self.until('a whole second', lambda line: line.startswith(f'{number} pace'))
        lines = [self.until('the pace', lambda line: line.startswith(f'{number} pace')) for _ in range(seconds)]
        return min(int(line.split()[2]) for line in lines)

    def focused(self):
        return [number for number, state in self.state.items() if state['focused'] == '1']

    def drivers(self):
        """The graphics devices the example has open."""
        held = Path(f'/proc/{self.client.process.pid}/fd')
        files = {os.readlink(one) for one in held.iterdir()}
        return sorted(name for name in files if name.startswith(('/dev/dri/', '/dev/nvidia', '/dev/kfd')))

    def worked(self):
        """The processor time the example took so far, in hundredths of a second."""
        words = Path(f'/proc/{self.client.process.pid}/stat').read_text().rsplit(') ', 1)[1].split()
        return int(words[11]) + int(words[12])


def close_as_a_person(windows):
    """What closes the focused window in this place, or None where nothing on the keyboard does."""
    def shortcut():
        windows.place.key(LEFT_ALT, True)
        windows.place.key(F4, True)
        windows.place.key(F4, False)
        windows.place.key(LEFT_ALT, False)
    return shortcut if windows.place.name in ('Mutter', 'GNOME') else None


def scenario(windows):
    """One run from its first window to its last. Returns the milliseconds from naming a window to its first frame."""
    first = []

    def opened(number):
        line = windows.until(f'the first frame of {number}', lambda line: line.startswith(f'{number} first'), 20)
        first.append((number, float(line.split()[2])))

    opened(0)
    windows.settle()
    assert windows.state[0]['windows'] == '1', windows.state
    windows.stand(0, [0])

    # A window is named: it opens, with a size, a scene and a focus of its own.
    windows.tell('show 1')
    opened(1)
    windows.settle()
    assert windows.state[1]['size'] == 'x'.join(map(str, SIZE)), windows.state[1]
    windows.stand(1, [0, 1])

    # What a person does reaches the window it was done to; what they share is one.
    assert windows.click('press-0', 0, [0, 1]) == '0 press 1'
    windows.settle()
    assert windows.focused() == [0], windows.state
    assert windows.type('type-0', A) == '0 text "a"'
    assert windows.click('press-1', 1, [0, 1]) == '1 press 2'
    windows.settle()
    assert windows.focused() == [1], windows.state
    assert windows.type('type-1', B) == '1 text "b"'
    assert windows.click('again-0', 0, [0, 1]) == '0 press 3'
    assert windows.type('again-type-0', B) == '0 text "ab"'

    # A size asked of one is not the other's.
    windows.settle()
    windows.tell('1 size 420 300')
    windows.until('the size of window 1', lambda line: line.startswith('1 state size=420x300'))
    windows.settle()
    assert windows.state[0]['size'] == 'x'.join(map(str, SIZE)), windows.state[0]

    # One made ready is not seen, and appears finished.
    windows.tell('ready 2')
    windows.settle(.5)
    windows.shown('ready', [0, 1])
    windows.tell('show 2')
    opened(2)
    windows.settle()
    windows.stand(2, [0, 1, 2])
    windows.tell('ready 2')
    windows.shown('hidden', [0, 1])
    windows.tell('show 2')
    opened(2)
    windows.stand(2, [0, 1, 2])
    windows.settle()

    # One no longer named goes, and nothing more is said of it.
    windows.tell('drop 2')
    windows.shown('dropped', [0, 1])
    late = [line for line in windows.settle() if line.startswith('2 ')]
    assert not late, late
    # Named and let go of in one breath, many times over.
    for _ in range(5):
        windows.tell('show 3')
        windows.tell('drop 3')
    windows.settle()
    windows.shown('breath', [0, 1])

    # The person closes one only if the application lets it go.
    shortcut = close_as_a_person(windows)
    if shortcut:
        windows.tell('keep 1 on')
        windows.click('focus-1', 1, [0, 1])
        shortcut()
        windows.until('window 1 is asked', lambda line: line == '1 asked')
        windows.settle()
        windows.shown('kept', [0, 1])
        windows.tell('keep 1 off')
        shortcut()
        windows.until('window 1 is asked again', lambda line: line == '1 asked')
    else:
        windows.tell('drop 1')
    windows.shown('closed', [0])
    windows.settle()
    assert windows.click('after', 0, [0]).startswith('0 press')

    # The window the run began with closes like any other, and the run ends with its last window.
    windows.tell('show 4')
    opened(4)
    # Asked for right after the first frame. What the compositor says by then can still be of the size that one had.
    # COSMIC sizes every window itself: it says that size again with each change of state, whatever was asked for.
    windows.tell('4 size 390 250')
    windows.settle()
    taken = '360x240' if windows.place.name == 'COSMIC' else '390x250'
    assert windows.state[4]['size'] == taken, windows.state[4]
    windows.stand(4, [0, 4])
    windows.tell('0 close')
    windows.shown('orphan', [4])
    windows.settle()
    assert windows.click('orphan-press', 4, [4]).startswith('4 press')
    assert windows.type('orphan-type', A) == '4 text "a"'

    # Without a window it goes on for as long as it says so, with nothing kept for one, and sleeps.
    windows.tell('stay on')
    windows.tell('drop 4')
    windows.shown('none', [])
    windows.settle(.5)
    before = windows.worked()
    time.sleep(1)
    assert windows.client.process.poll() is None, 'the run is over'
    assert windows.worked() == before, 'it does not sleep'
    assert not windows.drivers(), windows.drivers()
    windows.tell('show 5')
    opened(5)
    windows.settle()
    assert windows.click('after-none', 5, [5]).startswith('5 press')
    assert windows.type('after-none-type', A) == '5 text "a"'
    windows.tell('stay off')
    assert windows.client.process.poll() is None
    windows.tell('drop 5')
    assert windows.client.process.wait(5) == 0
    windows.settle(.05)
    return first


def drawn(windows):
    """The first window has a frame, and what draws it from then on is there: either may come before the other."""
    left = {'0 first', 'renderer'}
    while left:
        line = windows.until(' and '.join(sorted(left)), lambda line: line.startswith(tuple(left)), 20)
        left = {one for one in left if not line.startswith(one)}


def spinning(windows):
    """Two windows side by side that always have something new."""
    windows.settle()
    windows.stand(0, [0])
    windows.tell('show 1')
    windows.until('the first frame of 1', lambda line: line.startswith('1 first'))
    windows.stand(1, [0, 1])
    windows.tell('0 spin on')
    windows.tell('1 spin on')


def lost(windows):
    """How many frames a second two windows draw after their device was lost with a frame of one of them. All of them are
    given another, also one nobody saw, and are pressed and typed in as before."""
    drawn(windows)
    windows.tell('ready 2')
    spinning(windows)
    windows.until('the renderer after the device was lost', lambda line: line.startswith('renderer'), 20)
    both = windows.pace(0), windows.pace(1)
    windows.tell('0 spin off')
    windows.tell('1 spin off')
    windows.tell('show 2')
    windows.until('the first frame of 2', lambda line: line.startswith('2 first'), 20)
    windows.settle()
    windows.stand(2, [0, 1, 2])
    for number in 0, 1, 2:
        assert windows.click(f'lost-{number}', number, [0, 1, 2]).startswith(f'{number} press')
        assert windows.type(f'lost-type-{number}', A) == f'{number} text "a"'
    return both


def changed(windows, renderers):
    """Has these renderers draw a window and one attached to it, one after the other, while both keep their size. Another
    picture in all of either is on the screen each time: Mutter lost it where a driver had drawn the one before."""
    drawn(windows)
    windows.tell('ready 1')
    windows.tell(f'1 on 0 {SIZE[0]} 0 240 240')
    windows.shown('attached', [0, 1])
    for turn, renderer in enumerate(renderers):
        windows.settle()
        windows.tell(f'renderer {renderer}')
        windows.until(f'the renderer {renderer}', lambda line: line.startswith('renderer'), 20)
        for number, width in enumerate((SIZE[0], 240)):
            windows.tell('ready 2')
            windows.tell(f'2 in {number} 0 0 {width} 240')
            windows.shown(f'{turn}-{renderer}-in-{number}', [1 - number, 2])
            windows.tell('drop 2')
            windows.shown(f'{turn}-{renderer}-out-of-{number}', [0, 1])


def paced(windows):
    """How many frames a second each of two windows draws that always have something new, then the second one alone while
    nobody sees the first. A renderer that waits for the screen must not make one window wait for the other."""
    drawn(windows)
    spinning(windows)
    both = windows.pace(0), windows.pace(1)
    alone = {}
    # The second one over the first, larger: nothing of the first is seen.
    windows.tell('1 size 700 420')
    windows.settle(.05)
    _, boxes = windows.shown('large', [0, 1])
    windows.shift(1, boxes[1], (-440, -60))
    windows.shown('covered', [1])
    alone['covered'] = windows.pace(1)
    # One nobody sees is told what a person does all the same, when it has the keyboard.
    windows.tell('0 minimize')
    time.sleep(.3)
    alone['minimized'] = windows.pace(1)
    return both, alone


def timed(windows, count):
    """The milliseconds from naming a window to its first frame, `count` times over beside one that stays."""
    drawn(windows)
    windows.settle()
    took = []
    for _ in range(count):
        windows.tell('show 1')
        line = windows.until('the first frame of 1', lambda line: line.startswith('1 first'))
        took.append(float(line.split()[2]))
        windows.settle(.1)
        windows.tell('drop 1')
        windows.settle(.1)
    return took


def corners(windows):
    """Whether the lower corners of a window are cut while its frames name an outline. It is told so. COSMIC cuts those of
    every window itself."""
    windows.until('the first frame', lambda line: line.startswith('0 first'), 20)
    for named in 'on', 'off':
        windows.tell(f'0 round {named}')
        windows.settle()
        picture, boxes = windows.shown(f'round-{named}', [0])
        left, _, right, bottom = boxes[0]
        page = picture.getpixel(((left + right) // 2, bottom - 1))
        cut = [picture.getpixel((x, bottom - 1)) != page for x in (left, right - 1)]
        told = windows.state[0]['outline'] == '1'
        always = windows.place.name == 'COSMIC'
        assert cut == [always or told and named == 'on'] * 2, f'outline {named}: the corners are cut {cut}, and it was told {told}'
    return ('cut' if told else 'whole') + halves(windows)


def halves(windows):
    """A person gives the window one half of the screen, by the keys that GNOME has for it. It is told at which sides it
    stands, and leaves its corners there whole."""
    if windows.place.name != 'GNOME':
        return ''
    windows.tell('0 round on')
    for key, sides in (LEFT, 'lt-b'), (RIGHT, '-trb'):
        for code, down in (LEFT_SUPER, True), (key, True), (key, False), (LEFT_SUPER, False):
            windows.place.key(code, down)
            time.sleep(.05)
        windows.until(f'half of the screen: {sides}', lambda line: f' tiled={sides} ' in line)
        windows.settle()
        picture, boxes = windows.shown(f'half-{sides}', [0])
        left, _, right, bottom = boxes[0]
        page = picture.getpixel(((left + right) // 2, bottom - 1))
        whole = [picture.getpixel((x, bottom - 1)) == page for x in (left, right - 1)]
        assert whole == [True, True] and right - left > SCREEN[0] / 2 - 20, f'half of the screen {boxes[0]}, corners {whole}'
    return ' but in one half of the screen'


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,kwin')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    arguments.add_argument('--times', type=int, default=10)
    arguments.add_argument('--waits', action='store_true', help='has the first frame wait for the graphics driver')
    arguments.add_argument('--pace', action='store_true', help='only how the windows share the thread they are drawn by')
    arguments.add_argument('--change', action='store_true', help='only how they go on when another renderer draws them')
    arguments.add_argument('--lost', action='store_true',
                           help='only how they go on without their graphics device; takes the feature frame-metrics')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                if asked.waits:
                    place.env['XEN_SOFTWARE_FIRST'] = '0'
                try:
                    if asked.pace:
                        with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                            both, alone = paced(Windows(place, client, out))
                        # A compositor that draws in software may give fewer than its screen shows.
                        slow = min(alone.values()) < .8 * min(both)
                        failed += slow
                        print(f'{name} {backend}: {"SLOW" if slow else "ok"}; frames a second {both[0]} and {both[1]}, '
                              + ', '.join(f'{pace} with the other {how}' for how, pace in alone.items()), flush=True)
                        continue
                    if asked.change:
                        others = [other for other in asked.backends.split(',') if other != backend]
                        turns = [renderer for other in others for renderer in (other, backend)]
                        for kind in (), ('frameless', 'transparent'):
                            with place.client(example, backend, *kind, RUST_BACKTRACE='1') as client:
                                changed(Windows(place, client, out), turns)
                        print(f'{name} {backend}: ok; then {", ".join(turns)}', flush=True)
                        continue
                    if asked.lost:
                        with place.client(example, backend, RUST_BACKTRACE='1', XEN_LOSE_DEVICE='200') as client:
                            both = lost(Windows(place, client, out))
                        print(f'{name} {backend}: ok; {both[0]} and {both[1]} frames a second on another device', flush=True)
                        continue
                    with place.client(example, backend, RUST_BACKTRACE='1') as client:
                        windows = Windows(place, client, out)
                        first = scenario(windows)
                    renderer = next(line for line in windows.said if line.startswith('renderer'))
                    with place.client(example, backend) as client:
                        took = timed(Windows(place, client, out), asked.times)
                    with place.client(example, backend, 'frameless', 'transparent') as client:
                        round_ = corners(Windows(place, client, out))
                    print(f'{name} {backend}: ok; {renderer}; round corners are {round_}; first frames '
                          + ' '.join(f'{number}:{ms:.1f}' for number, ms in first)
                          + f'; a second window in {statistics.median(took):.1f} ms, at most {max(took):.1f}', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
