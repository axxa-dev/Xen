"""Two applications, one that lends a view and one that shows it, and somebody who wants in; see docs/development.md.

`lender` and `borrower` are the examples of `xen-lend`, each a process with a window of its own on a private compositor.
A pointer and a keyboard are injected there, what is on the screen is read from the composed picture, and both say on
their standard output what they were told. `mallory` (`bench/lend`) is a third program of the same person: it speaks the
handshake itself, has the files the other two keep their keys in, and tries what is not allowed. Parts, in this order:

- *agree*: the two are paired, the view is asked for, seen, used and taken back, by the pointer of a person;
- *places*: one loan is shown in the window, attached to it in a satellite, in a window of its own and in the first again;
- *refuse*: a no, and what comes of asking again;
- *force*: `mallory` without a key, with a stolen one, before an answer and after a no, with bytes said again;
- *wrong*: `mallory` is let in and says what no borrower says, too much of it, or nothing, or never stops to ask;
- *false*: `mallory` stands at the lender's door, and then lends as one that was paired;
- *ends*: either side is killed, or stops for a while; another user knocks;
- *times*: how soon the screen answers, at home and lent.
"""

import argparse
import os
import shutil
import signal
import statistics
import subprocess as sp
import sys
import time
from pathlib import Path

from PIL import ImageChops
from Xlib import display

import places
from carry import Shelves
from response import Eye

STRIP = 36
HOME, ROOM, NOTHING = 0x7a3e9d, 0x2a7a5a, 0x2b3a4a
# The strip above the view where it is attached to the borrower's window, and in a window of its own.
BESIDE, APART = 0x2a5a8a, 0x8a5a2a
TITLES = {HOME: 'Board', ROOM: 'Room', APART: 'Apart'}
CELLS = (0xd04040, 0x40a040, 0x4060d0, 0xd0a020)
SIZE = (420, 300)
# From the corner of the board.
CELL, FIELD, COUNT = (32, 32), (200, 32), (60, 85)
KEYS = {'a': 30, 'b': 48, 'c': 46, 'd': 32}
ESCAPE, SHIFT = 1, 42
CORNERS = {HOME: (60, 80), ROOM: (660, 80)}


def check(what, true, told=''):
    assert true, f'{what}: {told}'
    print(f'    {what}{": " if told else ""}{told}', flush=True)


class Two:
    """Both applications in a place, and the files they keep."""

    def __init__(self, place, out, programs, backend):
        self.place, self.out, self.programs, self.backend = place, out, programs, backend
        self.run = Path(place.env['XDG_RUNTIME_DIR'])
        self.kept = {name: self.run / f'{name}.kept' for name in ('lender', 'borrower')}
        self.open, self.clients = [], {}
        self.look = Shelves(place, None, out)
        # An X server inside a compositor begins anew when its last client leaves, and may lose the next one's window.
        self.stays = None
        if 'DISPLAY' in place.env and place.name != 'x11':
            for name in ('DISPLAY', 'XAUTHORITY'):
                os.environ[name] = place.env.get(name, '')
            self.stays = display.Display(place.env['DISPLAY'])

    def start(self, name, stand=True):
        args = [self.backend] if self.backend else []
        opened = self.place.client(self.programs[name], *args, '--keep', self.kept[name])
        self.clients[name] = opened.__enter__()
        self.open.append((name, opened))
        self.said(name, 'open')
        if stand:
            self.stand(HOME if name == 'lender' else ROOM)
        return self.clients[name]

    def end(self, name):
        for at, (one, opened) in enumerate(self.open):
            if one == name:
                self.open.pop(at)
                self.clients.pop(name)
                opened.__exit__(None, None, None)
                break
        # The next window of this colour is not to be taken for the last picture of this one.
        strip = HOME if name == 'lender' else ROOM
        self.look.seen(f'{name} gone', lambda picture: not Shelves.box(picture, strip, 20))

    def close(self):
        for name in list(self.clients):
            self.end(name)

    def tell(self, name, line):
        self.clients[name].tell(line)

    def said(self, name, words, timeout=8):
        """Reads until something that begins like this is said, and returns the rest of it."""
        when, line, _ = self.clients[name].until(f'{name}: {words}', lambda said: said.startswith(words), timeout)
        self.when = when
        return line[len(words):].strip()

    def quiet(self, name, pause=.3):
        return [line for line in self.clients[name].quiet(pause) if not line.startswith('renderer')]

    def mallory(self, *words, timeout=60):
        """Runs it to its end, and returns what it says by the first word of each line."""
        done = sp.run([str(self.programs['mallory']), str(self.run), *map(str, words)], env=self.place.env,
                      stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, text=True, timeout=timeout)
        with (self.out / 'mallory.log').open('a') as log:
            log.write(f'== {words}\n{done.stdout}')
        lines = done.stdout.splitlines()
        assert lines and lines[-1] == 'done', f'mallory {words}: {lines[-3:]}'
        return dict(line.partition(' ')[::2] for line in lines)

    def beside(self, *words):
        """Starts it, to be heard while the others go on."""
        log = self.out / f'mallory-{words[0]}-{time.monotonic():.0f}.log'
        return places.Client([self.programs['mallory'], self.run, *words], self.place.env, log)

    def stand(self, strip):
        """Puts a window where it covers no other, by its strip."""
        goal = CORNERS[strip]

        def corner(picture):
            return Shelves.box(picture, strip, 20)

        def there(picture):
            box = corner(picture)
            return box and all(abs(at - to) < 12 for at, to in zip(box, goal))
        self.look.seen(f'the window {strip:06x}', corner)
        deadline = time.monotonic() + 8
        while not there(self.look.picture()):
            assert time.monotonic() < deadline, f'the window {strip:06x} does not go to {goal}'
            if hasattr(self.place, 'stand'):
                self.place.stand(TITLES[strip], *goal)
            else:
                left, top, *_ = self.look.seen(f'the window {strip:06x}', corner)
                grip = left + 200, top + 30
                self.look.reach(*grip)
                self.place.press()
                time.sleep(.05)
                self.place.glide(grip[0] + goal[0] - left, grip[1] + goal[1] - top)
                time.sleep(.05)
                self.place.release()
            time.sleep(.3)
        left, top, *_ = self.look.seen(f'the window {strip:06x}', corner)
        CORNERS[strip] = left, top

    def take_keyboard(self, window):
        """Where nothing manages windows a press does not give one the keyboard."""
        if hasattr(self.place, 'stand'):
            self.place.stand(TITLES[window], *CORNERS[window])

    def point(self, window, at):
        """Where a point of the board is on the screen, in the window of this strip."""
        left, top = CORNERS[window]
        return left + at[0], top + STRIP + at[1]

    def click(self, x, y):
        self.look.reach(x, y)
        self.place.press()
        time.sleep(.03)
        self.place.release()

    def answer(self, x):
        """Presses a button of the question: only somebody at the lender's own window can."""
        left, top = CORNERS[HOME]
        self.click(left + x, top + SIZE[1] - 96 + 52 + 17)

    def type(self, letters):
        for letter in letters:
            self.place.key(KEYS[letter], True)
            self.place.key(KEYS[letter], False)
            time.sleep(.02)

    def boards(self, where=ROOM):
        """The board at home and as the borrower shows it, without the pointer."""
        self.place.move(30, 700)
        time.sleep(.25)
        picture = self.look.picture()
        boxes = []
        for window in (HOME, where):
            left, top = self.point(window, (0, 0))
            boxes.append(picture.crop((left, top, left + SIZE[0], top + SIZE[1] - STRIP)))
        return boxes

    def same(self, what, where=ROOM):
        home, lent = self.boards(where)
        apart = ImageChops.difference(home, lent)
        differ = apart.convert('L').point(lambda value: value and 1).histogram()[1]
        most = max(high for _, high in apart.getextrema())
        # A satellite is painted by the software rasterizer, whatever draws the window at home (D-0044).
        near = where == BESIDE and self.backend != 'software' and differ < 100 and most <= 2
        check(what, differ == 0 or near, f'{home.width}x{home.height}, {differ} pixels differ, by {most} at most')

    def blank(self, what):
        _, lent = self.boards()
        colours = lent.getcolors(1 << 20)
        want = tuple(NOTHING >> shift & 255 for shift in (16, 8, 0))
        check(what, [colour for _, colour in colours] == [want], f'{len(colours)} colour')

    def pair(self, yes=True):
        self.tell('lender', 'pair')
        self.tell('borrower', 'pair')
        there, here = self.said('lender', 'meets ').split(), self.said('borrower', 'meets ').split()
        check('both show the same digits', here[1] == there[1], here[1])
        check('each names the program of the other',
              [here[2], there[2]] == [str(self.programs[name]) for name in ('lender', 'borrower')])
        self.tell('lender', 'agree yes')
        self.tell('borrower', 'agree yes')
        self.said('lender', 'paired')
        self.said('borrower', 'paired')

    def ask(self, view='board'):
        self.tell('borrower', f'ask {view}')

    def lent(self, rights='act', lasts='once'):
        """Asked for and agreed to, by command."""
        self.ask()
        self.said('lender', 'asks board')
        self.tell('lender', f'lend {rights} {lasts}')
        self.said('borrower', 'seen')
        self.quiet('lender', .1)

    def asked(self):
        """How often the person at home was asked for something so far."""
        log = self.clients['lender'].log
        log.flush()
        return sum(' asks ' in line for line in Path(log.name).read_text().splitlines())

    def give(self):
        self.tell('borrower', 'give')
        self.said('lender', 'ended')
        self.quiet('borrower', .1)


def memory(process):
    """What it holds, in MiB."""
    for line in Path(f'/proc/{process.pid}/status').read_text().splitlines():
        if line.startswith('VmRSS'):
            return int(line.split()[1]) / 1024


def worked(process):
    """Seconds its first thread worked: the one that composes, and hears what a person does."""
    fields = Path(f'/proc/{process.pid}/task/{process.pid}/stat').read_text().rpartition(')')[2].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')


def presses(two):
    """Milliseconds until each of some presses at home is heard there, and the most memory the lender held then."""
    lender, took, top = two.clients['lender'], [], 0
    two.look.reach(*two.point(HOME, COUNT))
    for _ in range(40):
        now = time.monotonic()
        two.place.press()
        two.place.release()
        two.said('lender', 'pressed')
        took.append((two.when - now) * 1000)
        top = max(top, memory(lender.process))
        time.sleep(.1)
    return took, top


def agree(two):
    two.start('lender')
    two.start('borrower')
    two.ask()
    check('nobody that is not paired asks', two.said('borrower', 'ended') == 'NotPaired')
    two.pair()
    two.ask()
    check('the person is asked', two.said('lender', 'asks ') == 'board Room moved=false may=nothing')
    two.said('borrower', 'asks')
    two.blank('nothing is seen before the answer')
    two.answer(42)
    check('it is lent once somebody pressed for it', two.said('lender', 'lends ') == 'board paste')
    two.said('borrower', 'shows')
    check('and seen, milliseconds later', float(two.said('borrower', 'seen ')) < 100)
    two.same('the board looks the same in both windows')
    two.click(*two.point(ROOM, COUNT))
    check('a press there is one at home', two.said('lender', 'pressed ') == '1')
    two.same('and is seen in both')
    two.take_keyboard(ROOM)
    two.click(*two.point(ROOM, FIELD))
    time.sleep(.2)
    two.type('abc')
    two.said('lender', 'typed abc')
    two.same('what is typed there as well')
    two.place.key(SHIFT, True)
    two.place.key(ESCAPE, True)
    two.place.key(ESCAPE, False)
    two.place.key(SHIFT, False)
    time.sleep(.2)
    two.quiet('lender')
    two.type('d')
    check('the keyboard is given back with a stroke', not two.quiet('lender'))
    # What is covered is not seen, whichever way it is asked for.
    two.tell('lender', 'cover on')
    two.said('borrower', 'covered')
    two.blank('covered, it is not seen')
    two.tell('borrower', 'ask board')
    two.said('lender', 'ended')
    two.said('lender', 'asks board')
    two.tell('lender', 'lend act both')
    two.said('borrower', 'covered')
    two.blank('nor by giving it back and asking again')
    two.tell('borrower', 'ask board')
    two.said('borrower', 'covered')
    two.blank('nor with a right that lasts')
    two.tell('lender', 'cover off')
    two.said('borrower', 'shows')
    two.quiet('lender')
    two.same('the person at home shows it again')
    left, top = CORNERS[HOME]
    now = time.monotonic()
    two.click(left + SIZE[0] - 50, top + 18)
    check('it is taken back with a press', two.said('borrower', 'ended ') == 'Over(Withdrawn)')
    two.said('lender', 'ended')
    two.blank(f'and gone from the screen, all within {(time.monotonic() - now) * 1000:.0f} ms with the way there')


def everywhere(two):
    two.lent()
    asked = two.asked()
    two.same('in the window it looks as at home')
    for place, strip in ('beside', BESIDE), ('apart', APART), ('inside', ROOM):
        two.tell('borrower', f'place {place}')
        if two.said('borrower', f'place {place.title()} ') == 'false':
            print(f'    {place}: this system has no such place', flush=True)
            continue
        if strip == APART:
            CORNERS[APART] = 60, 480
            two.stand(APART)
        else:
            CORNERS[strip] = two.look.seen(place, lambda picture: Shelves.box(picture, strip, 20))[:2]
        two.same(f'{place}: it looks as at home', strip)
        two.click(*two.point(strip, COUNT))
        two.said('lender', 'pressed ')
        if strip != BESIDE:
            two.take_keyboard(strip)
        two.click(*two.point(strip, FIELD))
        time.sleep(.2)
        two.type('ab')
        two.said('lender', 'typed ')
        typed = [line for line in two.quiet('lender') if line.startswith('typed ')]
        check(f'{place}: it is pressed and typed in', typed and typed[-1].endswith('ab'), typed[-1] if typed else '')
        two.same(f'{place}: and what was done is seen in both', strip)
    check('it was one loan all the way, and nobody was asked again', two.asked() == asked)
    two.give()


def refuse(two):
    two.ask()
    two.said('lender', 'asks board')
    two.answer(341)
    check('a no is a no', two.said('borrower', 'ended ') == 'Refused')
    two.quiet('lender')
    for _ in range(3):
        two.ask()
        check('asked again it is one at once', two.said('borrower', 'ended ') == 'Refused')
    check('and nobody is bothered', not two.quiet('lender'))
    two.blank('nothing was seen')
    # The question can be asked again after a while.
    time.sleep(5)
    two.lent('see')
    two.same('after a while it can be a yes, to see it')
    two.quiet('lender')
    two.click(*two.point(ROOM, COUNT))
    two.click(*two.point(ROOM, FIELD))
    two.type('abcd')
    # A field may say again what it says, when an input method comes or goes with the keyboard.
    did = [line for line in two.quiet('lender') if line not in ('typed abc', 'typed')]
    check('who may see it cannot use it', not did, str(did or ''))
    two.give()


def force(two):
    lender, key = two.clients['lender'], two.run / 'stolen'
    shutil.copy(two.kept['borrower'], key)
    told = two.mallory('stranger', 'dev.xen.board', key)
    check('nobody without a key is told anything', len(told) == 4 and all('Some' in told[name] for name in
                                                                          ('guessed', 'unknown', 'pairing')), str(told))
    check('nor one that says something else', two.mallory('garbage', 'dev.xen.board')['garbage'] == '13 told=0')
    told = two.mallory('version', 'dev.xen.board')['version']
    check('one that speaks another version is told this one', told == r'told=xen-lend\x01 more=0 gone=true', told)
    told = two.mallory('force', key)
    heard = {name: said for name, said in told.items() if name != 'done'}
    # After four questions in a row it is refused without one.
    bad = [name for name, said in heard.items()
           if 'PICTURE' in said or 'granted' in said or not ('end-Broken' in said or 'refused' in said)]
    check('one with a stolen key that does not wait for an answer gets none', not bad and len(heard) == 9, str(bad))
    asked = [line for line in two.quiet('lender') if line.startswith('asks')]
    # One that is over before the application heard of it is not asked at all.
    check('whatever was asked said that another program asks',
          all('moved=true may=nothing' in line for line in asked), f'{len(asked)} questions')
    two.quiet('lender')
    time.sleep(5)
    # A person says no to it, and it goes on.
    attack = two.beside('insist', key, 'shell')
    attack.until('asked', lambda line: line == 'asked')
    two.said('lender', 'asks shell Room moved=true')
    two.tell('lender', 'refuse')
    _, after, _ = attack.until('what a no does', lambda line: line.startswith('after-no'), 10)
    check('after a no nothing it says is heard', 'PICTURE' not in after and 'granted' not in after, after[:120])
    _, last, _ = attack.until('insisting', lambda line: line.startswith('insisted'), 20)
    check('however often it knocks', last.endswith('other=[]'), last)
    attack.close()
    check('and the person is not asked again', not [line for line in two.quiet('lender') if line.startswith('asks')])
    # Let in once, it says every byte again.
    time.sleep(5)
    attack = two.beside('replay', key)
    attack.until('asked', lambda line: line == 'asked')
    two.said('lender', 'asks board Room moved=true')
    two.tell('lender', 'lend act once')
    two.said('lender', 'ended')
    two.quiet('lender', .1)
    heard = attack.hear(lambda line: line.startswith('replayed'), 70)
    attack.close()
    check('bytes said again open nothing', heard and heard[1].startswith('replayed 20'), heard and heard[1])
    check('and nobody hears of them', not two.quiet('lender'))
    # Whoever knows the digits before they are seen could come again until they fit.
    two.tell('lender', 'pair')
    attack = two.beside('digits', 'dev.xen.board')
    _, line, _ = attack.until('the digits', lambda line: line.startswith('tried'), 20)
    check('whoever wants to be paired does not learn the digits first', ' early=0 ' in line, line)
    two.said('lender', 'meets Room')
    check('it would take the place of a friend, and the person is told', two.said('lender', 'replaces ') == 'Room')
    attack.until('its number', lambda line: line == 'showed true')
    attack.close()
    two.said('lender', 'unpaired')
    check('it is seen once, and that was all', not two.quiet('lender'))
    check('the lender is as it was', lender.process.poll() is None)
    two.lent()
    two.give()


def wrong(two):
    lender, key = two.clients['lender'], two.run / 'stolen'
    shutil.copy(two.kept['borrower'], key)
    before = memory(lender.process)
    attack = two.beside('malformed', key)
    two.said('lender', 'asks board Room moved=true')
    two.tell('lender', 'lend act both')
    _, line, before_it = attack.until('malformed', lambda line: line.startswith(('malformed', 'failed')), 280)
    attack.close()
    odd = [said for said in before_it if said.startswith('went-on')]
    check('a message that is none ends the loan', line.startswith('malformed') and not odd, f'{line} {odd}')
    two.quiet('lender', .5)
    check('and nothing else', lender.process.poll() is None, f'{before:.0f} MiB before, {memory(lender.process):.0f} after')
    # As much as it can say, while the person goes on at home.
    attack = two.beside('flood', key, 8)
    two.said('lender', 'asks board Room moved=true')
    two.tell('lender', 'lend act once')
    attack.until('flooding', lambda line: line == 'flooding')
    time.sleep(1)
    took, top = presses(two)
    _, line, _ = attack.until('flooded', lambda line: line.startswith('flooded'), 20)
    attack.close()
    check('a flood does not keep the person at home from pressing', max(took) < 100,
          f'{line}; a press is heard in {statistics.median(took):.1f} ms, at most {max(took):.1f}; {top:.0f} MiB')
    two.said('lender', 'ended', 20)
    two.quiet('lender', .5)
    # One that may only see, and has picture after picture made with every letter drawn anew.
    attack = two.beside('restless', key, 8)
    two.said('lender', 'asks board Room moved=true')
    two.tell('lender', 'lend see once')
    attack.until('restless', lambda line: line == 'restless')
    time.sleep(1)
    since, before = time.monotonic(), worked(lender.process)
    took, _ = presses(two)
    share = (worked(lender.process) - before) / (time.monotonic() - since)
    _, line, _ = attack.until('what it was shown', lambda line: line.startswith(('shown', 'failed')), 20)
    attack.close()
    check('pictures without a pause leave the person at home half of the time', share < .65 and max(took) < 100,
          f'{line}; {share:.0%} of a thread; a press is heard in {statistics.median(took):.1f} ms, at most {max(took):.1f}')
    two.said('lender', 'ended', 20)
    two.quiet('lender', .5)
    # One that asks for pictures and reads none, and then for one of a size nobody has.
    full = memory(lender.process)
    attack = two.beside('glutton', key, 4)
    two.said('lender', 'asks board Room moved=true')
    two.tell('lender', 'lend see once')
    attack.until('asking', lambda line: line == 'asking')
    top = 0
    for _ in range(30):
        time.sleep(.1)
        top = max(top, memory(lender.process))
    _, line, _ = attack.until('what it asked for', lambda line: line.startswith('asked-for'), 20)
    check('pictures nobody reads are not kept', top < full + 24, f'{line}; {full:.0f} MiB before, at most {top:.0f}')
    _, line, _ = attack.until('a size nobody has', lambda line: line.startswith('huge'), 20)
    attack.close()
    check('a size nobody has is composed as large as there may be', line == 'huge share=1.00', line)
    two.said('lender', 'ended')
    two.quiet('lender', .5)
    # Those that say nothing.
    attack = two.beside('silent', 'dev.xen.board', 40)
    attack.until('silent', lambda line: line.startswith('silent'))
    now = time.monotonic()
    two.ask()
    heard = two.said('lender', 'asks board', 8)
    check('one that says nothing keeps nobody out', heard is not None, f'{(time.monotonic() - now) * 1000:.0f} ms')
    _, line, _ = attack.until('let go', lambda line: line.startswith('let-go'), 20)
    attack.close()
    check('and is not kept long', 'still=0' in line, line)
    two.tell('lender', 'refuse')
    two.said('borrower', 'ended')
    two.quiet('lender')
    # It was a no, and is one for a while.
    time.sleep(5)


def false(two):
    """Somebody at the lender's door, or a lender that means no good."""
    two.lent('act', 'once')
    two.give()
    two.end('lender')
    lender = two.run / 'stolen-lender'
    shutil.copy(two.kept['lender'], lender)
    door = 'dev.xen.board'
    attack = two.beside('lend', lender, door, 'granted', 1)
    attack.until('lends', lambda line: line.startswith('lends'))
    two.ask()
    ended = two.said('borrower', 'ended ')
    check('another program with the key of the lender is not spoken to',
          ended == f'Moved(Some("{two.programs["mallory"]}"))', ended)
    _, line, _ = attack.until('what it heard', lambda line: line in ('nobody spoke', 'lent'), 10)
    check('and heard nothing', line == 'nobody spoke')
    attack.close()
    # Now the person has paired the borrower with it, and it means no good.
    two.end('borrower')
    kept = two.kept['borrower'].read_text().splitlines()
    path = str(two.programs['mallory']).encode().hex()
    kept = [' '.join([*line.split(' ')[:4], path]) if line.startswith('friend ') else line for line in kept]
    two.kept['borrower'].write_text('\n'.join(kept) + '\n')
    borrower = two.start('borrower')
    before = memory(borrower.process)
    # The window that is used may copy: it is pressed first.
    left, top = CORNERS[ROOM]
    two.click(left + 300, top + 18)
    time.sleep(.2)
    two.tell('borrower', 'copy mine')
    copies = two.said('borrower', 'copied ') == 'true'
    print('    the borrower itself copies' if copies else '    there is no clipboard in this place', flush=True)
    for does, why in (('picture-first', 'Broken'), ('pictures-unasked', 'Broken'), ('wrong-sum', 'Broken'),
                      ('liar', 'Broken'), ('endless', 'Broken')):
        attack = two.beside('lend', lender, door, does, 3)
        attack.until('lends', lambda line: line.startswith('lends'))
        two.ask()
        ended = two.said('borrower', 'ended ', 20)
        check(f'a lender that says {does}', ended == f'Over({why})', ended)
        attack.close()
    # Pictures that are shown, and then one that is right but for one thing.
    for does, shown, why in (('the-same-number', 2, 'Broken'), ('letters-of-others', 1, 'Broken'),
                             ('larger-than-its-place', 1, 'TooMuch')):
        attack = two.beside('lend', lender, door, does, 3)
        attack.until('lends', lambda line: line.startswith('lends'))
        two.ask()
        ended = two.said('borrower', 'ended ', 20)
        _, _, before_it = attack.until('its last picture', lambda line: line == 'lent', 10)
        check(f'a lender that sends {does}', ended == f'Over({why})' and before_it[-1:] == [f'shown {shown}'],
              f'{ended} after {before_it[-1:]}')
        attack.close()
    for does in ('copies', 'titles'):
        attack = two.beside('lend', lender, door, does, 2)
        attack.until('lends', lambda line: line.startswith('lends'))
        two.ask()
        two.said('borrower', 'shows')
        attack.until('lent', lambda line: line == 'lent', 30)
        time.sleep(.5)
        now = time.monotonic()
        two.tell('borrower', 'clipboard')
        clip = two.said('borrower', 'clipboard ')
        check(f'one that sends {does} reaches no clipboard, and the borrower goes on', clip == ('Some("mine")' if copies else 'None'),
              f'{clip}, {(time.monotonic() - now) * 1000:.0f} ms')
        two.said('borrower', 'ended', 10)
        attack.close()
    after = memory(borrower.process)
    check('it holds no more than before', after < before + 64, f'{before:.0f} MiB before, {after:.0f} after')
    two.end('borrower')
    for name in two.kept:
        two.kept[name].unlink()
    two.start('lender')
    two.start('borrower')
    two.pair()


def ends(two):
    two.lent('act', 'once')
    lender = two.clients['lender']
    two.take_keyboard(ROOM)
    two.click(*two.point(ROOM, FIELD))
    time.sleep(.2)
    two.quiet('borrower')
    lender.process.send_signal(signal.SIGSTOP)
    now = time.monotonic()
    two.type('a')
    two.said('borrower', 'late')
    check('a lender that hangs is late', .4 < two.when - now < .8, f'after {two.when - now:.2f} s')
    now = time.monotonic()
    two.tell('borrower', 'clipboard')
    two.said('borrower', 'clipboard')
    check('and the borrower goes on', two.when - now < .1, f'answers in {(two.when - now) * 1000:.0f} ms')
    lender.process.send_signal(signal.SIGCONT)
    two.said('lender', 'typed')
    two.said('borrower', 'shows')
    two.same('nothing that was done meanwhile is lost')
    now = time.monotonic()
    lender.process.kill()
    ended = two.said('borrower', 'ended ')
    check('one that is killed is gone', ended == 'Over(Quit)', f'after {(two.when - now) * 1000:.1f} ms')
    two.blank('and so is its view')
    try:
        two.end('lender')
    except RuntimeError:
        pass
    two.ask()
    check('nobody answers at a door it left behind', two.said('borrower', 'ended ') == 'NotThere')
    two.start('lender')
    two.lent('act', 'once')
    borrower = two.clients['borrower']
    now = time.monotonic()
    borrower.process.kill()
    ended = two.said('lender', 'ended ')
    check('a borrower that is killed gives the view back', ended == 'Quit', f'after {(two.when - now) * 1000:.1f} ms')
    try:
        two.end('borrower')
    except RuntimeError:
        pass
    # A user that is not this one, made by the kernel of those this one may stand for.
    door = two.run / 'xen-lend' / 'dev.xen.board.door'
    if shutil.which('podman'):
        other = ('podman', 'unshare', 'setpriv', '--reuid', '1000', '--regid', '1000', '--clear-groups', '--no-new-privs')
        env = dict(os.environ)
        shut = sp.run([*other, str(two.programs['mallory']), str(two.run), 'garbage', 'dev.xen.board'], env=env,
                      stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, text=True, timeout=60).stdout
        check('another user does not find the door', 'failed' in shut, shut.splitlines()[-1])
        # Even if somebody opened every way there.
        modes = [(path, path.stat().st_mode & 0o777) for path in (two.run, door.parent, door)]
        for path, _ in modes:
            path.chmod(0o777)
        try:
            heard = {what: sp.run([*other, str(two.programs['mallory']), str(two.run), what, 'dev.xen.board'], env=env,
                                  stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, text=True, timeout=60).stdout
                     for what in ('garbage', 'version')}
        finally:
            for path, mode in modes:
                path.chmod(mode)
        check('and is told nothing at one that stands open',
              'garbage 13 told=0' in heard['garbage'] and 'failed' in heard['version'], str(heard))
    else:
        print('    no podman here: another user was not tried')
    two.start('borrower')
    two.lent()
    two.give()


def times(two, count=40):
    """Milliseconds from what was done to the first picture of the screen that shows it."""
    if not hasattr(two.place.hand, 'x'):
        print('    not here: nobody can read this screen as fast as that', flush=True)
        return
    eye, took = Eye(two.place), {name: [] for name in ('key at home', 'key lent', 'key lent, at home', 'open',
                                                       'open, prepared', 'cover')}
    cell = {window: two.point(window, CELL) for window in (HOME, ROOM)}

    def colour(window):
        return CELLS.index(eye.pixel(*cell[window]))
    two.lent('act', 'both')
    for window, names in ((HOME, ('key at home',)), (ROOM, ('key lent', 'key lent, at home'))):
        two.take_keyboard(window)
        two.click(*two.point(window, FIELD))
        time.sleep(.3)
        for _ in range(count):
            time.sleep(.03 + (time.monotonic() * 1000 % 17) / 1000)
            want = CELLS[(colour(HOME) + 1) % len(CELLS)]
            now = time.monotonic()
            two.place.key(KEYS['a'], True)
            took[names[0]].append(eye.wait(names[0], *cell[window], want, now))
            if len(names) > 1:
                took[names[1]].append(eye.wait(names[1], *cell[HOME], want, now))
            two.place.key(KEYS['a'], False)
    two.quiet('lender')
    two.quiet('borrower')
    for _ in range(count // 2):
        two.tell('borrower', 'give')
        two.said('lender', 'ended')
        eye.wait('empty', *cell[ROOM], NOTHING, time.monotonic())
        time.sleep(.05)
        now = time.monotonic()
        two.ask()
        want = eye.pixel(*cell[HOME])
        took['open'].append(eye.wait('open', *cell[ROOM], want, now))
        two.said('borrower', 'seen')
        time.sleep(.05)
        now = time.monotonic()
        two.tell('lender', 'cover on')
        took['cover'].append(eye.wait('covered', *cell[ROOM], NOTHING, now))
        two.said('borrower', 'covered')
        two.tell('lender', 'cover off')
        two.said('borrower', 'shows')
        two.tell('borrower', 'give')
        two.said('lender', 'ended')
        eye.wait('empty', *cell[ROOM], NOTHING, time.monotonic())
        two.tell('borrower', 'prepare board')
        two.said('borrower', 'shows')
        time.sleep(.05)
        now = time.monotonic()
        two.tell('borrower', 'show')
        took['open, prepared'].append(eye.wait('open', *cell[ROOM], want, now))
        two.said('borrower', 'seen')
        time.sleep(.05)
    two.tell('borrower', 'give')
    for name, all_of in took.items():
        ordered = sorted(all_of)
        print(f'    {name:18} median {statistics.median(ordered):5.1f}, 95 % {ordered[int(len(ordered) * .95)]:5.1f}, '
              f'most {ordered[-1]:5.1f} ms of {len(ordered)}', flush=True)
    return took


PARTS = {'agree': agree, 'places': everywhere, 'refuse': refuse, 'force': force, 'wrong': wrong, 'false': false, 'ends': ends, 'times': times}


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('examples', type=Path, help='the directory with `lender` and `borrower`')
    arguments.add_argument('mallory', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston')
    arguments.add_argument('--backends', default='software,gl,vulkan')
    arguments.add_argument('--parts', default=','.join(PARTS))
    asked = arguments.parse_args()
    programs = {name: (asked.examples / name).resolve() for name in ('lender', 'borrower')}
    programs['mallory'] = asked.mallory.resolve()
    failed = 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / f'{name}-{backend}'
            shutil.rmtree(out, ignore_errors=True)
            out.mkdir(parents=True)
            CORNERS.update({HOME: (60, 80), ROOM: (660, 80)})
            print(f'{name} {backend}', flush=True)
            try:
                with places.open(name, out) as place:
                    two = Two(place, out, programs, backend)
                    try:
                        for part in asked.parts.split(','):
                            print(f'  {part}', flush=True)
                            if part != 'agree' and not two.clients:
                                two.start('lender')
                                two.start('borrower')
                                two.pair()
                            PARTS[part](two)
                    finally:
                        two.close()
            except (AssertionError, RuntimeError, sp.SubprocessError) as error:
                failed += 1
                print(f'  FAILED {error}', flush=True)
    sys.exit(bool(failed))


if __name__ == '__main__':
    main()
