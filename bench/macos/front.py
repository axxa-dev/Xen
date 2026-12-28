"""The scenario of `bench/front.py` on the desktop of a macOS guest, driven from the machine that reaches it.

usage: python3 bench/macos/front.py BINARY_IN_GUEST OUT_DIR [--backends software,metal,vulkan]

BINARY_IN_GUEST is a `front` built in the guest: two programs, and windows of the second that come to the front because of
what a person pressed in the first (D-0061). After that the same with a second one that the first has not started. The
environment, and what has to be so at the guest, are those of `bench/macos/together.py`.
"""
import argparse
import importlib.util
import sys
from contextlib import contextmanager
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('macos_together', HERE / 'together.py')
desktop = importlib.util.module_from_spec(spec)
spec.loader.exec_module(desktop)
# From here on `bench/front.py` is the `front` that is meant: the file above has put its directory first.
import front


class Front(front.Front):
    """The two programs on that desktop."""

    def picture(self, name):
        return desktop.painted(super().picture(name), front.SIZE)


def strangers(start):
    """A program comes to the front with its first window, and after that by leave alone, unless the one in front started
    it: that one macOS lets come by itself."""
    with start() as first:
        left, top, *_ = first.put(front.FIRST, 40, 80)
        with start('second') as second:
            second.typed_in('second')
            first.settle()
            first.press(left + 200, top + front.ROW // 2)
            first.typed_in('first')
            second.settle()
            second.tell('show')
            assert 'second focused true' not in second.settle(1.5), 'a program comes to the front without leave'
            second.tell('show by-leave')
            second.typed_in('second')


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('binary')
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--backends', default='software')
    asked = arguments.parse_args()
    desktop.mac.awake()
    failed = 0
    with desktop.mac.probe() as eye:
        for backend in asked.backends.split(','):
            out = asked.out.resolve() / backend
            out.mkdir(parents=True, exist_ok=True)
            place = desktop.Desktop(out, eye)

            @contextmanager
            def start(*words):
                with place.client(asked.binary, *words, backend, 'frameless', RUST_BACKTRACE='1') as client:
                    yield Front(place, client, out)
            try:
                with start() as both:
                    without = front.scenario(both)
                strangers(start)
                print(f'{backend}: ok; {without}', flush=True)
            except (AssertionError, RuntimeError) as error:
                failed += 1
                print(f'{backend}: FAILED: {error}; see {out}', flush=True)
            finally:
                place.hand.hand.close()
    return failed


if __name__ == '__main__':
    sys.exit(main())
