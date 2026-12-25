"""Drag files and text to programs people have, on private compositors; see docs/development.md.

What is dragged comes from the `carry` example (D-0055), which gives whoever asks early nothing until it is let go
(`held`), or answers at once (`early`). With `--foreign` it comes from the program in `bench/foreign` instead, which says
who asked for what and when, and can answer with nothing too (`empty`). Whether the drop was worth anything is looked at
in the program itself: the file it copied, or what a page in it was given.
"""

import argparse
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

import places
from places import desk

STRIP = 32
FILES, TEXT = ('text/uri-list',), ('text/plain;charset=utf-8', 'text/plain', 'UTF8_STRING', 'STRING', 'TEXT')
WORDS = 'dragged out of here, ășț'
# What each is dragged: a folder is given files, an editor text, a page both.
TAKES = {'nautilus': ('files',), 'dolphin': ('files',), 'thunar': ('files',), 'gnome-text-editor': ('text',),
         'kwrite': ('text',), 'mousepad': ('text',), 'firefox': ('files', 'text'), 'chromium': ('files', 'text')}
# Those that take it also where nobody is answered before it is let go. The others look at it before, and on X11 the file
# managers are content to have it then: there it is known who asked.
HELD = ('gnome-text-editor', 'kwrite', 'mousepad')
HELD_X11 = (*HELD, 'nautilus', 'dolphin', 'thunar')


class Screen:
    """Pictures of the screen of a place."""

    def __init__(self, place, out):
        self.place, self.out, self.count = place, out, 0

    def picture(self, name=None):
        path = self.out / f'{name or format(self.count, "03")}.png'
        self.count += 1
        self.place.eye(path)
        with Image.open(path) as image:
            return image.convert('RGB')

    @staticmethod
    def box(picture, value):
        want = tuple(value >> shift & 255 for shift in (16, 8, 0))
        apart = ImageChops.difference(picture, Image.new('RGB', picture.size, want)).convert('L')
        return apart.point(lambda value: 255 if value == 0 else 0).getbbox()

    def until(self, what, look, timeout=60):
        deadline = time.monotonic() + timeout
        while True:
            found = look(self.picture('last'))
            if found:
                return found
            assert time.monotonic() < deadline, f'{what}: not on the screen; see {self.out}/last.png'
            time.sleep(.2)

    def rests(self, pause=1., timeout=60):
        """Waits until nothing on the screen changes for a while, and returns the picture."""
        deadline, last, since = time.monotonic() + timeout, self.picture('last'), time.monotonic()
        while time.monotonic() - since < pause and time.monotonic() < deadline:
            time.sleep(.2)
            now = self.picture('last')
            if ImageChops.difference(now, last).getbbox():
                last, since = now, time.monotonic()
        return last


class Example:
    """The engine's own example: a tab of its first window is dragged."""
    title, colour, grip = 'Window 0', 0x203040, 0xf0b030
    ready, begun = 'first 0', 'begin 0'
    # Files come from it with their names as a text, as from a file manager.
    answers = ('held', 'early')

    @staticmethod
    def ends(line):
        return line.startswith('ended')

    @staticmethod
    def fill(source, kind, answer, shared):
        source.tell('give nothing')
        if kind == 'files':
            source.tell(f'give file {desk.INSIDE}/a file.txt')
            source.tell(f'give text {desk.INSIDE}/a file.txt')
        else:
            source.tell(f'give text {WORDS}')
        source.tell(f'early {"on" if answer == "early" else "off"}')

    @staticmethod
    def came(place, ended, came, answer, name):
        taken = came == 'taken'
        if name == 'dolphin' and answer == 'early' and place in ('weston', 'mutter'):
            # It asks the person what to do with it, in a menu that these do not show.
            return ended == 'ended given'
        held = HELD_X11 if 'x11' in place else HELD
        return taken == (answer == 'early' or name in held) and (not taken or ended == 'ended given')


class Foreign:
    """The program in `bench/foreign`."""
    title, colour, grip = 'Foreign', 0x008888, 0x008888
    ready, begun = 'ready', 'dragging'
    answers = ('early', 'held', 'empty')

    @staticmethod
    def ends(line):
        return line in ('ended cancelled', 'ended finished')

    @staticmethod
    def fill(source, kind, answer, shared):
        (shared / 'list').write_text(f'file://{desk.INSIDE}/a%20file.txt\r\n')
        (shared / 'words').write_text(WORDS)
        for name in (*FILES, *TEXT):
            source.tell(f'gives {name} {shared / ("list" if name in FILES else "words")}')
        source.tell('offer ' + ' '.join(FILES if kind == 'files' else TEXT))
        source.tell('copies')
        source.tell(answer)

    @staticmethod
    def came(place, ended, came, answer, name):
        return True


class Covered(Exception):
    """The program opened over what is to be dragged into it."""


# Where the source stands, out of the way of what opens next. A compositor puts that where it likes.
CORNERS = (1000, 758), (10, 40), (10, 758), (1000, 40)


def largest(before, after):
    """Where a window came up between two pictures."""
    return ImageChops.difference(before, after).convert('L').point(lambda value: 255 if value > 24 else 0).getbbox()


def glide(place, x, y, steps=24, pause=.012):
    place.glide(x, y, steps, pause)


def reach(place, x, y):
    """Comes there and moves on a little before it presses: an X server inside Weston loses the press otherwise."""
    place.move(max(x - 12, 0), max(y - 6, 0))
    time.sleep(.05)
    glide(place, x, y, 4)
    time.sleep(.1)


def drag(place, screen, source, kind, goal):
    """Drags from the source's window to `goal`, waits there as a hand does, and lets go. Returns what was said of it
    until it was over, and whether anything was asked before it was let go."""
    left, top, right, bottom = screen.until('the source', lambda picture: Screen.box(picture, kind.grip))
    reach(place, (left + right) // 2, (top + bottom) // 2)
    source.quiet(.1)
    place.press()
    if kind is Example:
        # A tab is carried once it was moved a little, and not only pressed.
        glide(place, (left + right) // 2 + 14, (top + bottom) // 2 + 10, 6)
    source.until('its drag', lambda line: line == kind.begun)
    glide(place, *goal)
    for step in range(12):
        time.sleep(.08)
        place.move(goal[0] + step % 2 * 3, goal[1] + step % 3 * 2)
    held = source.quiet(.2)
    screen.picture('held')
    began = time.monotonic()
    place.release()
    heard = source.hear(kind.ends, 8)
    after = [*heard[2], heard[1]] if heard else [*source.missed, 'no end in 8 s']
    return held, after, time.monotonic() - began


def shows(name, kind, program, screen, before, content, goal):
    """What came of it in the program."""
    if name in ('firefox', 'chromium'):
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            drops = [value for what, value in program.said() if what == 'drop']
            if drops:
                given = drops[-1]
                right = given['files'] == [['a file.txt', content]] if kind == 'files' else given['text'] == WORDS
                empty = not given['files'] and not given['text']
                return 'taken' if right else 'an empty drop' if empty else f'WRONG: {given}'
            time.sleep(.1)
        return 'nothing'
    if kind == 'files':
        if name == 'dolphin':
            # It asks the person: the first thing in its menu is to copy.
            time.sleep(.8)
            screen.picture('menu')
            screen.place.move(goal[0] + 60, goal[1] + 14)
            time.sleep(.2)
            screen.place.press()
            time.sleep(.05)
            screen.place.release()
        there, deadline = program.into / 'a file.txt', time.monotonic() + 4
        while time.monotonic() < deadline:
            if there.exists() and there.read_text() == content:
                return 'taken'
            time.sleep(.1)
        return 'nothing'
    changed = largest(before, screen.rests(.6, 6))
    return 'taken' if changed else 'nothing'


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('binary', type=Path, help='the `carry` example, or the program built from bench/foreign')
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--foreign', action='store_true')
    arguments.add_argument('--backend', default='software')
    arguments.add_argument('--place', default='mutter')
    arguments.add_argument('--programs', default=','.join(TAKES))
    arguments.add_argument('--answers')
    asked = arguments.parse_args()
    asked.kind = Foreign if asked.foreign else Example
    wrong = 0
    for name in asked.programs.split(','):
        for kind in TAKES[name]:
            for answer in asked.answers.split(',') if asked.answers else asked.kind.answers:
                out = asked.out.resolve() / f'{asked.place}-{name}-{kind}-{answer}'
                out.mkdir(parents=True, exist_ok=True)
                fine, said = False, 'it opened over the source wherever that was'
                for corner in CORNERS:
                    try:
                        with places.open(asked.place, out) as place:
                            fine, said = run(place, out, asked, name, kind, answer, corner)
                    except Covered:
                        continue
                    except (AssertionError, RuntimeError) as error:
                        fine, said = False, f'{error}; see {out}'
                    break
                wrong += not fine
                print(f'{asked.place} {name} {kind} {answer}: {"" if fine else "NOT AS EXPECTED: "}{said}', flush=True)
    return 1 if wrong else 0


def run(place, out, asked, name, kind, answer, corner):
    screen, content, source_kind = Screen(place, out), 'what is in the file\n', asked.kind
    shared = Path(place.env['XDG_RUNTIME_DIR'])
    # The program sees the directory under another name.
    (shared / 'a file.txt').write_text(content)
    place.move(1200, 900)
    backend = () if asked.foreign else (asked.backend,)
    with place.client(asked.binary.resolve(), *backend) as source:
        source.until('the source', lambda line: line == source_kind.ready)
        left, top, *_ = screen.until('the source', lambda picture: Screen.box(picture, source_kind.colour))
        if hasattr(place, 'stand'):
            place.stand(source_kind.title, *corner)
        else:
            reach(place, left + 100, top - STRIP // 2)
            place.press()
            time.sleep(.05)
            glide(place, corner[0] + 100, corner[1] + STRIP // 2)
            place.release()
        source_kind.fill(source, kind, answer, shared)
        empty = screen.rests(.5)
        with desk.program(place, name, out) as program:
            screen.until(f'the window of {name}', lambda picture: largest(empty, picture))
            settled = screen.rests(1.5)
            if not Screen.box(settled, source_kind.grip):
                raise Covered
            left, top, right, bottom = largest(empty, settled)
            goal = (left + right) // 2, (top + bottom) // 2 + 40
            settled.save(out / 'open.png')
            # An empty document changes when text is dropped in; a caret that blinks does not change much of it.
            held, after, took = drag(place, screen, source, source_kind, goal)
            came = shows(name, kind, program, screen, settled, content, goal)
            screen.picture('after')
            said = f'{came}; {after[-1]} in {took * 1000:.0f} ms'
            if asked.foreign:
                early = sorted({line.split()[1] for line in held if line.startswith('asked')})
                late = sorted({line.split()[1] for line in after if line.startswith('asked')})
                answers = [line for line in held if line.startswith(('answered', 'chosen'))][-2:]
                said += f'; asked before {early}, after {late}; {answers}'
            return source_kind.came(asked.place, after[-1], came, answer, name), said


if __name__ == '__main__':
    sys.exit(main())
