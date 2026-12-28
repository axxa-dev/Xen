"""Carry tabs between the windows of the `carry` example on private compositors; see docs/development.md.

The pointer is injected into the compositor, the example says on its standard output what it was told, and what is on
the screen is read from the composed picture: every shelf, every tab and what is under the pointer has a colour of its
own. A tab goes from each shelf to each, sixteen ways; then a carrying is ended in every way there is. With `--foreign`,
the program in `bench/foreign` stands beside it, once and then twice: it reads what it can of what is carried, drags what
it is not, and does with what it is given (D-0055) whatever a program could that means no good.
"""

import argparse
import os
import re
import resource
import signal
import sys
import time
from contextlib import contextmanager
from pathlib import Path

from PIL import Image, ImageChops

import places

# As the example paints them.
PAGES = ((0x203040, 0x35506a), (0x703020, 0x9a5040), (0x207030, 0x40a050), (0x602070, 0x8a40a0))
TABS = (0xf0b030, 0x30c0f0, 0xc0f030)
TAKEN, NOT = 0xf0f0f0, 0x909090
FOREIGN = 0x008888
STRIP, TAB = 32, (72, 28)
ESCAPE = 1
# How often a hostile program asks for each of five types at once, and how many files a program of a desktop may have open.
BEGS, FILES = 300, 1024
SHELVES = ('page 0', 'side 0', 'page 1', 'side 1')
# Every ordered pair of the four, each once, and back at the start.
WAY = (0, 0, 1, 1, 2, 2, 3, 3, 0, 2, 0, 3, 1, 3, 2, 1, 0)


def colour(shelf):
    kind, number = shelf.split()
    return PAGES[int(number)][kind == 'side']


class Shelves:
    """The example in a place, and what is on the screen of it."""

    def __init__(self, place, client, out):
        self.place, self.client, self.out, self.pictures = place, client, out, 0
        # An X server is a client of the compositor, and the host has no satellites on X11 yet.
        self.x11 = 'DISPLAY' in place.env
        # An X server inside a compositor is told nothing of the pointer once the window it went down on is closed. The
        # host keeps that one, unseen, but where it is not asked where its windows are it cannot keep it from being seen.
        self.blind = self.x11 and place.name == 'Weston'
        # While something is dragged that others could take, KWin keeps the key that ends it from the X server inside it,
        # which then hears nothing more until the button comes up: there it is not pressed.
        self.keeps = self.x11 and place.name == 'KWin'
        self.escapes = not self.keeps and place.gives_up(taken=True)

    def until(self, what, line, timeout=5):
        """Reads until exactly this is said, and returns what was said before it."""
        return self.client.until(what, lambda said: said == line, timeout)[2]

    def settle(self, pause=.3):
        return self.client.quiet(pause)

    def tell(self, line):
        self.client.tell(line)

    def picture(self):
        path = self.out / f'{self.pictures:03}.png'
        self.pictures += 1
        self.place.eye(path)
        with Image.open(path) as image:
            return image.convert('RGB')

    @staticmethod
    def box(picture, value, least=8):
        """Where a colour is seen: its bounds, or None."""
        want = tuple(value >> shift & 255 for shift in (16, 8, 0))
        apart = ImageChops.difference(picture, Image.new('RGB', picture.size, want)).convert('L')
        box = apart.point(lambda value: 255 if value == 0 else 0).getbbox()
        return box if box and box[2] - box[0] >= least and box[3] - box[1] >= least else None

    def seen(self, what, look, timeout=5):
        """Waits until `look` finds something in a picture of the screen, and returns it."""
        deadline = time.monotonic() + timeout
        while True:
            found = look(self.picture())
            if found:
                return found
            assert time.monotonic() < deadline, f'{what}: not on the screen; see {self.out}/{self.pictures - 1:03}.png'
            time.sleep(.05)

    def tab(self, number):
        """The middle of a tab, wherever it is."""
        left, top, right, bottom = self.seen(f'tab {number}', lambda picture: self.box(picture, TABS[number]))
        return (left + right) // 2 + 24, bottom - 4

    def free(self, shelf):
        """A point of a shelf that nothing covers."""
        want = tuple(colour(shelf) >> shift & 255 for shift in (16, 8, 0))

        def look(picture):
            box = self.box(picture, colour(shelf))
            if box:
                left, top, right, bottom = box
                clear = [(x, y) for y in range(bottom - 24, top + 8, -5) for x in range(right - 16, left + 12, -5)
                         if all(picture.getpixel((x + dx, y + dy)) == want for dx in (-8, 0, 8) for dy in (-8, 0, 8))]
                return clear[:1]
        return self.seen(shelf, look)[0]

    def bare(self):
        """A point where no window is, and room for one that opens there."""
        def look(picture):
            boxes = [self.box(picture, colour(shelf)) for shelf in SHELVES]
            for x, y in (900, 620), (1000, 240):
                if not any(box and box[0] <= x <= box[2] and box[1] - STRIP <= y <= box[3] + 8 for box in boxes):
                    return x, y
        return self.seen('a place without a window', look)

    def reach(self, x, y):
        self.place.move(max(x - 12, 0), max(y - 6, 0))
        time.sleep(.05)
        self.place.glide(x, y, 4)
        time.sleep(.1)

    def stand(self, number, goal):
        """Drags a window by its strip to a place of its own."""
        def corner(picture):
            return self.box(picture, colour(f'page {number}'), 40)
        if hasattr(self.place, 'stand'):
            return self.place.stand(f'Window {number}', goal[0], goal[1] - STRIP)
        left, top, *_ = self.seen(f'window {number}', corner)
        grip = left + 150, top - STRIP // 2
        self.reach(*grip)
        self.place.press()
        time.sleep(.05)
        self.place.glide(grip[0] + goal[0] - left, grip[1] + goal[1] - top)
        time.sleep(.05)
        self.place.release()

        def there(picture):
            box = corner(picture)
            return box and all(abs(at - to) < 12 for at, to in zip(box, goal))
        self.seen(f'window {number} at {goal}', there)
        time.sleep(.2)

    def take(self, number):
        """Presses a tab and carries it off."""
        self.settle(.05)
        x, y = self.tab(number)
        self.reach(x, y)
        self.place.press()
        time.sleep(.05)
        self.place.glide(x + 14, y + 6, 6)
        self.until(f'tab {number} is taken', f'begin {number}')

    def held(self, value, over=True):
        """What is under the pointer is seen there, held where it was taken. A KWin without a desktop leaves it behind
        `over` no window."""
        x, y = self.place.at

        def look(picture):
            box = self.box(picture, value)
            follows = over or self.x11 or self.place.name != 'KWin'
            return box and (not follows or box[0] <= x <= box[2] and box[1] <= y + 6 and y - 6 <= box[3])
        self.seen('what is carried, under the pointer', look)

    def tidy(self):
        """Has all tabs on the first window, and no other open."""
        for number in range(1, 8):
            self.tell(f'drop {number}')
        for number in range(3):
            self.tell(f'put {number} page 0')
        self.settle()

    def over(self, shelf):
        self.place.glide(*self.free(shelf))
        self.until(f'over {shelf}', f'over {shelf}')

    def let_go(self, ends):
        # A compositor that draws its picture itself takes some time to read that it would be taken there, more than a hand
        # that lets go at once.
        time.sleep(.1)
        self.place.release()
        told = self.until(f'the end: {ends}', f'ended {ends}')
        time.sleep(.05)
        return told

    def put(self, number, shelf):
        self.over(shelf)
        told = self.let_go('taken')
        assert f'drop {shelf}' in told, told
        assert f'tab {number} {shelf}' in told + self.settle(.05) or f'tab {number} {shelf}' in told, told


def passes(shelves):
    """Every way from a shelf to a shelf. Returns how many there are."""
    way = [SHELVES[at] for at in WAY]
    if shelves.x11:
        way = ['page 0', 'page 0', 'page 1', 'page 1', 'page 0']
    for step, (start, goal) in enumerate(zip(way, way[1:])):
        try:
            shelves.take(0)
            shelves.over(goal)
            if step % 4 == 0:
                shelves.held(TAKEN)
            told = shelves.let_go('taken')
            assert f'drop {goal}' in told and f'tab 0 {goal}' in told, told
        except AssertionError as error:
            raise AssertionError(f'{start} to {goal}: {error}') from error
    return len(way) - 1


def ends(shelves):
    """Every way a carrying ends, and what does not end it. Tab 1 begins on page 0 and tab 2 beside it. Returns after how
    many milliseconds the application heard that it was let go over nothing."""
    place, beside = shelves.place, not shelves.x11

    # Escape puts it back, where the system has it.
    shelves.take(1)
    shelves.over('page 1')
    if not shelves.keeps:
        place.tap(ESCAPE)
    if shelves.escapes:
        told = shelves.until('Escape', 'ended cancelled')
        assert 'gone page 1' in told, told
        place.release()
        time.sleep(.1)
    else:
        shelves.put(1, 'page 0')

    # Over nothing, after a rest and out of the movement: it becomes a window. Carried back from there, that window goes.
    late = 0
    for rests in True, False:
        shelves.take(1)
        place.glide(*shelves.bare())
        if rests:
            shelves.held(NOT, over=False)
        began = time.monotonic()
        place.release()
        when, *_ = shelves.client.until('let go over nothing', lambda line: line.startswith('ended left'))
        late = max(late, (when - began) * 1000)
        assert late < 100, f'let go over nothing: told after {late:.0f} ms'
        shelves.until('a window for it', 'first 2')
        shelves.stand(2, (380, 560))
        shelves.take(1)
        shelves.put(1, 'page 0')
        shelves.settle()

    # Let go the moment it came over a shelf. The program is stopped there, so nothing counts that it says once the frame
    # is drawn: a compositor that has no answer by then takes it for a no. One that is busy drawing itself is given the
    # time to read the answer.
    if not shelves.x11:
        shelves.take(1)
        spot = shelves.free('page 1')
        place.glide(*shelves.bare())
        shelves.settle(.2)
        place.move(*spot)
        shelves.until('over page 1 at once', 'over page 1')
        os.kill(shelves.client.process.pid, signal.SIGSTOP)
        time.sleep(.1)
        place.release()
        time.sleep(.1)
        os.kill(shelves.client.process.pid, signal.SIGCONT)
        shelves.until('let go at once', 'ended taken')
        shelves.settle()
        shelves.take(1)
        shelves.put(1, 'page 0')
        shelves.settle()

    # Over a shelf that would not have it: the same, and it is told that it left.
    shelves.tell('refuse 1 on')
    shelves.take(1)
    place.glide(*shelves.free('page 1'))
    time.sleep(.1)
    shelves.held(NOT)
    place.release()
    _, _, told = shelves.client.until('let go where it is not wanted', lambda line: line.startswith('ended left'))
    assert not [line for line in told if line.startswith('drop')], told
    shelves.until('a window for it', 'first 2')
    shelves.tell('refuse 1 off')
    shelves.stand(2, (380, 560))
    shelves.take(1)
    shelves.put(1, 'page 0')
    shelves.settle()

    # The window under it closes: it goes on.
    shelves.tell('open 3')
    shelves.until('window 3', 'first 3')
    shelves.stand(3, (380, 560))
    shelves.take(1)
    shelves.over('page 3')
    shelves.tell('drop 3')
    time.sleep(.3)
    shelves.put(1, 'side 1' if beside else 'page 1')

    # Another window opens and takes the keyboard: it goes on.
    shelves.take(1)
    shelves.tell('open 3')
    shelves.until('window 3', 'first 3')
    time.sleep(.2)
    place.glide(place.at[0] + 6, place.at[1] + 40)
    shelves.put(1, 'page 0')
    shelves.settle()
    shelves.stand(3, (380, 560))

    # The window it was taken from closes: it goes on. Where nothing is told of the pointer then until it is let go, only
    # that is said.
    shelves.take(1)
    shelves.put(1, 'page 3')
    shelves.take(1)
    shelves.over('page 1')
    shelves.tell('drop 3')
    time.sleep(.3)
    if shelves.blind:
        place.glide(*shelves.free('page 0'))
        told = shelves.let_go('taken')
        assert 'drop page 0' in told, told
    else:
        shelves.put(1, 'page 0')

    # The satellite it was taken from is gone from the frame: it goes on.
    if beside:
        shelves.take(2)
        shelves.over('page 1')
        shelves.tell('side 0 off')
        time.sleep(.3)
        shelves.put(2, 'side 1')
        shelves.tell('side 0 on')
        shelves.settle()

    # A program carries nothing while nobody holds it.
    shelves.tell('carry')
    shelves.until('nothing is pressed', 'ended cancelled')

    # With a second button down some systems refuse, and one says nothing of it. Whatever they do, it ends once, and the
    # tab is where it was or where it was put.
    x, y = shelves.tab(1)
    shelves.reach(x, y)
    place.press()
    place.press(places.RIGHT)
    time.sleep(.05)
    place.glide(x + 14, y + 6, 6)
    shelves.until('tab 1 is taken', 'begin 1')
    time.sleep(.3)
    place.release(places.RIGHT)
    place.release()
    time.sleep(.2)
    ended = [line for line in shelves.settle() if line.startswith('ended')]
    assert len(ended) == 1, f'with a second button: {ended}'
    if ended[0].startswith('ended left'):
        shelves.stand(2, (380, 560))
        shelves.take(1)
        shelves.put(1, 'page 0')

    # The pointer presses as before.
    shelves.take(2 if beside else 1)
    shelves.put(2 if beside else 1, 'side 0' if beside else 'page 1')
    return late


def strangers(shelves, foreign):
    """What another program learns of what is carried, and what it makes of the application by pretending."""
    place = shelves.place

    def corner(picture):
        return shelves.box(picture, FOREIGN, 40)

    def middle():
        left, top, right, bottom = shelves.seen('the other program', corner)
        return (left + right) // 2, (top + bottom) // 2

    # Moved clear of the application, whose second window makes room for it.
    shelves.tell('drop 1')
    foreign.until('the other program', lambda line: line == 'ready')
    left, top, *_ = shelves.seen('the other program', corner)
    shelves.reach(left + 150, top - STRIP // 2)
    place.press()
    time.sleep(.05)
    place.glide(620 + 150, 110 - STRIP // 2)
    place.release()
    time.sleep(.3)
    foreign.quiet()

    # It is told one type, with a number in it, and there is nothing to read.
    shelves.tell('give nothing')
    shelves.take(0)
    place.glide(*middle())
    _, line, _ = foreign.until('it is over the other program', lambda line: line.startswith('types '))
    names = line.split()[1:]
    assert len(names) == 1 and re.fullmatch(r'application/x-xen-carry;[0-9a-f]{32}', names[0]), names
    place.release()
    _, line, _ = foreign.until('it was let go there', lambda line: line.startswith('read '))
    assert line == f'read 0 {names[0]}', line
    shelves.client.until('let go over another program', lambda line: line.startswith('ended left'))
    number = int(shelves.client.until('a window for it', lambda line: line.startswith('first '))[1].split()[1])
    shelves.stand(number, (380, 560))

    # A second one has another name. Asked for that more often than a program may have files open, the application goes on.
    for way in 'greedy', f'begs {5 * BEGS}', 'deaf':
        foreign.tell(way)
    shelves.take(0)
    place.glide(*middle())
    _, line, _ = foreign.until('it is over the other program again', lambda line: line.startswith('types '))
    assert line.split()[1:] != names, 'a name was used twice'
    shelves.put(0, 'page 0')
    foreign.tell('plain')
    shelves.settle()

    # Whatever it drags over the application, under the last name or one like it, the application is told nothing.
    last = line.split()[1]
    for pretended in ([names[0]], [last], [last, 'text/uri-list'], ['application/x-xen-carry;' + '0' * 32],
                      ['application/x-xen-carry;' + 'f' * 4000]):
        foreign.quiet(.05)
        foreign.tell('offer ' + ' '.join(pretended))
        foreign.until('what it pretends', lambda line: line.startswith('pretends'))
        shelves.reach(*middle())
        place.press()
        foreign.until('its drag', lambda line: line == 'dragging')
        # Its own window answers it first, where the drag begins.
        place.glide(*shelves.free('side 0'))
        time.sleep(.2)
        foreign.quiet(.05)
        place.glide(*shelves.free('page 0'))
        time.sleep(.1)
        place.release()
        *_, heard = foreign.until('the end of its drag', lambda line: line.startswith('ended'))
        heard += foreign.quiet()
        # The windows did answer it, and the answer was no.
        answers = {line for line in heard if line.startswith('answered')}
        assert answers == {'answered nothing'}, f'{pretended[0][:60]}: {answers}'
        said = shelves.settle(.2)
        assert not said, f'told of {pretended[0][:60]}: {said}'
        asked = [line for line in heard if line.startswith('asked')]
        assert not asked, asked

    # And its own goes on as before.
    shelves.take(0)
    shelves.put(0, 'side 0')


class Other:
    """One of the other programs, at a place of its own."""

    def __init__(self, shelves, client, colour, goal):
        self.client, place = client, shelves.place
        client.until('another program', lambda line: line == 'ready')
        if shelves.x11:
            client.tell(f'stand {goal[0]} {goal[1]}')
        for _ in range(4):
            left, top, *_ = shelves.seen('another program', lambda picture: shelves.box(picture, colour, 40))
            top -= STRIP
            if abs(left - goal[0]) < 6 and abs(top - goal[1]) < 6:
                break
            # It is moved by the strip in it. An X server alone has put it where it is told; the one inside Weston puts it
            # anywhere, with a title over it to move it by.
            grip = {False: STRIP // 2, True: -14 if place.name == 'Weston' else None}[shelves.x11]
            if grip is not None:
                shelves.reach(left + 100, top + grip)
                place.press()
                time.sleep(.05)
                place.glide(goal[0] + 100, goal[1] + grip)
                place.release()
            time.sleep(.4)
        self.middle = left + 130, top + 120

    def ways(self, *ways):
        for way in ('plain', *ways):
            self.client.tell(way)
        self.client.quiet(.1)

    def heard(self, kind, pause=.2):
        """What it was given: the sizes by type, of the lines of one kind."""
        found = [line.split() for line in self.client.quiet(pause)]
        return {words[2]: int(words[1]) for words in found if words[0] == kind}

    def told(self, kind, count, timeout=5):
        """The same, once it was told of so many types."""
        found = {}
        while len(found) < count:
            _, line, _ = self.client.until(f'{kind} {count} types, and not only {found}',
                                           lambda line: line.startswith(f'{kind} '), timeout)
            found[line.split()[2]] = int(line.split()[1])
        return found


@contextmanager
def others(shelves, foreign):
    """Two of them, beside the application."""
    with shelves.place.client(foreign, '884400') as one:
        one = Other(shelves, one, 0x884400, (620, 110))
        # One touches the other: on the way between them the pointer is over nothing else.
        with shelves.place.client(foreign, '888800') as two:
            yield one, Other(shelves, two, 0x888800, (620, 304))


def given(shelves, foreign):
    """What other programs are given, when, and that nothing they do is waited for. Returns how long it took at most to
    end for the application, in milliseconds."""
    place, client, slowest = shelves.place, shelves.client, []
    names = ['text/uri-list', 'text/plain;charset=utf-8', 'UTF8_STRING', 'text/plain']
    whole = dict(zip(names, (len('file:///tmp/a%20b.txt\r\n'), 5, 5, 5)))
    # On Wayland there is one more, by which the application knows its own.
    own = 0 if shelves.x11 else 1
    process = Path(f'/proc/{client.process.pid}')

    def give(*what, early='off'):
        for line in ('nothing', *what):
            shelves.tell(f'give {line}')
        shelves.tell(f'early {early}')

    def over(other):
        place.glide(*other.middle)
        time.sleep(.15)

    def let_go(ends):
        began = time.monotonic()
        place.release()
        when, *_ = client.until(f'the end: {ends}', lambda line: line.startswith(f'ended {ends}'))
        slowest.append((when - began) * 1000)
        return client.quiet(.1)

    def count(what):
        return len(list((process / what).iterdir()))

    def gone():
        """What is under the pointer has done away with what was offered to it. Some compositors end the drag then, and
        some of those in the words for one that was let go over nothing."""
        said = [line for line in client.quiet(.3) if line.startswith('ended')]
        place.release()
        if said:
            assert said == ['ended cancelled'] or place.name == 'Weston' and said[0].startswith('ended left'), said
        else:
            _, line, _ = client.until('its end', lambda line: line.startswith('ended'))
            assert line.startswith('ended left'), line
        shelves.tidy()

    with others(shelves, foreign) as (one, two):
        shelves.settle()
        files = 'file /tmp/a b.txt', 'text words'

        # Whoever asks on the way is not answered before it is let go there. An X server says who it is. A compositor does
        # not, and there it is answered with nothing at once.
        give(*files)
        one.ways('greedy')
        shelves.take(0)
        over(one)
        _, line, _ = one.client.until('it is over the other program', lambda line: line.startswith('types '))
        assert line.split()[1:5] == names, line
        if shelves.x11:
            assert not one.heard('got'), 'it was answered before it was let go'
        shelves.over('page 0')
        assert set(one.told('got', 4 + own).values()) == {0}, 'it was given something it had asked for on the way'
        assert let_go('taken') is not None

        # Let go there it has all of it, and on X11 also what it asked for before. The tab stays where it was.
        shelves.take(0)
        over(one)
        said = let_go('given')
        assert not any(line.startswith(('tab', 'first')) for line in said), said
        lines = one.client.quiet(.3)
        for kind in 'got', 'read':
            found = dict(reversed(line.split()[1:3]) for line in lines if line.startswith(kind))
            found = {name: int(size) for name, size in found.items() if name in whole}
            given = whole if kind == 'read' or shelves.x11 else dict.fromkeys(whole, 0)
            assert found == given, f'{kind}: {found}'

        # Where the application says so, it need not wait, and has it whatever comes of that.
        give(*files, early='on')
        shelves.take(0)
        over(one)
        found = one.told('got', 4 + own)
        assert {name: found.get(name) for name in names} == whole, found
        shelves.put(0, 'page 0')

        # Past one and let go over the other: that has it. The one would have it, or says that it would not, and goes on
        # asking for what has left it.
        give(*files)
        two.ways()
        for ways in ('greedy',), ('greedy', 'refuses'), ('greedy', 'clings'):
            one.ways(*ways)
            shelves.take(0)
            over(one)
            over(two)
            time.sleep(.2)
            let_go('given')
            found = two.told('read', 4 + own)
            assert {name: found.get(name) for name in names} == whole, found
            lines = one.client.quiet(.3)
            early = {line for line in lines if line.startswith('got') and not line.startswith('got 0 ')}
            assert not early, f'the one it only passed was given {early}'
            stole = any(line.startswith('stole') for line in lines)
            # Mutter answers a program for what has left it, and nobody can tell that from the other asking.
            assert not stole or place.name == 'Mutter' and not shelves.x11, 'it went on asking, and was given it'

        # One that would not have it, or does not say, gets nothing.
        for ways in ('refuses',), ('mute',) if shelves.x11 else ('greedy', 'refuses'):
            one.ways(*ways)
            shelves.take(1)
            over(one)
            number = next(line.split()[1] for line in let_go('left') if line.startswith('first'))
            assert not one.heard('read'), ways
            shelves.tell(f'drop {number}')
            shelves.settle()
        one.ways()
        slowest.clear()

        if shelves.x11:

            # One says that it takes it only once it was answered, and one says nothing before. It is let go over them, so
            # they are answered, and have it. One that has read it and says no has said no.
            for way in 'careful', 'stands', 'greedy refuses':
                one.ways(*way.split())
                shelves.take(1)
                over(one)
                for step in range(40):
                    place.move(one.middle[0] + step % 2 * 6, one.middle[1] + step % 3 * 5)
                    time.sleep(.01)
                assert not one.heard('got'), f'{way}: it was answered before it was let go'
                if 'refuses' in way:
                    number = next(line.split()[1] for line in let_go('left') if line.startswith('first'))
                    shelves.tell(f'drop {number}')
                    shelves.settle()
                    continue
                let_go('given')
                found = one.told('read', 4)
                assert {name: found.get(name) for name in names} == whole, f'{way}: {found}'

        # Very much, for one that asks for more at once than a program may have open, and reads nothing: nobody waits for
        # it, and little is spent on it.
        give('much 10000000')
        threads, pipes = count('task'), count('fd')
        one.ways('greedy', f'begs {BEGS}', 'deaf')
        shelves.take(0)
        over(one)
        let_go('given')
        began = time.monotonic()
        shelves.tell('put 1 page 0')
        when, *_ = client.until('its answer meanwhile', lambda line: line == 'tab 1 page 0')
        assert when - began < .1, f'it answered after {(when - began) * 1000:.0f} ms'
        time.sleep(.2)
        assert count('task') <= threads + 8 and count('fd') <= pipes + 24, f'{count("task")} threads, {count("fd")} files'

        # The next thing is given as if nothing were, all of it, and the threads that wrote end with that.
        give('much 3000000')
        shelves.take(0)
        over(two)
        let_go('given')
        found = two.told('read', 3 + own)
        assert {found.get(name) for name in names[1:]} == {3000000}, found
        deadline = time.monotonic() + 3
        while count('task') > threads:
            assert time.monotonic() < deadline, f'{count("task")} threads, and {threads} before'
            time.sleep(.02)

        # One that never says that it is done, and one that is gone as it is let go, end nothing.
        give(*files)
        two.ways('keeps')
        for _ in range(2):
            shelves.take(0)
            over(two)
            let_go('given')
            assert two.told('read', 4 + own)['text/uri-list'] == whole['text/uri-list']
        shelves.take(0)
        over(two)
        two.client.process.kill()
        two.client.process.wait()
        gone()
    if not shelves.x11:
        # Nor does one that speaks an older version of the protocol and gives up what comes over it at once.
        with place.client(foreign, 'aa0000', 'old') as old:
            old = Other(shelves, old, 0xaa0000, (620, 110))
            shelves.take(0)
            over(old)
            gone()
    return max(slowest)


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,kwin')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    arguments.add_argument('--rounds', type=int, default=1)
    arguments.add_argument('--foreign', type=Path, help='the program built from bench/foreign')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    ways = 0
                    for _ in range(asked.rounds):
                        with place.client(example, backend, RUST_BACKTRACE='1') as client:
                            most = resource.prlimit(client.process.pid, resource.RLIMIT_NOFILE)[1]
                            resource.prlimit(client.process.pid, resource.RLIMIT_NOFILE, (FILES, most))
                            shelves = Shelves(place, client, out)
                            shelves.until('the first window', 'first 0', 20)
                            shelves.settle()
                            shelves.stand(0, (40, 110))
                            shelves.tell('open 1')
                            shelves.until('the second window', 'first 1')
                            shelves.stand(1, (620, 110))
                            ways += passes(shelves)
                            told = f', over nothing after {ends(shelves):.0f} ms'
                            if asked.foreign and not shelves.x11:
                                with place.client(asked.foreign.resolve()) as foreign:
                                    strangers(shelves, foreign)
                                told += '; another program reads nothing and is not believed'
                            if asked.foreign:
                                shelves.tidy()
                                took = given(shelves, asked.foreign.resolve())
                                told += f'; it is given what it is to have, in {took:.0f} ms at most'
                            assert client.process.poll() is None, 'it ended by itself'
                    print(f'{name} {backend}: ok; {ways} ways from shelf to shelf, and every end{told}', flush=True)
                except (AssertionError, RuntimeError, BrokenPipeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
