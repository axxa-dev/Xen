"""Copy, cut and paste files, text and pictures between programs, on private compositors (D-0063, D-0072); see
docs/development.md.

The two programs of the engine are the example `clipboard`. The others are wl-copy and wl-paste or xclip, and with
--managers the file managers people have, in a container.
"""

import argparse
import os
import select
import signal
import subprocess as sp
import sys
import threading
import time
from contextlib import contextmanager
from pathlib import Path

from PIL import Image

import places

ACT, LIST, CUT = 'x-special/gnome-copied-files', 'text/uri-list', 'application/x-kde-cutselection'
TEXT, PNG = 'UTF8_STRING', 'image/png'
# How long a paste may take that waits for a program which does not answer: a second, and what starting one takes.
PATIENCE = 1.6
CONTROL, A, C, V, X, LETTER = 29, 30, 46, 47, 45, 37


class Peer:
    """The example, told what to do line by line."""

    def __init__(self, client, hand):
        self.client, self.hand, self.typed_in = client, hand, False

    def front(self, presses=True):
        """Waits until its window has the keyboard for good, and presses a key in it: that is a person's leave to copy."""
        end = time.monotonic() + 8
        while True:
            for line in self.client.quiet():
                if line.startswith('focused'):
                    self.typed_in = line == 'focused true'
            if self.typed_in:
                break
            assert time.monotonic() < end, 'it has not the keyboard'
        if presses:
            self.press(self.hand)

    def press(self, hand):
        for down in True, False:
            hand.key(LETTER, down)
        self.client.until('the key', lambda line: line == 'pressed')

    def ask(self, *words):
        """What it answers, and how long that took."""
        if self.hand:
            self.front()
        self.client.tell('\t'.join(map(str, words)))
        begun = time.monotonic()
        while True:
            _, line, _ = self.client.until(' '.join(map(str, words))[:60], lambda line: line != 'pressed')
            if not line.startswith('focused'):
                return line, time.monotonic() - begun
            self.typed_in = line == 'focused true'

    def says(self, answer, *words):
        said, _ = self.ask(*words)
        assert said == answer, f'{words}: {said[:200]!r} and not {answer[:200]!r}'

    def has(self, act, paths):
        self.says('\t'.join([act, *map(str, paths)]), 'files')


@contextmanager
def peer(place, program, *args, front=True, **env):
    """One that is in front for whatever it is told, unless it is to be behind."""
    with place.client(program, *args, **env) as client:
        client.until('the program', lambda line: line == 'ready')
        # On a server with nothing beside it nobody gives a window the keyboard, and nobody needs it to copy.
        yield Peer(client, place if front and wayland(place, env) else None)


def wayland(place, env=()):
    return 'WAYLAND_DISPLAY' in place.env or 'WAYLAND_DISPLAY' in env


def native(place, *, takes=None, types=False, env=None, of='clipboard'):
    """What another program finds on the clipboard, in one form, or which forms there are. None if there is nothing."""
    env = env or place.env
    if 'WAYLAND_DISPLAY' in env:
        args = ['wl-paste', '-l'] if types else ['wl-paste', '-n', '-t', takes]
    else:
        args = ['xclip', '-selection', of, '-o', '-target', 'TARGETS' if types else takes]
    done = sp.run(args, env=env, capture_output=True, timeout=8)
    return done.stdout if done.returncode == 0 else None


@contextmanager
def copied(place, form, data, env=None, of='clipboard'):
    """Another program that has something on the clipboard."""
    env = env or place.env
    args = (['wl-copy', '-f', '-t', form] if 'WAYLAND_DISPLAY' in env else
            ['xclip', '-quiet', '-selection', of, '-i', '-target', form])
    for last in False, False, True:
        with sp.Popen(args, env=env, stdin=sp.PIPE, stderr=sp.DEVNULL) as owner:
            try:
                owner.stdin.write(data)
                owner.stdin.close()
                # Where only the keyboard gives the right to copy, both tools open a window for it. One that comes too
                # early takes it away from the other, which then ends.
                time.sleep(.4)
                try:
                    places.wait_for('the other program to copy', lambda: native(place, takes=form, env=env, of=of) == data, owner)
                except RuntimeError:
                    if last or owner.poll() != 0:
                        raise
                    continue
                yield owner
                return
            finally:
                owner.kill()


def files_of(folder, *names):
    folder.mkdir(exist_ok=True)
    paths = [folder / name for name in names]
    for path in paths:
        path.write_text(path.name)
    return paths


def exchange(place, program):
    """Both ways between two programs of the engine, and between it and others."""
    home = Path(place.env['HOME'])
    # What a name may hold that means something in a list of them, and a link, which stays one.
    paths = files_of(home / 'from', 'one #1 100%.txt', 'twø & três')
    link = home / 'from' / 'a link'
    link.symlink_to('/usr/bin/true')
    paths.append(link)
    uris = [path.as_uri() for path in paths]
    names = '\n'.join(map(str, paths)).encode()
    for act in 'copy', 'cut':
        forms = {ACT: '\n'.join([act, *uris]).encode(), LIST: ''.join(uri + '\r\n' for uri in uris).encode(),
                 CUT: b'1' if act == 'cut' else b'0', 'text/plain;charset=utf-8': names, 'UTF8_STRING': names}
        with peer(place, program) as first:
            first.says('can cut true', 'can cut')
            first.says('written true', act, *paths)
            # Into itself at once, before the desktop has said anything of it, and again: a look is no paste.
            for _ in range(2):
                first.says('any true', 'any')
                first.has(act, paths)
            first.says('text ' + '\t'.join(map(str, paths)), 'text')
            for form, data in forms.items():
                given = native(place, takes=form)
                assert given == data, (form, given, data)
            with peer(place, program) as second:
                second.says('any true', 'any')
                second.has(act, paths)
                second.says('written true', 'write', 'words')
                second.says('any false', 'any')
                second.says('no files', 'files')
                second.says('text words', 'text')
                assert native(place, takes=TEXT) == b'words', native(place, types=True)
        with copied(place, ACT, forms[ACT]), peer(place, program) as target:
            target.has(act, paths)
        print(f'{place.name}: {act}, itself, one another, and others both ways', flush=True)
    with copied(place, LIST, forms[LIST]), peer(place, program) as target:
        target.says('any true', 'any')
        target.has('copy', paths)
    with copied(place, TEXT, 'wörds'.encode()), peer(place, program) as target:
        target.says('text wörds', 'text')
        target.says('any false', 'any')
        target.says('no files', 'files')
    if not wayland(place):
        # The one form an old program of X11 has.
        with copied(place, 'STRING', 'wörds'.encode('latin-1')), peer(place, program) as target:
            target.says('text wörds', 'text')


def moved(place, program):
    """What was cut is moved once, and then it is on nobody's clipboard."""
    home = Path(place.env['HOME'])
    paths, into = files_of(home / 'cut here', 'a', 'b'), home / 'into'
    into.mkdir()
    with peer(place, program) as first:
        first.says('written true', 'cut', *paths)
        with peer(place, program) as second:
            second.says('moved 2', 'paste', into)
            assert sorted(path.name for path in into.iterdir()) == ['a', 'b'] and not any(map(Path.exists, paths))
            second.says('no files', 'files')
            second.says('no text', 'text')
        assert not (native(place, types=True) or b'').replace(b'TARGETS', b'').strip(), native(place, types=True)
        # A copy stays, and so does a cut of which something could not be moved.
        there = [into / 'a', into / 'b']
        first.says('written true', 'copy', *there)
        first.says('copied 2', 'paste', home / 'cut here')
        first.has('copy', there)
        first.says('written true', 'cut', there[0], home / 'gone')
        first.says('moved 1', 'paste', home / 'cut here')
        first.has('cut', [there[0], home / 'gone'])
    print(f'{place.name}: moved once, then nothing is there', flush=True)


def long(place, program):
    """More than a pipe or one answer holds."""
    paths = [Path(f'/home/somebody/pictures/2026/a day at the sea {at:05}.jpg') for at in range(20_000)]
    data = '\n'.join(['cut', *(path.as_uri() for path in paths)]).encode()
    with copied(place, ACT, data), peer(place, program) as target:
        target.has('cut', paths)
    with peer(place, program) as first:
        first.says('written true', 'cut', *paths)
        with peer(place, program) as second:
            second.has('cut', paths)
        assert native(place, takes=ACT) == data
        first.says('written true', 'repeat', 'A line of a text. ', 500_000)
        with peer(place, program) as second:
            second.says('length 9000000', 'length')
    print(f'{place.name}: 20,000 files and a text of 9 MB', flush=True)


def pictured(place, program):
    """A picture goes as the file it is, and is something else than words and files."""
    home = Path(place.env['HOME'])
    had = home / 'had.png'

    def picture(name, width, height):
        # Nothing about it repeats, so the file is as long as its pixels: more than a pipe or one answer holds.
        Image.frombytes('RGBA', (width, height), os.urandom(width * height * 4)).save(home / name)
        return home / name, (home / name).read_bytes()

    given, data = picture('given.png', 1200, 700)
    saved = f'saved {len(data)}'
    with copied(place, PNG, data) as owner, peer(place, program) as target:
        target.says('pictured true', 'pictured')
        target.says('any false', 'any')
        target.says(saved, 'save', had)
        assert had.read_bytes() == data
        target.says('no text', 'text')
        # One that has to make it first may take longer than one that has words.
        owner.send_signal(signal.SIGSTOP)
        threading.Timer(2, owner.send_signal, [signal.SIGCONT]).start()
        said, took = target.ask('thread', 'save', had)
        assert said == saved and 1.5 < took < 3.5, (said, took)
    # A program that ended in the middle of giving it.
    with copied(place, PNG, data[:-20]), peer(place, program) as target:
        target.says('pictured true', 'pictured')
        target.says('no picture', 'save', had)
    with peer(place, program) as first:
        first.says('written true', 'write', 'words')
        first.says('written true', 'picture', given)
        assert native(place, takes=PNG) == data
        assert native(place, takes='text/plain') is None
        with peer(place, program) as second:
            second.says(saved, 'save', had)
            second.says('no text', 'text')
            second.says('written true', 'write', 'words')
        first.says('pictured false', 'pictured')
        # An X server takes no more than 16 MB at once.
        large, data = picture('large.png', 2400, 2000)
        first.says('written true', 'picture', large)
        with peer(place, program) as second:
            second.says(f'saved {len(data)}', 'save', had)
            assert had.read_bytes() == data == native(place, takes=PNG)
        if not wayland(place):
            slowly(place, first, data)
    print(f'{place.name}: pictures of up to {len(data) >> 20} MB both ways, waited for {took:.1f} s', flush=True)


def slowly(place, first, data):
    """Somebody takes it part by part, and has it whole although something else is copied meanwhile. Another who asked for it
    is gone in the middle."""
    from Xlib import X, display

    def hear(server, what):
        while True:
            if what(one := server.next_event()):
                return

    def ask():
        server = display.Display(place.env['DISPLAY'])
        own = server.screen().root.create_window(-1, -1, 1, 1, 0, X.CopyFromParent, event_mask=X.PropertyChangeMask)
        here = server.intern_atom('HERE')
        own.convert_selection(server.intern_atom('CLIPBOARD'), server.intern_atom(PNG), here, X.CurrentTime)
        hear(server, lambda one: one.type == X.SelectionNotify)
        there = own.get_full_property(here, X.AnyPropertyType)
        assert there.property_type == server.intern_atom('INCR') and there.value[0] == len(data)

        def part():
            own.delete_property(here)
            hear(server, lambda one: one.type == X.PropertyNotify and one.atom == here and one.state == X.PropertyNewValue)
            return bytes(own.get_full_property(here, X.AnyPropertyType).value)
        return server, part

    (server, part), (gone, half) = ask(), ask()
    parts = [part()]
    assert half() == parts[0]
    gone.close()
    first.says('written true', 'write', 'words')
    first.says('text words', 'text')
    while parts[-1]:
        parts.append(part())
    server.close()
    assert b''.join(parts) == data, f'{sum(map(len, parts))} bytes of {len(data)}'


def deaf(place, program):
    """A program that does not answer holds nobody up, and is asked again once it does."""
    data = b'cut\nfile:///tmp/a'
    for form, given, ask, none in ((ACT, data, 'files', 'no files'), (TEXT, b'words', 'text', 'no text')):
        with copied(place, form, given) as owner, peer(place, program) as target:
            here, _ = target.ask(ask)
            assert here != none, f'{here} of a program that answers'
            owner.send_signal(signal.SIGSTOP)
            try:
                said, took = target.ask(ask)
            finally:
                owner.send_signal(signal.SIGCONT)
            assert said == none and took < PATIENCE, (said, took)
            target.says(here, ask)
        print(f'{place.name}: {ask} of a program that stands still, given up after {took:.2f} s', flush=True)


def threads(place, program):
    with peer(place, program) as first:
        first.says('written true', 'thread', 'cut', '/tmp/a')
        first.has('cut', ['/tmp/a'])
        with peer(place, program) as second:
            second.says('cut\t/tmp/a', 'thread', 'files')
            second.says('text /tmp/a', 'thread', 'text')
            second.says('written true', 'thread', 'write', 'words')
            assert native(place, takes=TEXT) == b'words'
    print(f'{place.name}: from any thread', flush=True)


def animated(place, program):
    """What moves in a window goes on moving while the program copies: what the compositor said in the meantime is heard."""
    if not wayland(place):
        return
    with peer(place, program) as first:
        first.says('moves', 'move', 20)
        for _ in range(20):
            first.press(place)
            # Long enough for a frame that is not asked for any more to be missed.
            time.sleep(.25)
        said, _ = first.ask('rest')
        longest = int(said.split()[1])
        assert longest < 200, f'{longest} ms without a frame'
    print(f'{place.name}: a window goes on moving while its program copies: at most {longest} ms from frame to frame', flush=True)


def pressed_once(place, program):
    """Two things copied after one press, and one after none. A compositor may refuse them. Then that is what is said,
    and what was there is there for everybody."""
    def same(one, before, text):
        said, _ = one.ask('write', text)
        there = {'written true': text, 'written false': before}[said]
        one.says(f'text {there}', 'text')
        others = native(place, takes=TEXT)
        assert others == there.encode(), f'{said}, and others have {others}'
        return there

    with peer(place, program) as first:
        first.says('written true', 'write', 'one')
        first.hand = None
        there = same(first, 'one', 'two')
        with peer(place, program) as second:
            if second.hand:
                second.front(presses=False)
                second.hand = None
            last = same(second, there, 'three')
    print(f'{place.name}: of two things copied after one press others have {there!r}, after none in another window {last!r}', flush=True)


def overtaken(place, program):
    """Another window takes the keyboard while a program is busy, which copies something before it has heard of that."""
    if not wayland(place):
        return
    with peer(place, program) as first:
        first.says('written true', 'write', 'before')
        first.front()
        # Both lines are there at once, so that it does not listen in between.
        first.client.tell('wait\t1500\nwrite\tlate')
        with peer(place, program) as second:
            second.front()
            said = first.client.until('the copy', lambda line: line.startswith('written'))[1]
            time.sleep(.3)
            now = native(place, takes=TEXT)
            assert (said == 'written true') == (now == b'late'), (said, now)
    print(f'{place.name}: copied while the keyboard was on its way to another window: it says {said!r}, and others have {now}', flush=True)


def cost(place, program, rounds):
    """How long the thread that asks stands still."""
    def told(what, one, *words):
        if one.hand:
            one.front()
        took, hand, one.hand = [], one.hand, None
        for _ in range(rounds):
            if hand:
                one.press(hand)
            said, _ = one.ask('time', *words)
            assert not said.endswith(('false', 'no files')), said
            took.append(int(said.split()[0]))
        one.hand = hand
        took.sort()
        print(f'{place.name}: {what}: median {took[rounds // 2]} µs, p95 {took[rounds * 95 // 100]} µs, '
              f'longest {took[-1]} µs of {rounds}', flush=True)

    with peer(place, program) as first:
        told('copying a text', first, 'write', 'words')
        told('cutting two files', first, 'cut', '/tmp/a', '/tmp/b')
    with copied(place, ACT, b'cut\nfile:///tmp/a'), peer(place, program) as target:
        told('reading the files of another program', target, 'files')


def selected(place, program):
    """Text that is only selected is another thing than what was copied (D-0047)."""
    if 'DISPLAY' not in place.env:
        return
    env = {key: value for key, value in place.env.items() if key != 'WAYLAND_DISPLAY'}
    with peer(place, program) as first, peer(place, program) as second:
        first.says('written true', 'write', 'copied')
        first.says('written true', 'select', 'selected')
        for one in first, second:
            one.says('text selected', 'selected')
            one.says('text copied', 'text')
        assert native(place, takes=TEXT, env=env, of='primary') == b'selected'
        with copied(place, TEXT, 'wörds'.encode(), env, 'primary'):
            first.says('text wörds', 'selected')
            first.says('text copied', 'text')
        first.says('no text', 'selected')
    print(f'{place.name}: what is selected, beside what was copied', flush=True)


@contextmanager
def keeper(place, answers=True):
    """A program that keeps what was copied when the one that copied it ends (the clipboard manager of freedesktop.org), and
    asks for every form of it in one question, as MATE's does. Or it has only the name, and answers nobody."""
    from Xlib import X, Xatom, display
    from Xlib.protocol import event

    server = display.Display(place.env['DISPLAY'])
    own = server.screen().root.create_window(-1, -1, 1, 1, 0, X.CopyFromParent)
    name = server.intern_atom
    clipboard, manager, targets = name('CLIPBOARD'), name('CLIPBOARD_MANAGER'), name('TARGETS')
    save, multiple, pairs = name('SAVE_TARGETS'), name('MULTIPLE'), name('ATOM_PAIR')
    kept, asked, over = {}, [], threading.Event()

    def hear(kind):
        while not over.is_set():
            while server.pending_events():
                one = server.next_event()
                if one.type in kind:
                    return one
            select.select([server], [], [], .02)
        return None

    def get(what, into):
        own.convert_selection(clipboard, what, into, X.CurrentTime)
        said = hear([X.SelectionNotify])
        assert said and said.property == into, f'{server.get_atom_name(what)} is not given'

    def work():
        while one := hear([X.SelectionRequest]):
            form = None
            if one.selection == manager and one.target == save:
                asked.append(one.requestor)
                if not answers:
                    continue
                get(targets, targets)
                there = [atom for atom in own.get_full_property(targets, X.AnyPropertyType).value
                         if atom not in (targets, multiple)]
                # One more that nobody has: it is to be marked, and the others are given all the same.
                wanted = [*there, name('nobody/has-this')]
                own.change_property(multiple, pairs, 32, [atom for form in wanted for atom in (form, form)])
                get(multiple, multiple)
                marked = own.get_full_property(multiple, X.AnyPropertyType).value
                assert [bool(atom) for atom in marked[::2]] == [True] * len(there) + [False], marked
                for atom in there:
                    value = own.get_full_property(atom, X.AnyPropertyType)
                    kept[atom] = bytes(value.value) if value and value.format == 8 else b''
                own.set_selection_owner(clipboard, X.CurrentTime)
                form = Xatom.STRING, 8, b''
            elif one.target == targets:
                form = Xatom.ATOM, 32, [targets, *kept]
            elif one.target in kept:
                form = one.target, 8, kept[one.target]
            if form:
                one.requestor.change_property(one.property, *form)
            one.requestor.send_event(event.SelectionNotify(
                time=one.time, requestor=one.requestor, selection=one.selection, target=one.target,
                property=one.property if form else X.NONE))
            server.flush()

    own.set_selection_owner(manager, X.CurrentTime)
    server.sync()
    worker = threading.Thread(target=work)
    worker.start()
    try:
        yield asked
    finally:
        over.set()
        worker.join()
        server.close()


@contextmanager
def listener(place, of, after=0.):
    """A program that is told whenever something else has a selection, and then asks for it, as GNOME and Plasma do to keep
    it: what it had, and how often it asked."""
    from Xlib import X, display

    server = display.Display(place.env['DISPLAY'])
    assert server.has_extension('XFIXES'), 'no XFIXES'
    server.xfixes_query_version()
    own = server.screen().root.create_window(-1, -1, 1, 1, 0, X.CopyFromParent)
    selection, text = server.intern_atom(of), server.intern_atom(TEXT)
    server.xfixes_select_selection_input(own, selection, 1)
    server.sync()
    had, asked, over = [], [], threading.Event()

    def work():
        while not over.is_set():
            while server.pending_events():
                one = server.next_event()
                if one.type == X.SelectionNotify:
                    value = one.property and own.get_full_property(one.property, X.AnyPropertyType)
                    had.append(bytes(value.value) if value else None)
                elif one.type == server.extension_event.SetSelectionOwnerNotify[0] and one.owner:
                    time.sleep(after)
                    # Each question has a property of its own, so that no answer takes the place of another.
                    name = server.intern_atom(f'ANSWER_{len(asked) % 64}')
                    own.convert_selection(selection, text, name, X.CurrentTime)
                    asked.append(name)
                    server.flush()
            select.select([server], [], [], .02)

    worker = threading.Thread(target=work)
    worker.start()
    try:
        yield had, asked
    finally:
        over.set()
        worker.join()
        server.close()


def followed(place, program):
    """Who asks is answered, also when the next selection is there already, as while a person makes one."""
    if wayland(place):
        return
    with peer(place, program) as first, listener(place, 'PRIMARY') as (had, asked):
        for at in range(300):
            first.client.tell(f'select\tpart {at}')
        for _ in range(300):
            first.client.until('a selection', lambda line: line == 'written true')
        places.wait_for('every answer', lambda: len(had) == len(asked) and had and had[-1] == b'part 299')
    lost = sum(one is None for one in had)
    print(f'{place.name}: of 300 selections in a row {len(asked)} were asked for, each was answered, '
          f'{lost} with nothing', flush=True)


def kept(place, program):
    """What was copied outlives the program where somebody keeps it, and nobody is waited for for long."""
    if wayland(place):
        return

    def run(*words):
        begun = time.monotonic()
        said = sp.run([program, *words], env=place.env, capture_output=True, text=True, timeout=8).stdout
        assert said == 'written true\n', said
        return time.monotonic() - begun

    alone = run('write', 'lost')
    assert native(place, takes=TEXT) is None
    # Those that have not the name are heard of by nobody. They are given the time to ask.
    for after in 0., .01, .04:
        with listener(place, 'CLIPBOARD', after) as (had, _):
            run('write', 'heard')
            places.wait_for('the answer', lambda: had)
        assert had == [b'heard'], (after, had)
    with keeper(place) as asked:
        with_one = run('write', 'wörds')
        assert native(place, takes=TEXT) == 'wörds'.encode()
        run('cut', '/tmp/a', '/tmp/b')
        assert native(place, takes=ACT) == b'cut\nfile:///tmp/a\nfile:///tmp/b'
        with peer(place, program) as reader:
            reader.has('cut', ['/tmp/a', '/tmp/b'])
        assert len(asked) == 2
        # It is asked for nothing that somebody else copied since, or that is only selected.
        with peer(place, program) as first:
            first.says('written true', 'write', 'mine')
            with copied(place, TEXT, b'theirs'):
                first.says('text theirs', 'text')
                first.says('written true', 'select', 'selected')
                first.client.close()
                assert native(place, takes=TEXT) == b'theirs'
        assert len(asked) == 2
        for words in ['write'], ['thread', 'write']:
            with peer(place, program) as first:
                first.says('written true', *words, 'from a window')
            assert native(place, takes=TEXT) == b'from a window'
        assert len(asked) == 4
    with keeper(place, answers=False):
        deaf = run('write', 'lost')
    assert deaf < alone + .5, (alone, deaf)
    print(f'{place.name}: kept once the program has ended: that takes {alone * 1000:.0f} ms with nobody there, '
          f'{with_one * 1000:.0f} with a keeper, {deaf * 1000:.0f} with one that does not answer', flush=True)


def ended(place, program):
    """What a desktop keeps of a program that has ended. It is told, not asked for: it differs."""
    for words in ('cut', '/tmp/a', '/tmp/b'), ('write', 'words'):
        with peer(place, program) as first:
            first.says('written true', *words)
            time.sleep(.3)
        time.sleep(.5)
        types = (native(place, types=True) or b'nothing').decode().split()
        print(f'{place.name}: once a program that did {words[0]!r} has ended there is {types}', flush=True)


def behind(place, program, server):
    """Who may copy and paste while another program has the keyboard: with an X server beside the compositor, text."""
    both = dict(place.env, WAYLAND_DISPLAY=server) if server else place.env
    more = {'WAYLAND_DISPLAY': server} if server else {}
    with peer(place, program, **more) as first:
        # With the keyboard it goes by the seat, whatever else there is: nobody else gives files as cut.
        first.says('written true', 'cut', '/tmp/a')
        assert native(place, takes=ACT, env=both) == b'cut\nfile:///tmp/a'
        first.says('written true', 'write', 'mine')
        with peer(place, program, **more) as second:
            second.front()
            first.hand = None
            # What it copied itself it knows, and nobody else has to be waited for.
            said, took = first.ask('text')
            assert said == 'text mine' and took < .5, (said, took)
            second.says('written true', 'write', 'theirs')
            time.sleep(.3)
            first.says('text theirs' if server else 'no text', 'text')
            first.says(f'written {str(bool(server)).lower()}', 'write', 'from behind')
            time.sleep(.3)
            now = b'from behind' if server else b'theirs'
            assert native(place, takes=TEXT, env=both) == now, native(place, takes=TEXT, env=both)
            first.says('written false', 'copy', '/tmp/a')
            first.says('no files', 'files')
            assert native(place, takes=TEXT, env=both) == now
    with peer(place, program, **more) as window, peer(place, program, 'hidden', front=False, **more) as hidden:
        window.says('written true', 'write', 'words')
        time.sleep(.3)
        hidden.says('text words' if server else 'no text', 'text')
        hidden.says(f'written {str(bool(server)).lower()}', 'write', 'without a window')
        time.sleep(.3)
        assert native(place, takes=TEXT, env=both) == (b'without a window' if server else b'words')
    print(f'{place.name}: behind another program and without a window, '
          f'{"text goes through the X server" if server else "nothing is taken"}', flush=True)


def held(place, program):
    """A program that has the X server for itself, as some do for a moment, holds nobody up for longer than another."""
    if wayland(place):
        return
    from Xlib import display

    server = display.Display(place.env['DISPLAY'])
    with copied(place, TEXT, b'there'):
        server.grab_server()
        server.sync()
        try:
            for said, words in (('no text', ['text']), ('no text', ['selected']), ('any false', ['any']),
                                ('written false', ['write', 'late']), ('written false', ['select', 'late'])):
                begun = time.monotonic()
                answer = sp.run([program, *words], env=place.env, capture_output=True, text=True, timeout=8).stdout
                took = time.monotonic() - begun
                assert answer == f'{said}\n' and took < PATIENCE, (words, answer, took)
        finally:
            server.ungrab_server()
            server.sync()
            server.close()
        # What came too late has not taken the place of what was there.
        time.sleep(.3)
        assert native(place, takes=TEXT) == b'there'
    print(f'{place.name}: a server that another program holds is given up after {took:.2f} s', flush=True)


def shortcut(place, key):
    for code, down in (CONTROL, True), (key, True), (key, False), (CONTROL, False):
        place.key(code, down)
        time.sleep(.03)


def manager(place, program, name, act):
    """Files go into a file manager people have and come out of it, by its own keys."""
    from desk import Screen, largest
    from places import desk

    screen = Screen(place, place.logs)
    source, = files_of(Path(place.env['XDG_RUNTIME_DIR']) / 'given', 'a file #1.txt')
    # The container sees the directory of the place under another name, and it is the one that opens the files.
    with peer(place, program) as first:
        first.says('written true', act, f'{desk.INSIDE}/given/{source.name}')
        # It stands behind from here on, and hears whether what it gave is still what is there.
        first.hand = None
        empty = screen.rests(.5)
        with desk.program(place, name, place.logs) as other:
            screen.until(f'the window of {name}', lambda picture: largest(empty, picture))
            left, top, right, bottom = largest(empty, screen.rests(1.5))
            if hasattr(place, 'stand'):
                place.stand(next(title for title, _ in place.hand.windows() if title != 'Clipboard'), left, top)
            place.move((left + right) // 2, (top + bottom) // 2 + 60)
            place.press()
            place.release()
            time.sleep(.3)
            shortcut(place, V)
            target = other.into / source.name
            places.wait_for('the file', lambda: target.exists() and target.read_text() == source.name, other.process)
            assert source.exists() == (act == 'copy'), 'what was cut is still there'
            screen.rests(.5)
            left_there = first.ask('files')[0]
            shortcut(place, A)
            screen.rests(.3)
            shortcut(place, C if act == 'copy' else X)
            # A window that opens takes the keyboard, and with it the right to copy.
            screen.rests(.5)
            with peer(place, program) as second:
                second.has(act, [f'{desk.INSIDE}/{other.home.name}/into/{source.name}'])
    print(f'{place.name}: {name}, {act} both ways; after its paste the clipboard says {left_there.split()[0]!r}', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('program', type=Path, help='the example clipboard')
    parser.add_argument('out', type=Path, help='where the logs go')
    parser.add_argument('--places', default='weston,mutter,kwin,x11,mutter-x11')
    parser.add_argument('--managers', help='files go into and out of these alone: nautilus,dolphin,thunar')
    parser.add_argument('--cost', type=int, help='only measure, so many times each, with a release build')
    asked = parser.parse_args()
    program, wrong = asked.program.resolve(), 0
    for name in asked.places.split(','):
        if asked.managers:
            parts = [(f'{name}-{app}-{act}', lambda place, app=app, act=act: manager(place, program, app, act))
                     for app in asked.managers.split(',') for act in ('copy', 'cut')]
        elif asked.cost:
            parts = [(f'{name}-cost', lambda place: cost(place, program, asked.cost))]
        elif name.endswith('-x11'):
            # Clients of both, as on a desktop. The compositor's socket goes by its name.
            parts = [(name, lambda place: behind(place, program, name.partition('-')[0]))]
        else:
            every = [exchange, moved, long, pictured, deaf, threads, animated, pressed_once, overtaken, selected, followed, held, kept, ended]
            if name != 'x11':
                every.append(lambda place, program: behind(place, program, None))
            parts = [(f'{name}-{at}', lambda place, part=part: part(place, program)) for at, part in enumerate(every)]
        for called, part in parts:
            logs = asked.out.resolve() / called
            logs.mkdir(parents=True, exist_ok=True)
            try:
                with places.open(name, logs) as place:
                    part(place)
            except (AssertionError, RuntimeError, sp.TimeoutExpired) as error:
                wrong += 1
                print(f'{called}: NOT AS EXPECTED: {str(error)[:600]}; see {logs}', flush=True)
    return 1 if wrong else 0


if __name__ == '__main__':
    os.environ.setdefault('PYTHONDONTWRITEBYTECODE', '1')
    sys.exit(main())
