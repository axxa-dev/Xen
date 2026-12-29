"""Drive the `windows` example on private compositors where its windows belong to one another (D-0056), and read the
pixels; see docs/development.md.

A window is attached to another, moved along its sides, pulled there by a person, typed in, put inside, and taken out
again; then another program lies over the two, and the parent is minimised. Input is injected into the compositor, the
example says on its standard output which window it reached, and where each stands is read from the composed picture:
each window has a colour of its own.
"""

import argparse
import sys
import time
from contextlib import contextmanager
from pathlib import Path

import places
from places import SCREEN
from windows import A, B, COLOURS, LEFT_ALT, SIZE, STRIP, Windows

ESCAPE = 1

# The strip every window paints is one colour, so a window is seen from under its strip on.
CHILD = (160, 140)
# The colour of a satellite.
LABEL = 0x806080
TAB, LEFT_SUPER = 15, 125

# Where a desktop does less for what is attached than the others, by its name and whether the program is one of its X
# server's. It lies over the windows of every program: what the X11 window manager of Weston does not place, and any popup
# of COSMIC.
FLOATS = ('Weston', True), ('COSMIC', False)
# A press in it brings no keyboard from a window that stands alone, of another program or of its own.
DEAF = ('Weston', True),
# It is held on the screen when its parent goes to the edge.
HELD = ('Mutter', True), ('GNOME', True)


class Together(Windows):
    def __init__(self, place, client, out):
        super().__init__(place, client, out)
        self.x11 = 'DISPLAY' in place.env
        # What is shown beside a window without being one: no program of an X server has that yet.
        self.satellites = not self.x11
        self.desktop = place.name, self.x11
        # A press brings a window forward where there is a window manager.
        self.managed = not hasattr(place, 'stand')

    def stands(self, name, wanted, numbers=None, timeout=5):
        """Waits until each window's page is at its corner from the page of window 0, and as large as far as the screen
        goes. Returns where that one is on the screen."""
        deadline = time.monotonic() + timeout
        while True:
            boxes = self.boxes(self.picture(name))
            problem = None
            if set(boxes) != set(numbers or wanted) | {0}:
                problem = f'{sorted(boxes)} on the screen'
            else:
                left, top = boxes[0][:2]
                for number, (x, y, w, h) in wanted.items():
                    l, t, r, b = boxes[number]
                    seen, w = (l - left, t - top, r - l, b - t + STRIP), min(w, SCREEN[0] - left - x)
                    if any(abs(one - other) > self.lined for one, other in zip(seen, (x, y, w, h))):
                        problem = f'window {number} is at {seen}, not {(x, y, w, h)}'
            if problem is None:
                return boxes[0]
            assert time.monotonic() < deadline, f'{name}: {problem}'
            time.sleep(.05)

    def labelled(self, name, wanted, timeout=5):
        """Waits until the satellite is at its corner from the corner of window 0, and as large, or until none is seen."""
        deadline = time.monotonic() + timeout
        while True:
            picture = self.picture(name)
            seen = self.bounds(picture, LABEL)
            if seen:
                page = self.boxes(picture)[0]
                left, top = page[0], page[1] - STRIP
                seen = seen[0] - left, seen[1] - top, seen[2] - seen[0], seen[3] - seen[1]
            if seen == wanted or seen and wanted and max(abs(a - b) for a, b in zip(seen, wanted)) <= self.lined:
                return
            assert time.monotonic() < deadline, f'{name}: the satellite is at {seen}, not {wanted}'
            time.sleep(.05)

    def press_in(self, name, number, point):
        self.reach(*point)
        self.place.press()
        time.sleep(.03)
        self.place.release()
        line = self.until(f'{name}: a press', lambda line: ' press ' in line)
        assert line.startswith(f'{number} press'), f'{name}: {line}'

    def forward(self, name, number, point, corner):
        """A person brings a window that stands alone forward, by a press in it. Where there is no window manager a
        press moves no window, and the place does."""
        if not self.managed:
            self.place.stand(f'Window {number}', *corner)
        self.press_in(name, number, point)

    def tops(self, name, wanted, timeout=5):
        """Waits until these points of the screen show the windows with these numbers, and go on doing so."""
        deadline, before = time.monotonic() + timeout, None
        while True:
            picture = self.picture(name)
            colours = {point: int('%02x%02x%02x' % picture.getpixel(point), 16) for point in wanted}
            seen = {point: COLOURS.index(colour) if colour in COLOURS else None for point, colour in colours.items()}
            if seen == wanted == before:
                return
            assert time.monotonic() < deadline, f'{name}: {seen} on top, not {wanted}'
            before = seen
            time.sleep(.15)

    def around(self, name, page, attached=None, ends=SCREEN, timeout=5):
        """Waits until window 0, whose page is there on the screen, was told how far that goes around it, and window 1 the
        same from the place it is attached at. A bar may keep something for itself at the top. `ends` is where the screen
        ends at the right and below."""
        left, top = page[0] - self.lined, page[1] - STRIP
        corners = {0: (left, top)}
        if attached:
            corners[1] = left + attached[0], top + attached[1]
        deadline = time.monotonic() + timeout
        while True:
            self.settle(.05)
            told = {number: self.state[number]['reach'] for number in corners}
            if '-' not in told.values():
                areas = {number: [float(at) for at in reach.split(',')] for number, reach in told.items()}
                # From here to the ends of the screen.
                found = {number: (x + left, y + top, x + w + left, y + h + top)
                         for number, (x, y, w, h) in areas.items() for left, top in (corners[number],)}
                if all((x, right, low) == (0, *ends) and 0 <= y < 40 for x, y, right, low in found.values()):
                    return
            assert time.monotonic() < deadline, f'{name}: {told} of the screen around windows at {corners}'

    def back(self):
        """Has the minimised window 0 come back: a person does that with the keyboard, and on an X server a program may
        ask for it. False where nothing does."""
        # The switch begins at the window that has the keyboard in Mutter, and at the first one in Weston.
        switch = {'Mutter': (LEFT_ALT, 1), 'GNOME': (LEFT_ALT, 1), 'Weston': (LEFT_SUPER, 2)}
        held, times = switch.get(self.place.name, (None, 0))
        if held:
            for key, down in (held, True), *((TAB, True), (TAB, False)) * times, (held, False):
                self.place.key(key, down)
                time.sleep(.05)
        elif self.x11:
            self.tell('0 focus')
        return bool(held) or self.x11

    def lit(self):
        return sorted(number for number, state in self.state.items() if state['active'] == '1')


def scenario(windows):
    """One window from place to place, beside the one the run began with."""
    w, h = CHILD
    windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
    windows.settle()
    assert windows.state[0]['attached'] == '1', windows.state
    windows.stand(0, [0])
    # In the middle of the screen, so that there is room on every side.
    _, boxes = windows.shown('home', [0])
    left, top = boxes[0][:2]
    windows.shift(0, boxes[0], (440 - left, 380 - top))
    time.sleep(.3)
    home = windows.shown('middle', [0])[1][0]

    # Attached on every side: whole, for a part of the side, and by a single unit.
    width, height = SIZE
    windows.tell('show 1')
    windows.tell(f'1 on 0 {width} 40 {w} {h}')
    windows.stands('right', {1: (width, 40, w, h)})
    windows.settle()
    assert windows.state[1]['size'] == f'{w}x{h}' and windows.state[1]['stands'] == 'Attached', windows.state[1]
    for name, place in {
        'left': (-w, 40), 'top': (60, -h), 'bottom': (60, height), 'part': (width, height - 30), 'unit': (width, 1 - h),
        'over': (width - 60, 60),
    }.items():
        windows.tell(f'1 on 0 {place[0]} {place[1]} {w} {h}')
        windows.stands(name, {1: (*place, w, h)})
    # Another size, together with another place.
    windows.tell(f'1 on 0 {-w - 50} 20 {w + 50} {h + 60}')
    windows.stands('larger', {1: (-w - 50, 20, w + 50, h + 60)})
    windows.tell(f'1 on 0 {width} 40 {w} {h}')
    windows.stands('back', {1: (width, 40, w, h)})

    # A person moves the parent: both go.
    page = windows.stands('before', {1: (width, 40, w, h)})
    windows.shift(0, page, (-60, -40))
    time.sleep(.3)
    moved = windows.stands('moved', {1: (width, 40, w, h)})
    assert abs(moved[0] - page[0] + 60) < 12 and abs(moved[1] - page[1] + 40) < 12, f'{page} went to {moved}'
    page = moved
    windows.around('moved', page, (width, 40))
    # To the edge of the screen, with what is attached half past it, and back.
    left = SCREEN[0] - w // 2 - width
    windows.shift(0, page, (left - page[0], 0))
    time.sleep(.3)
    past = SCREEN[0] - w - left if windows.desktop in HELD else width
    edge = windows.stands('edge', {1: (past, 40, w, h)})
    windows.around('edge', edge, (width, 40))
    # At the other side there is room for it.
    windows.tell(f'1 on 0 {-w} 40 {w} {h}')
    windows.stands('other-side', {1: (-w, 40, w, h)})
    windows.around('other-side', edge, (-w, 40))
    # Whoever took it away for want of room hears when there is some again, though nothing is attached.
    windows.tell('drop 1')
    windows.stands('none-attached', {}, [0])
    windows.shift(0, edge, (page[0] - edge[0], page[1] - edge[1]))
    time.sleep(.3)
    page = windows.stands('from-the-edge', {}, [0])
    windows.around('from-the-edge', page)
    windows.tell('show 1')
    windows.tell(f'1 on 0 {width} 40 {w} {h}')
    windows.stands('attached-anew', {1: (width, 40, w, h)})
    windows.around('attached-anew', page, (width, 40))

    # What is pressed and typed there is that window's, and the parent stays lit.
    windows.settle()
    corner = page[0] + width, page[1] - STRIP + 40
    inside = corner[0] + w - 30, corner[1] + h - 20
    windows.press_in('press-1', 1, inside)
    windows.settle()
    assert windows.focused() == [1], windows.state
    assert windows.type('type-1', A) == '1 text "a"'
    assert windows.lit() == [0, 1], windows.state
    windows.press_in('press-0', 0, (page[2] - 40, page[3] - 30))
    windows.settle()
    assert windows.focused() == [0] and windows.lit() == [0], windows.state
    assert windows.type('type-0', B) == '0 text "b"'

    # The person pulls it along the side; let go it is in order.
    grip = corner[0] + 100, corner[1] + 14
    windows.drag(grip, (9, 60))
    line = windows.until('it was let go', lambda line: line.startswith('1 stands'))
    assert line.startswith('1 stands On(0'), line
    windows.stands('pulled', {1: (width, height - h, w, h)})
    # Around the corner, to another side.
    corner = corner[0], page[1] - STRIP + height - h
    windows.drag((corner[0] + 100, corner[1] + 14), (-200, 160))
    windows.until('it was let go', lambda line: line.startswith('1 stands On(0'))
    windows.stands('around', {1: (width - 200, height, w, h)})
    # By its edge.
    windows.settle()
    corner = page[0] + width - 200, page[1] - STRIP + height
    windows.drag((corner[0] + w - 3, corner[1] + 90), (40, 0))
    windows.until('it was let go', lambda line: line.startswith('1 stands On(0'))
    windows.stands('sized', {1: (width - 200, height, w + 40, h)})

    # The parent becomes smaller and larger, and what is attached follows the side.
    for size in ((300, 200), (420, 260), SIZE):
        windows.tell(f'0 size {size[0]} {size[1]}')
        windows.tell(f'1 on 0 {size[0]} 30 {w} {h}')
        windows.stands(f'resized-{size[0]}', {1: (size[0], 30, w, h)})

    # What is attached has windows of its own, and takes them along.
    windows.tell('show 2')
    windows.tell(f'2 on 1 {w} 20 120 100')
    windows.stands('chain', {1: (width, 30, w, h), 2: (width + w, 50, 120, 100)})
    windows.tell(f'1 on 0 {width} 60 {w} {h}')
    windows.stands('chain-moved', {1: (width, 60, w, h), 2: (width + w, 80, 120, 100)})
    # A satellite stands against what is attached to what is attached, and goes along.
    if windows.satellites:
        windows.tell('2 label 120 30 60 50')
        windows.labelled('label', (width + w + 120, 110, 60, 50))
        windows.tell(f'1 on 0 {width} 20 {w} {h}')
        windows.labelled('label-moved', (width + w + 120, 70, 60, 50))
        windows.tell(f'1 on 0 {width} 60 {w} {h}')
        windows.tell('2 label off')
        windows.labelled('no-label', None)
    # Gone from its place, the parent takes both from the screen and brings them back.
    windows.tell(f'1 on 0 {width + 500} 60 {w} {h}')
    windows.stands('apart', {}, [0])
    windows.tell(f'1 on 0 {width} 60 {w} {h}')
    windows.stands('together', {1: (width, 60, w, h), 2: (width + w, 80, 120, 100)})
    windows.tell('drop 2')
    windows.stands('chain-dropped', {1: (width, 60, w, h)})

    # Into the parent, typing on, and out of it again: it is one window all the way. The one that is gone may have had the
    # keyboard, as a window that stood alone for a moment, and says nothing more.
    windows.settle()
    windows.state.pop(2, None)
    page = windows.stands('here', {1: (width, 60, w, h)})
    windows.press_in('press-again', 1, (page[2] + w - 30, page[1] - STRIP + 60 + h - 20))
    assert windows.type('type-again', B) == '1 text "ab"'
    windows.tell(f'1 in 0 120 80 {w} {h}')
    windows.stands('inside', {1: (120, 80, w, h)})
    windows.settle(.7)
    assert windows.state[1]['stands'] == 'Inside' and windows.focused() == [1], windows.state
    assert windows.type('type-inside', A) == '1 text "aba"'
    # Who takes the parent by its strip moves it, and goes on writing in what is inside it. Without a window manager the
    # press moves nothing: there it is made all the same, and the place moves the window after it.
    for at, way in (250, (-30, 20)), (230, (30, -20)):
        if hasattr(windows.place, 'stand'):
            windows.reach(page[0] + at, page[1] - STRIP // 2)
            windows.place.press()
            time.sleep(.05)
            windows.place.release()
            windows.settle()
            assert windows.focused() == [1], windows.state
        windows.shift(0, page, way)
        windows.settle()
        page = windows.stands('moved-around-it', {1: (120, 80, w, h)})
        assert windows.focused() == [1], windows.state
    assert windows.type('type-moved', B) == '1 text "abab"'
    # A person pulls it out to a side of the parent, along that, and in again, all in one movement.
    grip = page[0] + 120 + 60, page[1] - STRIP + 80 + 14
    windows.reach(*grip)
    windows.place.press()
    time.sleep(.05)
    windows.place.glide(grip[0] + width - 110, grip[1] + 20, 16)
    windows.stands('pulled-out', {1: (width, 100, w, h)})
    windows.place.glide(grip[0] + width - 90, grip[1] + 60, 16)
    windows.stands('pulled-on', {1: (width, 140, w, h)})
    windows.place.glide(grip[0] + 10, grip[1] - 20, 16)
    windows.stands('pulled-in', {1: (130, 60, w, h)})
    windows.place.release()
    line = windows.until('it was let go', lambda line: line.startswith('1 stands'))
    assert line.startswith('1 stands In(0'), line
    windows.stands('inside-again', {1: (130, 60, w, h)})
    # Escape takes it back from there to where it was taken, and what the hand does until it lets go is nothing. On KWin
    # a pointer that rests is over nothing once the window it was over is gone, so the hand moves by a little.
    windows.settle()
    windows.place.glide(grip[0] + 11, grip[1] - 20, 1)
    windows.place.glide(grip[0] + 10, grip[1] - 20, 1)
    windows.place.press()
    time.sleep(.05)
    windows.place.glide(grip[0] + width - 110, grip[1] + 20, 16)
    windows.stands('pulled-away', {1: (width, 100, w, h)})
    windows.place.tap(ESCAPE)
    windows.stands('taken-back', {1: (130, 60, w, h)})
    windows.place.glide(grip[0] + 10, grip[1] - 20, 8)
    windows.place.release()
    said = windows.settle()
    assert not any(line.startswith('1 stands') for line in said), said
    windows.stands('as-it-was', {1: (130, 60, w, h)})
    windows.settle(.7)
    assert windows.state[1]['stands'] == 'Inside' and windows.focused() == [1], windows.state
    windows.tell(f'1 on 0 {-w} 60 {w} {h}')
    windows.stands('outside', {1: (-w, 60, w, h)})
    windows.settle(.7)
    assert windows.focused() == [1], windows.state
    assert windows.type('type-outside', A) == '1 text "ababa"'
    # Who writes in what is inside it goes on as that one comes to stand alone, and as it comes back.
    windows.tell('show 2')
    windows.tell('2 in 1 10 50 110 80')
    page = windows.stands('inside-it', {1: (-w, 60, w, h), 2: (10 - w, 110, 110, 80)})
    windows.settle()
    # Above its buttons.
    windows.press_in('press-2', 2, (page[0] - w + 60, page[1] - STRIP + 156))
    assert windows.type('type-2', A) == '2 text "a"'
    windows.tell('1 alone')
    windows.shown('alone-around-it', [0, 1, 2])
    if not windows.managed:
        windows.place.stand('Window 1', 40, 600)
    windows.settle(.7)
    assert windows.state[1]['stands'] == 'Alone' and windows.focused() == [2], windows.state
    assert windows.type('type-2-alone', B) == '2 text "ab"'
    windows.tell(f'1 on 0 {-w} 60 {w} {h}')
    windows.stands('attached-around-it', {1: (-w, 60, w, h), 2: (10 - w, 110, 110, 80)})
    windows.settle(.7)
    assert windows.focused() == [2], windows.state
    assert windows.type('type-2-back', A) == '2 text "aba"'
    windows.tell('drop 2')
    windows.settle()
    windows.tell('1 alone')
    windows.shown('alone', [0, 1])
    windows.settle()
    assert windows.state[1]['stands'] == 'Alone', windows.state[1]
    # Out of sight and back it takes along what is attached to it.
    windows.tell('show 2')
    windows.tell(f'2 on 1 {w - 60} 50 100 80')
    windows.shown('two', [0, 1, 2])
    windows.tell('ready 1')
    windows.shown('hidden', [0])
    windows.tell('show 1')
    windows.shown('seen', [0, 1, 2])
    windows.tell('drop 2')
    windows.shown('one', [0, 1])
    windows.tell(f'1 on 0 {width} 60 {w} {h}')
    windows.stands('attached-again', {1: (width, 60, w, h)})

    # A film in an attached window costs its parent no frame.
    windows.settle()
    windows.tell('1 spin on')
    windows.until('a whole second', lambda line: line.startswith('1 pace'))
    pace = int(windows.until('the pace', lambda line: line.startswith('1 pace')).split()[2])
    windows.tell('1 spin off')
    windows.settle()
    windows.tell('drop 1')
    windows.stands('dropped', {}, [0])
    # The parent closes: it takes along what is attached to it, and the run is over.
    windows.tell('show 3')
    windows.tell(f'3 on 0 {width} 60 {w} {h}')
    windows.stands('last', {3: (width, 60, w, h)})
    windows.tell('0 close')
    assert windows.client.process.wait(5) == 0
    windows.settle(.05)
    return pace


def covered(windows):
    """What is attached lies over all of its parent, so nobody sees that one. It is told that the keyboard went to another
    window and came back, and then that it is to fill the screen. Some compositors never say that it is time for a frame
    of what nobody sees, and it answers them all the same. An X server inside one waits for that itself, and nothing a
    program draws meanwhile is seen: Xwayland under Mutter does."""
    width, height = SIZE
    windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
    windows.settle()
    windows.stand(0, [0])
    windows.tell('show 1')
    windows.tell(f'1 on 0 0 0 {width} {height}')
    windows.shown('covered', [1])
    windows.tell('show 2')
    windows.until('the first frame of 2', lambda line: line.startswith('2 first'))
    windows.stand(2, [1, 2])
    for turn, number in enumerate((1, 2, 1, 2, 1)):
        windows.click(f'covered-{turn}', number, [1, 2])
        windows.settle()
        assert windows.focused() == [number], windows.state
    windows.tell('0 maximize on')
    deadline = time.monotonic() + 5
    while True:
        box = windows.boxes(windows.picture('filled')).get(0)
        if box and box[2] - box[0] > .9 * SCREEN[0] and box[3] - box[1] > .8 * SCREEN[1]:
            break
        assert time.monotonic() < deadline, f'the parent does not fill the screen: it is seen at {box}'
        time.sleep(.05)
    windows.settle()
    windows.click('filled', 0, windows.boxes(windows.picture('filled')))


def on_two_screens(start, beside):
    """To the right of the screen is another, lower one. The screen goes on over that at the height it has."""
    (width, height), (w, h) = SIZE, CHILD
    with start() as windows:
        windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
        page = windows.shown('one-of-two', [0])[1][0]
        windows.tell('show 1')
        windows.tell(f'1 on 0 {width} 40 {w} {h}')
        windows.stands('attached', {1: (width, 40, w, h)})
        both = SCREEN[0] + beside[0]
        # Level with the other screen, below it, on both, and on the other alone.
        for name, corner, ends in (
            ('level', (440, 160), (both, SCREEN[1])), ('below', (440, beside[1] + 20), SCREEN),
            ('across', (SCREEN[0] - 200, 160), (both, SCREEN[1])), ('beyond', (SCREEN[0] + 120, 160), (both, beside[1])),
        ):
            by = corner[0] - page[0], corner[1] + STRIP - page[1]
            windows.shift(0, page, by)
            time.sleep(.3)
            page = page[0] + by[0], page[1] + by[1], page[2] + by[0], page[3] + by[1]
            if name != 'beyond':
                found = windows.boxes(windows.picture(name))[0]
                assert all(abs(one - other) < 12 for one, other in zip(found[:2], page)), f'{name}: {found}, not {page}'
                page = *found[:2], found[0] + width, found[1] + height - STRIP
            else:
                # Nobody takes a picture of it there: it says itself where that is, and that has to be near.
                deadline = time.monotonic() + 5
                while True:
                    windows.settle(.1)
                    x, y = (-round(float(at)) for at in windows.state[0]['reach'].split(',')[:2])
                    if abs(x - page[0]) < 12 and abs(y + STRIP - page[1]) < 12:
                        break
                    assert time.monotonic() < deadline, f'{name}: at {x},{y}, not {page}'
                page = x, y + STRIP, x + width, y + height
            windows.around(name, page, (width, 40), ends)
        windows.tell('0 close')
        assert windows.client.process.wait(5) == 0


def among_others(start):
    """Another program lies over the two, and either of them brings both forward. Minimised, the parent takes along what
    is attached to it, and brings it back. `start` runs the example."""
    (width, height), (w, h) = SIZE, CHILD
    # Where the two programs' windows are, a point of each that the other leaves free, and two where the other lies over
    # the parent and over what is attached to it.
    corner, under = (440, 340), (530, 310)
    parent, child, other = (480, 520), (930, 500), (850, 368)
    both = (760, 490), (840, 490)
    with start() as another:
        another.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
        another.tell('show 4')
        another.until('the first frame of 4', lambda line: line.startswith('4 first'))
        another.tell('0 close')
        _, boxes = another.shown('another', [4])
        another.shift(4, boxes[4], (under[0] - boxes[4][0], under[1] + STRIP - boxes[4][1]))
        time.sleep(.3)
        with start() as windows:
            windows.until('the first frame of 0', lambda line: line.startswith('0 first'), 20)
            _, boxes = windows.shown('both', [0, 4])
            windows.shift(0, boxes[0], (corner[0] - boxes[0][0], corner[1] + STRIP - boxes[0][1]))
            time.sleep(.3)
            windows.tell('show 1')
            windows.tell(f'1 on 0 {width} 40 {w} {h}')
            windows.stands('over-another', {1: (width, 40, w, h)}, [1, 4])
            # A satellite of the parent, at its upper edge, where the other program lies over it as well.
            label = 200, -40, 60, 50
            if windows.satellites:
                windows.tell('0 label {} {} {} {}'.format(*label))
                windows.labelled('label-over', label)

            # What is pressed comes forward, and what belongs to it with it.
            floats = windows.desktop in FLOATS
            beneath = dict(zip(both, (4, 1 if floats else 4)))
            forward = dict(zip(both, (0, 1)))
            another.forward('another-1', 4, other, under)
            windows.tops('another-1', beneath)
            windows.labelled('label-under', label if floats and windows.satellites else None)
            windows.settle()
            assert windows.lit() == [], windows.state
            windows.forward('parent', 0, parent, corner)
            windows.tops('parent', forward)
            if windows.satellites:
                windows.labelled('label-forward', label)
            windows.settle()
            assert windows.focused() == [0] and windows.lit() == [0], windows.state
            another.forward('another-2', 4, other, under)
            windows.tops('another-2', beneath)
            # One that is attached while its parent lies under another program comes over the parent and nothing else.
            windows.tell('drop 1')
            windows.tops('dropped', {both[0]: 4, both[1]: 4, parent: 0})
            windows.tell('show 1')
            windows.tell(f'1 on 0 {width} 40 {w} {h}')
            windows.tops('attached-beneath', {**beneath, parent: 0, child: 1})
            windows.press_in('attached', 1, child)
            windows.settle()
            if windows.desktop not in DEAF:
                assert windows.focused() == [1] and windows.lit() == [0, 1], windows.state
                assert windows.type('type-attached', A) == '1 text "a"'
                windows.tops('attached', forward if windows.managed else beneath)

            # niri puts no window away.
            minimises = windows.managed and windows.place.name != 'niri'
            if minimises:
                windows.tell('0 minimize')
                windows.shown('minimised', [4])
                windows.labelled('label-minimised', None)
            if minimises and windows.back():
                windows.shown('back', [0, 1, 4])
                # A Mutter without a desktop draws what it minimised in the corner until that has another size.
                windows.tell(f'0 size {width + 40} {height}')
                windows.tell(f'1 on 0 {width + 40} 40 {w} {h}')
                windows.tops('larger', {parent: 0})
                windows.press_in('back', 0, parent)
                windows.stands('restored', {1: (width + 40, 40, w, h)}, [1, 4])
            windows.tell('0 close')
            assert windows.client.process.wait(5) == 0
        another.tell('4 close')
        assert another.client.process.wait(5) == 0


@contextmanager
def opened(name, out, example, backend, **options):
    """A place, and what runs the example in it."""
    out.mkdir(parents=True, exist_ok=True)
    with places.open(name, out, **options) as place:
        @contextmanager
        def start():
            with place.client(example, backend, 'frameless', RUST_BACKTRACE='1') as client:
                yield Together(place, client, out)
        yield start


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,kwin')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        # Without its animations a Mutter that has no desktop never shows again what was minimised.
        lively = {'animated': True} if name.startswith('mutter') else {}
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            try:
                with opened(name, out, example, backend) as start, start() as windows:
                    pace = scenario(windows)
                with opened(name, out / 'among-others', example, backend, **lively) as start:
                    among_others(start)
                with opened(name, out / 'covered', example, backend) as start, start() as windows:
                    if windows.managed and not windows.x11:
                        covered(windows)
                if name.startswith('mutter'):
                    with opened(name, out / 'two-screens', example, backend, beside=(800, 600)) as start:
                        on_two_screens(start, (800, 600))
                print(f'{name} {backend}: ok; {pace} frames a second in an attached window', flush=True)
            except (AssertionError, RuntimeError) as error:
                failed += 1
                print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
