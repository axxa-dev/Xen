"""Drive the `fields` example with input methods on private desktops; see docs/development.md.

Where there is a compositor that lets a program be the input method (`labwc`, `niri`), `method` of `bench/foreign` is one:
it composes in each field, and says what it was told of it. On a bare X server that is a private IBus with an engine for
Chinese, and keys are typed; under GNOME Shell (`shell`) it is the one the shell starts. Either way what is composed in a
field stays there, and a password is typed as it is: into a field for one, and into a row that takes it as a terminal
does, for as long as that is asked for one.
"""

import argparse
import subprocess as sp
import sys
import time
from contextlib import contextmanager
from pathlib import Path

import places
from places import portal
from windows import Windows

GROUND = 0x11161c
TEXT, PASSWORD, TERMINAL, ASKS = range(4)
ROWS = 'text', 'password', 'terminal'
# What `zwp_text_input_v3` calls hidden text that is not to be stored, and a password; and a field that is neither.
SECRET, FREE = 'field 192 8', 'field 0 0'
ENGINE = 'libpinyin'
# The numbers the kernel gives these keys.
KEYS = {'n': 49, 'i': 23, 'h': 35, 'a': 30, 'o': 24, ' ': 57}


class Fields(Windows):
    def press(self, row):
        self.reach(self.left + 40, self.top + 25 + 40 * row)
        self.place.press()
        time.sleep(.03)
        self.place.release()
        self.settle(.2)

    def find(self):
        if hasattr(self.place, 'stand'):
            places.wait_for('the window', lambda: any(name == 'Fields' for name, _ in self.place.hand.windows()))
            self.place.stand('Fields', 40, 40)
        found = places.wait_for('the window to be seen', lambda: self.bounds(self.picture('fields'), GROUND))
        self.left, self.top, *_ = found

    def has(self, row, text, composed=''):
        """Waits until a row says that it has this text, and that so much of it is still being composed."""
        line = f'{ROWS[row]}\t{text}\t{composed}'
        self.until(repr(line), lambda said: said == line)

    def type(self, keys):
        for key in keys:
            self.place.tap(KEYS[key], .02)
            time.sleep(.02)

    def types(self, row, keys, before=''):
        """Types into a row that takes every key as it is: nothing of it is ever composed."""
        self.settle(.05)
        self.type(keys)
        self.has(row, before + keys)
        said = [line for line in self.said if line.startswith(ROWS[row])]
        assert all(line.endswith('\t') for line in said[-len(keys):]), f'it was composed: {said[-len(keys):]}'

    def writes(self, row, before=''):
        """Types what the engine makes two words of Chinese of."""
        self.settle(.05)
        self.type('nihao')
        self.until('a composition', lambda said: said.startswith(ROWS[row]) and not said.endswith('\t'))
        self.type(' ')
        self.has(row, before + '你好')


def told(fields, method):
    """What is composed by an input method that says what it was told of each field."""
    def hears(line):
        method.until(f'the input method is told "{line}"', lambda said: said == line)

    def writes(words):
        # What it says counts only as an answer to what it was told last, which is where the caret went.
        time.sleep(.1)
        method.tell(words)

    fields.press(TEXT)
    hears(FREE)
    writes('compose ni')
    fields.has(TEXT, 'ni', 'ni')
    writes('settle 你')
    fields.has(TEXT, '你')
    writes('compose hao')
    fields.has(TEXT, '你hao', 'hao')
    # What was not settled stays, and nothing of it goes on in the next.
    fields.press(PASSWORD)
    hears(SECRET)
    writes('settle x')
    fields.has(PASSWORD, 'x')
    fields.press(TEXT)
    hears(FREE)
    writes('settle !')
    fields.has(TEXT, '你hao!')
    fields.press(TERMINAL)
    writes('compose ls')
    fields.has(TERMINAL, 'ls', 'ls')
    fields.press(ASKS)
    hears(SECRET)
    writes('settle y')
    fields.has(TERMINAL, 'lsy')
    fields.press(ASKS)
    hears(FREE)


def typed(fields):
    """What an engine for Chinese makes of the keys, which it is not to do with a password."""
    fields.press(TEXT)
    fields.writes(TEXT)
    fields.press(PASSWORD)
    fields.types(PASSWORD, 'nihao ')
    fields.press(TEXT)
    fields.writes(TEXT, '你好')
    fields.press(TERMINAL)
    fields.writes(TERMINAL)
    fields.press(ASKS)
    fields.types(TERMINAL, 'nihao ', '你好')
    fields.press(ASKS)
    fields.writes(TERMINAL, '你好nihao ')


@contextmanager
def ibus(place):
    """A private IBus with the engine, which what runs in the place finds as on any desktop."""
    def chosen(*engine):
        # It says that it failed when only the layout of the keyboard was left as it is.
        said = sp.run(['ibus', 'engine', *engine], env=place.env, capture_output=True, text=True).stdout
        return ENGINE in said or engine and chosen()

    with place.session():
        if place.name == 'GNOME':
            # The shell has started it, and gives it the engine a person has among the sources of what is written.
            portal.choose(place, ('org.gnome.desktop.input-sources', 'sources'), f"[('ibus', '{ENGINE}')]")
            places.wait_for(f'the engine {ENGINE}', chosen)
            yield
            return
        args = ['ibus-daemon', '--panel=disable', '--emoji-extension=disable']
        with places.running('ibus', args, place.env, place.logs) as daemon:
            places.wait_for(f'the engine {ENGINE}', lambda: chosen(ENGINE), daemon)
            yield


def scenario(place, example, backend, method, out):
    if place.name in ('X11', 'GNOME'):
        with ibus(place), place.client(example, backend, RUST_BACKTRACE='1') as client:
            fields = Fields(place, client, out)
            fields.find()
            typed(fields)
        return
    with place.client(method) as own, place.client(example, backend, RUST_BACKTRACE='1') as client:
        own.until('the input method', lambda line: line == 'ready')
        fields = Fields(place, client, out)
        fields.find()
        told(fields, own)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('example', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--method', type=Path, default='bench/foreign/target/release/method')
    parser.add_argument('--places', default='x11,shell,labwc,niri')
    parser.add_argument('--backends', default='software')
    asked = parser.parse_args()
    example, method, failed = asked.example.resolve(), asked.method.resolve(), 0
    for name in asked.places.split(','):
        for backend in asked.backends.split(','):
            out = asked.out / f'{name}-{backend}'
            out.mkdir(parents=True, exist_ok=True)
            with places.open(name, out) as place:
                try:
                    scenario(place, example, backend, method, out)
                    print(f'{name} {backend}: ok', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{name} {backend}: FAILED: {error}; see {out}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
