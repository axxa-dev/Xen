"""The scenario of `bench/together.py` on the desktop of a macOS guest, driven from the machine that reaches it.

usage: python3 bench/macos/together.py BINARY_IN_GUEST OUT_DIR [--backends software,metal,vulkan] [--parts a,b]

BINARY_IN_GUEST is a `windows` built in the guest; its windows belong to one another (D-0056). Input goes in through the
hypervisor's devices, as in `bench/macos/windows.py`, the example says which window it reached, and where each stands is
read from pictures of the example's windows, and of nothing else on the screen, which stay in OUT_DIR. A person must be
signed in at the guest's desktop. Nothing is pressed or typed if that is locked.

Parts: `common` is the scenario every system runs, from the same file. `desktop` is what this one makes of a group of
windows: in the Dock, hidden, covering the screen, behind another program, sized by its edge, and which title bar is lit.
Without `--parts` both. The environment is that of `bench/macos/windows.py`. This machine needs Pillow.
"""
import argparse
import importlib.util
import os
import shlex
import sys
import time
from contextlib import contextmanager
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter

HERE = Path(__file__).resolve().parent
# `bench/together.py` means the `windows` beside it, and not the one beside this file.
sys.path.insert(0, str(HERE.parent))
import places
import together
from together import CHILD, Together, among_others, scenario
from windows import A, B, COLOURS, SIZE, STRIP

spec = importlib.util.spec_from_file_location('macos_windows', HERE / 'windows.py')
mac = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mac)

LEFT_META, H, TAB, ESCAPE = 125, 35, 15, 1
# What the kernel calls them, and what the hypervisor does.
KEYS = {A: 'a', B: 'b', H: 'h', TAB: 'tab', LEFT_META: 'meta_l', ESCAPE: 'esc'}
BUTTONS = {places.LEFT: 'left', places.RIGHT: 'right'}
# The window server of a guest without a graphics card is up to so many levels off a colour.
ROUNDING = 2


class Hand:
    """The pointer and the keyboard of the guest, as a place has them."""

    def __init__(self):
        self.hand = mac.Hand(places.SCREEN)

    def move(self, x, y):
        self.hand.send(*self.hand.place(x, y))

    def button(self, code, down):
        self.hand.send({'type': 'btn', 'data': {'down': down, 'button': BUTTONS[code]}})

    def key(self, code, down):
        self.hand.send({'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': KEYS[code]}}})


def near(picture, colour):
    """A mask of where a picture has a colour, as nearly as the window server keeps it."""
    seen = Image.new('L', picture.size, 255)
    for band, shift in zip(picture.split(), (16, 8, 0)):
        level = colour >> shift & 255
        seen = ImageChops.multiply(seen, band.point([255 if abs(value - level) <= ROUNDING else 0 for value in range(256)]))
    return seen


def rim(colour, white):
    """What a window server that draws with a graphics card makes of a colour along the edges of a window: it lays a line
    of a point over them, a fifth of it white, and a little more at the top."""
    return sum(round(level + (255 - level) * white) << shift for shift in (16, 8, 0) for level in [colour >> shift & 255])


def carried(picture, colour):
    """A mask of where a colour lies over another as nine parts of ten: so such a window server shows what is dragged. The
    edges of letters have many colours, and are thinner."""
    seen = Image.new('L', picture.size, 255)
    for band, shift in zip(picture.split(), (16, 8, 0)):
        least = (colour >> shift & 255) * .9 - ROUNDING
        seen = ImageChops.multiply(seen, band.point([255 if least <= value <= least + 25.5 + 2 * ROUNDING else 0
                                                     for value in range(256)]))
    return seen.filter(ImageFilter.MinFilter(5)).filter(ImageFilter.MaxFilter(5))


def painted(picture, colours, dragged=()):
    """The picture, with these colours as they were painted. What is dragged has the last ones."""
    known = [(colour, near(picture, colour)) for colour in (*colours, *dragged)]
    known += [(colour, near(picture, rim(colour, white))) for colour in colours for white in (.2, .28)]
    taken = Image.new('L', picture.size, 0)
    for _, seen in known:
        taken = ImageChops.lighter(taken, seen)
    known += [(colour, ImageChops.subtract(carried(picture, colour), taken)) for colour in dragged]
    for colour, seen in reversed(known):
        exact = tuple(colour >> shift & 255 for shift in (16, 8, 0))
        picture.paste(exact, (0, 0, *picture.size), seen)
    return picture


class Desktop(places.Place):
    """The guest's desktop as a place. `eye` is the program that looks at it, and sees what runs here."""

    def __init__(self, logs, eye):
        # Its edges are where the guest's are, for the scenarios too.
        places.SCREEN = together.SCREEN = mac.screen()
        super().__init__('macOS', {}, logs, Hand(), self.look, wide=places.SCREEN[0])
        self.probe, self.running = eye, set()

    def look(self, path):
        """Writes a picture of the screen."""
        path.write_bytes(mac.picture(self.probe, places.SCREEN, self.running))

    def woken(self, client):
        """How often the threads of a program were given a processor so far."""
        return int(mac.guest(f'{self.probe} woken {client.number}'))

    @contextmanager
    def client(self, program, *args, **more):
        self.started += 1
        # The guest's shell reads the name of the program, as it does for `bench/macos/windows.py`, and becomes it: the
        # number it says is the program's.
        given = shlex.join(f'{name}={value}' for name, value in more.items())
        command = [*mac.GUEST, f'echo $$; exec env {given} {program} {shlex.join(args)}']
        client = places.Client(command, os.environ, self.logs / f'{self.started}-{Path(program).name}.log')
        number = None
        try:
            number = int(client.until('the number of the program', str.isdigit, 20)[1])
            self.running.add(number)
            client.number = number
            yield client
        finally:
            self.release()
            # It does not end with the shell it was started from.
            if number and client.process.poll() is None:
                mac.guest(f'kill {number}')
            client.close()
            self.running.discard(number)


class Windows(Together):
    """The example on that desktop."""

    def __init__(self, place, client, out):
        super().__init__(place, client, out)
        self.satellites = False

    def around(self, name, page, attached=None, ends=None, timeout=5):
        """The Dock keeps something for itself as well, and grows with the programs that run."""
        super().around(name, page, attached, ends or mac.free(), timeout)

    def picture(self, name):
        return painted(super().picture(name), COLOURS)

    def boxes(self, picture):
        """Where each window's page is seen: the rows and the columns of which it has some length in its colour. Letters and
        shadows have a pixel of any colour here and there."""
        found = {}
        for number, colour in enumerate(COLOURS):
            seen = near(picture, colour)
            width, height = seen.size
            rows = seen.resize((1, height), Image.BOX).tobytes()
            columns = seen.resize((width, 1), Image.BOX).tobytes()
            rows = [at for at, part in enumerate(rows) if part * width / 255 > 16]
            columns = [at for at, part in enumerate(columns) if part * height / 255 > 16]
            if rows and columns:
                found[number] = columns[0], rows[0], columns[-1] + 1, rows[-1] + 1
        return found

    def together(self, *codes):
        """Presses these keys at once."""
        for code in codes:
            self.place.key(code, True)
            time.sleep(.03)
        for code in reversed(codes):
            self.place.key(code, False)
            time.sleep(.03)

    def lamp(self, name, number, numbers):
        """Whether the title the system draws over a window is lit. That of the main window is, which one that is attached
        never becomes. The buttons beside it have their colours only while that very window has the keyboard."""
        picture, boxes = self.shown(name, numbers)
        left, top, right, _ = boxes[number]
        bar = top - STRIP - mac.BAR
        dark, light = picture.crop((left + 100, bar + 5, right - 100, bar + mac.BAR - 5)).convert('L').getextrema()
        return light - dark > 95

    def opened(self, number):
        self.until(f'the first frame of {number}', lambda line: line.startswith(f'{number} first'), 20)
        self.settle()

    def home(self, name):
        """Has window 0 stand where there is room on every side of it."""
        self.opened(0)
        _, boxes = self.shown(name, [0])
        left, top = boxes[0][:2]
        # The title bar of the system is above the strip the example paints.
        grip = STRIP // 2 if name.startswith('frameless') else STRIP + mac.BAR // 2
        self.drag((left + 250, top - grip), (440 - left, 380 - top))
        time.sleep(.3)


def desktop(place, start):
    """What the system does with a group of windows. `start` begins a run of the example."""
    w, h = CHILD
    width, height = SIZE
    side = {1: (width, 40, w, h)}
    with start('frameless') as windows:
        windows.home('frameless')
        windows.tell('show 1')
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        windows.stands('side', side)

        # Gone and back again as one, and what is attached knows whether it is seen.
        windows.settle()
        windows.tell('0 minimize')
        windows.shown('dock', [])
        windows.settle(.6)
        assert windows.state[1]['visible'] == '0', windows.state[1]
        windows.tell('0 focus')
        windows.stands('undock', side)
        windows.settle(.6)
        assert windows.state[1]['visible'] == '1', windows.state[1]
        page = windows.stands('before-hiding', side)
        windows.press_in('press-hidden', 0, (page[2] - 40, page[3] - 30))
        windows.together(LEFT_META, H)
        windows.shown('hidden', [])
        windows.together(LEFT_META, TAB)
        windows.stands('unhidden', side)

        # Over a parent that covers the screen.
        windows.tell(f'1 on 0 100 100 {w} {h}')
        windows.stands('over', {1: (100, 100, w, h)})
        windows.tell('0 fullscreen on')
        windows.until('the whole screen', lambda line: line.startswith('0 state') and 'fullscreen=1' in line)
        page = windows.stands('covering', {1: (100, 100, w, h)})
        assert page[0] == 0 and page[2] == places.SCREEN[0], f'the page is at {page}'
        windows.settle()
        windows.press_in('press-covering', 1, (page[0] + 100 + w - 30, page[1] - STRIP + 100 + h - 20))
        assert windows.type('type-covering', A) == '1 text "a"'
        windows.stands('still-covering', {1: (100, 100, w, h)})
        windows.tell('0 fullscreen off')
        windows.until('a window again', lambda line: line.startswith('0 state') and 'fullscreen=0' in line)
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        windows.stands('uncovering', side)

        # The one that was attached last lies over the one before it.
        windows.tell('show 2')
        windows.tell(f'2 on 0 {width} 140 {w} {h}')
        page = windows.stands('siblings', {2: (width, 140, w, h)}, [1, 2])
        windows.tell('drop 2')
        windows.stands('one-sibling', side)

        # Another program covers both where they meet. A press in the one that is attached brings the two before it.
        with start('frameless') as other:
            other.tell('show 5')
            other.opened(5)
            other.tell('0 close')
            # It opens where the system has it: maybe over the two, or with its shadow on them.
            _, boxes = other.shown('other', [0, 1, 5], maybe=[0, 1])
            left, top = boxes[5][:2]
            other.drag((left + 250, top - STRIP // 2), (page[0] + 80 - left, page[1] + 60 - top))
            time.sleep(.3)
            _, boxes = other.shown('covered', [0, 1, 5])
            assert boxes[1][0] > page[2], f'the other program covers nothing: {boxes}'
            windows.press_in('press-behind', 1, (page[2] + w - 30, page[1] - STRIP + 40 + h - 20))
            windows.stands('before', side, [0, 1, 5])

        # The person sizes the parent by the edge something is attached to: that goes along, also before it is let go.
        windows.tell(f'1 on 0 {-w} 40 {w} {h}')
        page = windows.stands('edge', {1: (-w, 40, w, h)})
        windows.reach(page[0] + 2, page[3] - 20)
        windows.place.press()
        windows.place.glide(page[0] - 58, page[3] - 20)
        held = windows.stands('edge-held', {1: (-w, 40, w, h)})
        windows.place.release()
        assert abs(held[0] - page[0] + 60) < 6 and held[2] == page[2], f'{page} became {held}'
        windows.stands('edge-sized', {1: (-w, 40, w, h)})

        # It gives the keyboard back to the window it belongs to, whatever else there is.
        windows.settle()
        windows.press_in('press-last', 1, (held[0] - 30, held[1] - STRIP + 40 + h - 20))
        windows.settle()
        assert windows.focused() == [1], windows.state
        windows.tell('drop 1')
        windows.settle()
        assert windows.state[0]['focused'] == '1' and windows.type('type-last', B) == '0 text "b"'

    # Of the title bars the system draws the parent's is lit, and of no other window.
    with start() as windows:
        windows.home('framed')
        windows.tell('show 1')
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        page = windows.stands('framed', side)
        windows.press_in('press-framed', 1, (page[2] + w - 30, page[1] - STRIP + 40 + h - 20))
        windows.settle()
        assert windows.focused() == [1] and windows.lamp('lamp', 0, [0, 1]), 'the title bar of the parent is out'
        windows.tell('show 4')
        windows.opened(4)
        _, boxes = windows.shown('two', [0, 1, 4], maybe=[0, 1])
        left, top = boxes[4][:2]
        windows.drag((left + 250, top - STRIP - mac.BAR // 2), (40 - left, 100 - top))
        time.sleep(.3)
        assert windows.lamp('lamp-other', 4, [0, 1, 4]) and not windows.lamp('lamp-none', 0, [0, 1, 4])
        windows.press_in('press-again', 1, (page[2] + w - 30, page[1] - STRIP + 40 + h - 20))
        windows.settle()
        assert windows.lamp('lamp-back', 0, [0, 1, 4]) and not windows.lamp('lamp-gone', 4, [0, 1, 4])


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('binary')
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--backends', default='software')
    arguments.add_argument('--parts', default='common,desktop')
    asked = arguments.parse_args()
    mac.awake()
    failed = 0
    with mac.probe() as eye:
        for backend in asked.backends.split(','):
            for part in asked.parts.split(','):
                out = asked.out.resolve() / f'{part}-{backend}'
                out.mkdir(parents=True, exist_ok=True)
                place = Desktop(out, eye)

                @contextmanager
                def start(*words):
                    with place.client(asked.binary, backend, *words, RUST_BACKTRACE='1') as client:
                        yield Windows(place, client, out)
                try:
                    if part == 'common':
                        with start('frameless') as windows:
                            pace = scenario(windows)
                        among_others(lambda: start('frameless'))
                        print(f'{part} {backend}: ok; {pace} frames a second in an attached window', flush=True)
                    else:
                        desktop(place, start)
                        print(f'{part} {backend}: ok', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{part} {backend}: FAILED: {error}; see {out}', flush=True)
                finally:
                    place.hand.hand.close()
    return failed


if __name__ == '__main__':
    sys.exit(main())
