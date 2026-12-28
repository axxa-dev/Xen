"""Carry tabs and whole windows on the desktop of a macOS guest, driven from the machine that reaches it.

usage: python3 bench/macos/carry.py EXAMPLES_IN_GUEST OUT_DIR [--backends software,metal,vulkan] [--parts a,b]

EXAMPLES_IN_GUEST is the directory in the guest that the examples `carry` and `windows` were built into.

Parts: `tabs` is what `bench/carry.py` does with tabs and `windows` what `bench/follow.py` does with whole windows, from the
same files. A window that is carried is under the pointer to the point here. `given` puts another program beside the
example, `bench/macos/taker.m`, built in the guest: it is given files and a text once they are let go over it, and nothing
before unless the application said so. Without `--parts` all three.

The environment, and what has to be so at the guest, are those of `bench/macos/together.py`.
"""
import argparse
import importlib.util
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('macos_together', HERE / 'together.py')
desktop = importlib.util.module_from_spec(spec)
spec.loader.exec_module(desktop)
# From here on `bench/carry.py` is the `carry` that is meant: the file above has put its directory first.
import carry
import follow

# Where the other program stands, and what it is to be given: a file is a thing of its own, the text lies by the first.
BESIDE = 950, 500
WHOLE = ['public.file-url file:///tmp/a%20b.txt', 'public.utf8-plain-text words', 'public.file-url file:///tmp/c.txt']


class Shelves(carry.Shelves):
    """The `carry` example on that desktop, where windows have no satellites and the system hears Escape."""

    def __init__(self, place, client, out):
        super().__init__(place, client, out)
        self.x11, self.blind, self.escapes = True, False, True

    def picture(self):
        return desktop.painted(super().picture(), sum(carry.PAGES, ()), (*carry.TABS, carry.TAKEN, carry.NOT))

    def open(self):
        """Has its two windows apart. The desktop is another program's, which may take the name of a tab: there is none."""
        self.until('the first window', 'first 0', 20)
        self.settle()
        self.stand(0, (40, 110))
        self.tell('open 1')
        self.until('the second window', 'first 1')
        self.stand(1, (620, 110))
        self.tell('give nothing')
        return self


class Follow(desktop.Windows, follow.Follow):
    # Where the window is from where it is held, also as it opens.
    off = property(lambda self: (0, 0), lambda self, _: None)
    placed = True

    def go(self, x, y, steps=14):
        """The system says over what a thing is held with the movement after the one that brought it there. A hand is never
        so still that there is none."""
        super().go(x, y, steps)
        self.place.move(round(x) + 1, round(y))
        self.place.move(round(x), round(y))
        time.sleep(.05)

    def woken(self):
        return self.place.woken(self.client)


def given(shelves, start):
    """What another program has of what is carried, by when it looks and by what the application says. `start` begins one."""
    place, client = shelves.place, shelves.client
    shelves.tidy()
    for line in 'file /tmp/a b.txt', 'file /tmp/c.txt', 'text words':
        shelves.tell(f'give {line}')
    for way, early, end in ('late', 'off', 'given'), ('early', 'off', 'given'), ('early', 'on', 'given'), ('refuses', 'off', 'left'):
        name = f'{way}, early {early}'
        shelves.tell(f'early {early}')
        with start(way) as other:
            other.until('the other program', lambda line: line == 'ready', 20)
            shelves.take(1)
            place.glide(BESIDE[0] + 100, BESIDE[1] + 120)
            try:
                before = other.until(f'{name}: it is over the other program', lambda line: line == 'over')[2]
            except AssertionError:
                # What would take files here is a person's.
                place.key(desktop.ESCAPE, True)
                place.key(desktop.ESCAPE, False)
                raise
            place.release()
            told = client.until(f'{name}: its end', lambda line: line.startswith('ended'))[1]
            assert told.startswith(f'ended {end}'), f'{name}: {told}'
            after = other.quiet(.5)
        looked = [line.partition(' ')[2] for line in before]
        assert looked == (WHOLE if early == 'on' else []), f'{name}: it had {looked} before it was let go'
        read = [line.partition(' ')[2] for line in after]
        assert read == (WHOLE if end == 'given' else []), f'{name}: it was given {read}'
        shelves.settle()
        shelves.tidy()


def run(part, place, start, out, taker):
    """One part, with the example that `start` begins. Returns what is said of it."""
    if part == 'windows':
        with start('windows', 'frameless') as client:
            assert follow.scenario(Follow(place, client, out)), 'windows are not carried'
        return 'the window is under the pointer'
    with start('carry') as client:
        shelves = Shelves(place, client, out).open()
        if part == 'given':
            given(shelves, lambda way: place.client(taker, way, *map(str, BESIDE)))
            return 'another program has what it is to have, when it is to have it'
        ways = carry.passes(shelves)
        return f'{ways} ways from shelf to shelf, and every end, over nothing after {carry.ends(shelves):.0f} ms'


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('examples')
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--backends', default='software')
    arguments.add_argument('--parts', default='tabs,given,windows')
    asked = arguments.parse_args()
    desktop.mac.awake()
    failed = 0
    with desktop.mac.probe() as eye, desktop.mac.built(HERE / 'taker.m') as taker:
        for backend in asked.backends.split(','):
            for part in asked.parts.split(','):
                out = asked.out.resolve() / f'{part}-{backend}'
                out.mkdir(parents=True, exist_ok=True)
                place = desktop.Desktop(out, eye)

                def start(example, *words):
                    return place.client(f'{asked.examples}/{example}', backend, *words, RUST_BACKTRACE='1')
                try:
                    print(f'{part} {backend}: ok; {run(part, place, start, out, taker)}', flush=True)
                except (AssertionError, RuntimeError) as error:
                    failed += 1
                    print(f'{part} {backend}: FAILED: {error}; see {out}', flush=True)
                finally:
                    place.hand.hand.close()
    return failed


if __name__ == '__main__':
    sys.exit(main())
