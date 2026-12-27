"""How soon the first window is there, and how long its loop is held, on private compositors; see docs/development.md.

    cargo build --release --example first
    python3 bench/first.py target/release/examples/first target/first

Runs the `first` example (D-0062), which starts itself and prints what each start took, with the frame that waits for the
driver and the one that does not in turn. Then once more on a busy machine: the example shares four processors with four
programs that never rest. The compositor keeps the others.
"""
import argparse
import contextlib
import os
import subprocess as sp
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops
from Xlib.error import BadWindow

import places
import windows

SHARED = 4
# The page of the example, and how far two renderers may be apart: what the last bit of a blend makes.
PAGE, NEAR = (0x20, 0x30, 0x40), 2
NAMES = {'software': 'Software', 'gl': 'OpenGl', 'vulkan': 'Vulkan'}


@contextlib.contextmanager
def shared(busy):
    """Has what is started meanwhile run on a few processors, and keeps those busy. The compositor runs already."""
    every = os.sched_getaffinity(0)
    few = sorted(every)[:SHARED]
    os.sched_setaffinity(0, few)
    rivals = [sp.Popen([sys.executable, '-c', 'while True: pass']) for _ in few if busy]
    try:
        yield
    finally:
        for rival in rivals:
            rival.kill()
            rival.wait()
        os.sched_setaffinity(0, every)


def page(picture):
    """Where the page of the example is seen."""
    apart = ImageChops.difference(picture, Image.new('RGB', picture.size, PAGE)).convert('L')
    box = apart.point(lambda value: 255 if value == 0 else 0).getbbox()
    return box if box and box[2] - box[0] > 300 and box[3] - box[1] > 200 else None


def looked(place, command, folder, empty):
    """Starts the example with its first frame in software, and reads every picture of the screen until it closed. Returns
    how many there were of the window, how often the screen was looked at, if it was, and how far the worst of them was from
    what stays: levels of a colour, and pixels."""
    folder.mkdir()
    before = folder.with_suffix('.png')

    def cleared():
        place.eye(before)
        return not page(Image.open(before).convert('RGB'))
    # The window of the start before goes when the compositor comes to it, and is not to be taken for this one's.
    places.wait_for('an empty desktop', cleared)
    runs = []
    looks = place.watch(1.5, folder, lambda: runs.append(
        sp.Popen(command, env=place.env, text=True, stdout=sp.PIPE, stderr=sp.DEVNULL)))
    said, _ = runs[0].communicate(timeout=20)
    assert runs[0].returncode == 0 and said.count('told') == 1, said
    pictures = [Image.open(one).convert('RGB') for one in sorted(folder.iterdir())]
    right = [picture for picture in pictures if page(picture)]
    assert right, f'{folder}: the window was never seen'
    box, stays = page(right[-1]), right[-1]
    # In other colours it is there too: whatever is not the empty desktop is a picture of it.
    there = [at for at, picture in enumerate(pictures)
             if ImageChops.difference(picture.crop(box), empty.crop(box)).getbbox()]
    # The first may have been read while it was drawn, and the last while the window went.
    shown = pictures[there[0] + 1:there[-1]] or [stays]
    most = many = 0
    for picture in shown:
        apart = ImageChops.difference(picture.crop(box), stays.crop(box))
        most = max(most, *(high for _, high in apart.getextrema()))
        many = max(many, sum(apart.convert('L').histogram()[1:]))
    return len(shown), looks, most, many


def watched(place, example, backend, out, starts, *words):
    """Once the window is there it may not go, turn black or look any other until it closes. Returns what was seen."""
    # Out of the way: the window may open under the pointer, which has another shape there.
    place.move(2, 2)
    place.eye(out / 'empty.png')
    empty = Image.open(out / 'empty.png').convert('RGB')
    command = [example, backend, 'one', 'early', 'again', *words]
    name = '-'.join((backend, *words))
    _, _, most, _ = looked(place, [*command, 'blinks'], out / f'{name}-blinks', empty)
    assert most > NEAR, 'a black frame was not seen, so the rest would say nothing'
    seen = [looked(place, command, out / f'{name}-{start}', empty) for start in range(starts)]
    kinds, looks, levels, pixels = zip(*seen)
    assert max(levels) <= NEAR, f'{name}: {max(levels)} levels off what stays in start {levels.index(max(levels))}'
    often = f'looked at {min(looks)} times or more' if all(looks) else 'every frame of the compositor read'
    return (f'{starts} starts, {often}, {min(kinds)} to {max(kinds)} pictures of the window in each, '
            f'{max(pixels)} pixels apart at most, by {max(levels)}')


def named(hand, title):
    """The window of a bare X server with this title. Another one may close while they are looked through."""
    try:
        return next((window for name, window in hand.windows() if name == title), None)
    except BadWindow:
        return None


def meanwhile(place, example, backend, out, starts):
    """Opens windows of the `windows` example, sizes, closes and hides them while the driver of the first one is opened,
    each time a little later. In the end the renderer that was asked for draws those that are left, the example was told of
    it once, and the last one is on the screen as large as it was asked to be."""
    for start in range(starts):
        folder = out / f'{backend}-meanwhile-{start}'
        folder.mkdir()
        with place.client(example, backend, XEN_SOFTWARE_FIRST='1', RUST_BACKTRACE='1') as client:
            view = windows.Windows(place, client, folder)
            view.until('the first frame', lambda line: line.startswith('0 first'), 20)
            time.sleep(start * .007)
            for line in ('show 1', 'show 2', '1 size 420 300', 'drop 2', 'show 3', '1 spin on'):
                view.tell(line)
            left = [0, 1, 3]
            if start % 2:
                # The one the driver was opened for.
                view.tell('drop 0')
                left.remove(0)
            hidden = None
            if hasattr(place, 'stand') and start % 3 == 0:
                # What a window manager does to one that is minimized.
                hidden = places.wait_for('window 3', lambda: named(place.hand, 'Window 3'))
                hidden.unmap()
                place.hand.x.sync()
            renderer = lambda line: line.startswith('renderer')
            if not any(map(renderer, view.said)):
                view.until('the renderer', renderer, 20)
            if hidden:
                hidden.map()
                place.hand.x.sync()
            view.tell('1 spin off')
            view.settle(.5)
            told = [line.split()[1] for line in view.said if renderer(line)]
            assert told == [NAMES[backend]], f'{folder}: told of {told}'
            sizes = {0: windows.SIZE, 1: (420, 300), 3: windows.SIZE}
            for number in left:
                size = view.state[number]['size']
                assert size == 'x'.join(map(str, sizes[number])), f'{folder}: window {number} says {size}'
            # They cover one another, so one is looked at after the others went, and another each time.
            last = left[start % len(left)]
            for number in left:
                if number != last:
                    view.tell(f'drop {number}')
            _, boxes = view.shown('last', [last])
            x, y, right, bottom = boxes[last]
            seen = right - x, bottom - y + windows.STRIP
            assert seen == sizes[last], f'{folder}: window {last} is seen {seen}'
            view.tell(f'drop {last}')
            assert client.process.wait(10) == 0, f'{folder}: ended with {client.process.returncode}'
    return f'{starts} starts, as many windows as were left, and one renderer told'


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument('example', type=Path)
    arguments.add_argument('out', type=Path)
    arguments.add_argument('--places', default='weston,mutter,x11')
    arguments.add_argument('--backends', default='software,gl,vulkan,auto')
    arguments.add_argument('--starts', type=int, default=20)
    arguments.add_argument('--leaves', type=int, default=0,
                           help='only close the window so many times, each time a little later')
    arguments.add_argument('--watch', type=int, default=0,
                           help='only read every picture of the screen, for so many starts')
    arguments.add_argument('--meanwhile', type=int, default=0,
                           help='only have the `windows` example beside it open and close windows, in so many starts')
    asked = arguments.parse_args()
    example, failed = asked.example.resolve(), 0
    how = ['leaves', asked.leaves] if asked.leaves else ['starts', asked.starts]
    for name in asked.places.split(','):
        out = asked.out.resolve() / name
        out.mkdir(parents=True, exist_ok=True)
        options = {'pictures': bool(asked.watch or asked.meanwhile)} if name.startswith('mutter') else {}
        with places.open(name, out, **options) as place:
            looks = []
            for backend in asked.backends.split(','):
                if asked.watch:
                    looks += [(backend, watched, example, asked.watch), (f'{backend} cut', watched, example, asked.watch, 'cut')]
                if asked.meanwhile:
                    looks.append((backend, meanwhile, example.with_name('windows'), asked.meanwhile))
            for what, look, program, starts, *words in looks:
                try:
                    said = look(place, program, what.split()[0], out, starts, *words)
                except AssertionError as error:
                    failed, said = failed + 1, f'FAILED: {error}'
                print(f'{name}, {what}: {said}', flush=True)
            if looks:
                continue
            for busy in (False, True):
                for backend in asked.backends.split(','):
                    with shared(busy), (out / f'{backend}.log').open('a') as log:
                        run = sp.run([example, backend, *map(str, how)], env=place.env, text=True,
                                     stdout=sp.PIPE, stderr=log)
                    failed += run.returncode != 0
                    said = run.stdout.splitlines() if run.returncode == 0 else [f'FAILED; see {log.name}']
                    for line in said:
                        print(f'{name}, {"busy" if busy else "quiet"}: {line}', flush=True)
    return failed


if __name__ == '__main__':
    sys.exit(main())
