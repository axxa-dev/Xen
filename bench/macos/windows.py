"""The check of several windows of `bench/windows.py` for a macOS guest, driven from the machine that reaches it.

usage: python3 bench/macos/windows.py BINARY_IN_GUEST software|metal|vulkan [frameless] [--times N] [--parts a,b]
       python3 bench/macos/windows.py BINARY_IN_GUEST software|metal|vulkan [frameless] --against OLDER [--rounds N]

BINARY_IN_GUEST is a `windows` built in the guest with `--features frame-metrics`, so that it names every device it
opens and every frame it presents. The example names several windows from its state (D-0050) and is told on its standard
input which; it says on its standard output which window was reached. The pointer and the keys go in through the
hypervisor's input devices, and `bench/macos/eye.m`, built in the guest, runs the example, puts a time to all it says and
reads the screen: each window has a colour of its own. A person must be signed in at the guest's desktop, and the screen
may not lock.

Parts: `alone` (one window while the system holds the loop), `several` (the scenario), `leaks` (what is left of windows
that closed), `dark` (the person chooses dark or light), `lost` (a graphics device that goes, for metal and vulkan).
Without `--parts` all of them. With `--against`
only `alone`, on this build and on an older one in turns.

Environment, as for `bench/macos/repaint.py`:
  XEN_MAC_GUEST   command that runs a shell command in the guest as the signed-in user, e.g. "ssh -p 2222 me@host"
  XEN_MAC_HOST    command that runs a shell command where libvirt runs, e.g. "ssh host"; unset: this machine
  XEN_MAC_VIRSH   virsh there, "sudo -n virsh -c qemu:///system" by default
  XEN_MAC_DOMAIN  libvirt domain of the guest
  XEN_MAC_PROBES  optional directory of an already built eye and taker in the guest
"""
import argparse
import json
import math
import os
import queue
import re
import shlex
import statistics
import subprocess as sp
import sys
import threading
import time
from contextlib import closing, contextmanager
from pathlib import Path

GUEST = shlex.split(os.environ['XEN_MAC_GUEST'])
HOST = shlex.split(os.environ.get('XEN_MAC_HOST', ''))
VIRSH = os.environ.get('XEN_MAC_VIRSH', 'sudo -n virsh -c qemu:///system')
DOMAIN = os.environ['XEN_MAC_DOMAIN']

# By number, as the example paints them.
COLOURS = (0x203040, 0x703020, 0x207030, 0x602070, 0x707020, 0x207070)
SIZE, STRIP = (360, 240), 40
# A place of a page away from its text, its buttons and its edges.
CLEAR = (300, 200)
# Nothing a person waits for may take longer, in milliseconds.
LIMIT = 100


def guest(script):
    done = sp.run([*GUEST, script], capture_output=True, text=True, timeout=300)
    return done.stdout.strip()


def awake():
    """Ends the run unless the desktop is known to be open: what is typed at a locked one, or where nobody is signed in,
    would go to whoever asks for the password there."""
    if guest('[ "$(stat -f %Su /dev/console)" = "$(id -un)" ] && echo here') != 'here':
        sys.exit('nobody is signed in at the desktop of the guest: a person has to first')
    locked = guest("ioreg -n Root -d1 | grep -c 'CGSSessionScreenIsLocked\"=Yes'")
    if locked != '0':
        sys.exit('the desktop of the guest is locked: a person has to unlock it first' if locked == '1' else
                 'the guest does not say whether its desktop is locked')


@contextmanager
def built(source):
    """The path of a probe in the guest, in its own directory for this run."""
    place = guest('mktemp -d /tmp/xen-bench.XXXXXX')
    if not re.fullmatch(r'/tmp/xen-bench\.[a-zA-Z0-9]+', place):
        raise RuntimeError('the guest gives no directory to build in')
    try:
        if ready := os.environ.get('XEN_MAC_PROBES'):
            binary = shlex.quote(f'{ready}/{source.stem}')
            sp.run([*GUEST, f'cp {binary} {place}/'], check=True, timeout=60)
        else:
            build = 'cc -fobjc-arc -mmacosx-version-min=11.0 -Wno-deprecated-declarations -framework AppKit -framework Carbon'
            sp.run([*GUEST, f'cd {place} && cat > {source.name} && {build} -o {source.stem} {source.name}'],
                   input=source.read_bytes(), check=True, timeout=120)
        yield f'{place}/{source.stem}'
    finally:
        guest(f'cd {place} && rm -f {source.stem} {source.name} eye.log && rmdir {place}')


def probe():
    return built(Path(__file__).with_name('eye.m'))


def screen():
    """The size of the guest's main screen, in points."""
    width, height = guest("osascript -l JavaScript -e 'ObjC.import(\"AppKit\"); const s = "
                          "$.NSScreen.screens.js[0].frame.size; s.width + \" \" + s.height'").split()
    return int(width), int(height)


def free():
    """Where the part of that screen ends, at the right and below, that the Dock keeps nothing of, in points."""
    right, low = guest("osascript -l JavaScript -e 'ObjC.import(\"AppKit\"); const s = $.NSScreen.screens.js[0], f = "
                       "s.visibleFrame; f.origin.x + f.size.width + \" \" + (s.frame.size.height - f.origin.y)'").split()
    return int(right), int(low)


def picture(eye, size, processes):
    """That much of the screen from its upper left corner, a pixel to a point, as a PNG with the windows of these processes
    and nothing else of the desktop."""
    look = f'{eye} picture {size[0]} {size[1]} {" ".join(map(str, processes))}'
    done = sp.run([*GUEST, look], capture_output=True, timeout=60)
    if done.returncode:
        raise RuntimeError(f'the guest gives no picture of its screen: {done.stderr.decode().strip()}')
    return done.stdout


class Hand:
    """The pointer and the keyboard of the guest: the hypervisor's own, through one conversation with it."""

    def __init__(self, size=None):
        # The screen, in points. What runs in the guest says how large it is.
        self.size = size
        command = [*HOST, VIRSH] if HOST else ['sh', '-c', VIRSH]
        self.virsh = sp.Popen(command, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.STDOUT, text=True, bufsize=1)
        self.at = None

    def send(self, *events):
        """Hands over what happened at once, and returns when the guest's devices have it."""
        payload = json.dumps({'execute': 'input-send-event', 'arguments': {'events': list(events)}})
        self.virsh.stdin.write(f"qemu-monitor-command {DOMAIN} '{payload}'\n")
        self.virsh.stdin.flush()
        for line in self.virsh.stdout:
            if '"return"' in line:
                return
            assert 'error' not in line.lower(), line
        raise AssertionError('the hypervisor went away')

    def place(self, x, y):
        # The device counts 32768 places across the screen, and a place is the middle of a point.
        def part(at, span):
            return min(32767, int((at + .5) * 32768 / span))
        self.at = x, y
        return ({'type': 'abs', 'data': {'axis': 'x', 'value': part(x, self.size[0])}},
                {'type': 'abs', 'data': {'axis': 'y', 'value': part(y, self.size[1])}})

    def move(self, x, y, pause=.02):
        self.send(*self.place(x, y))
        time.sleep(pause)

    def glide(self, to, steps=10, pause=.02):
        (x, y), (goal_x, goal_y) = self.at, to
        for step in range(1, steps + 1):
            self.move(round(x + (goal_x - x) * step / steps), round(y + (goal_y - y) * step / steps), pause)

    def button(self, down, name='left', pause=.03):
        self.send({'type': 'btn', 'data': {'down': down, 'button': name}})
        time.sleep(pause)

    def click(self, x, y):
        # The pointer comes over the place before it goes down on it, as a hand's does.
        self.move(x - 6, y - 3)
        self.move(x, y, .05)
        self.button(True)
        self.button(False)

    def key(self, *names):
        """Presses these keys one after another and lets go of them in the other order."""
        for down, order in ((True, names), (False, names[::-1])):
            for name in order:
                self.send({'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': name}}})
                time.sleep(.03)

    def close(self):
        self.virsh.stdin.close()
        self.virsh.wait(10)


class Failed(AssertionError):
    pass


def check(holds, what):
    if not holds:
        raise Failed(what)
    print('ok  ', what, flush=True)


class App:
    """The example in the guest: what it said last of each window, when each frame was presented, and the screen."""

    def __init__(self, eye, hand, binary, words, environment=''):
        self.hand, self.words = hand, words
        self.frameless = 'frameless' in words
        self.lines, self.answers, self.watched = queue.Queue(), queue.Queue(), queue.Queue()
        self.said, self.state, self.frames, self.errors, self.status = [], {}, [], [], None
        command = f'{environment} exec {eye} {binary} ' + ' '.join(words)
        self.process = sp.Popen([*GUEST, command], stdin=sp.PIPE, stdout=sp.PIPE, text=True, bufsize=1)
        threading.Thread(target=self.hear, daemon=True).start()
        self.pid = int(self.answers.get(timeout=20)[1])
        hand.size = tuple(map(int, self.ask('screen')[1].split()))

    def hear(self):
        for line in self.process.stdout:
            kind, at, rest = (line.rstrip('\n') + '  ').split(' ', 2)
            at, rest = float(at), rest.strip()
            if kind == 'o':
                self.lines.put((at, rest))
            elif kind == 'f':
                self.frames.append(at)
            elif kind == 'e':
                self.errors.append((at, rest))
            elif kind == 'a':
                self.answers.put((at, rest))
            elif kind == 'w':
                self.watched.put((at, rest))
            elif kind == 'x':
                self.status = int(rest)

    def ask(self, command, timeout=20):
        """Tells the helper something. The answer is when, in the guest's time, and what."""
        self.process.stdin.write(command + '\n')
        self.process.stdin.flush()
        return self.answers.get(timeout=timeout)

    def tell(self, line):
        return self.ask('tell ' + line)[0]

    def now(self):
        return self.ask('spent')[0]

    def take(self, timeout):
        try:
            at, line = self.lines.get(timeout=max(timeout, 0)) if timeout > 0 else self.lines.get_nowait()
        except queue.Empty:
            return None
        self.said.append((at, line))
        words = line.split()
        if len(words) > 1 and words[1] == 'state':
            self.state[int(words[0])] = dict(word.split('=') for word in words[2:])
        return at, line

    def until(self, what, holds, timeout=8):
        """Reads until a line satisfies `holds`. The answer is when it was said and the line."""
        deadline = time.monotonic() + timeout
        while True:
            one = self.take(deadline - time.monotonic())
            if one is None:
                raise Failed(f'{what}: not reported; last lines {[line for _, line in self.said[-5:]]}')
            if holds(one[1]):
                return one

    def settle(self, pause=.35):
        """Reads until nothing is said for a while, and returns what was."""
        start = len(self.said)
        while self.take(pause):
            pass
        return [line for _, line in self.said[start:]]

    def first(self, number):
        """Waits for a window's first frame. The answer is the milliseconds from its being named."""
        _, line = self.until(f'the first frame of {number}', lambda line: line.startswith(f'{number} first'), 20)
        return float(line.split()[2])

    def windows(self):
        """The example's windows on the screen by number: the corner and the size of each one's page. The one in front
        comes first."""
        found = {}
        for one in json.loads(self.ask('windows')[1]):
            number = re.fullmatch(r'Window (\d+)', one['title'])
            if number and one['layer'] >= 0 and one['alpha'] > 0:
                x, y, width, height = one['at']
                bar = 0 if self.frameless else BAR
                found[int(number[1])] = x, y + bar, width, height - bar
        return found

    def at(self, number, inside=CLEAR):
        """A place of a window's page on the screen. One that just had its first frame takes a moment to be there."""
        deadline = time.monotonic() + 1
        while (place := self.windows().get(number)) is None:
            if time.monotonic() > deadline:
                raise Failed(f'window {number} is not on the screen')
        return int(place[0] + inside[0]), int(place[1] + inside[1])

    def colour(self, at):
        return int(self.ask(f'colour {at[0]} {at[1]}')[1], 16)

    def shows(self, number, inside=CLEAR):
        """Whether a window is seen in its colour at a place of its page."""
        seen, own = self.colour(self.at(number, inside)), COLOURS[number]
        return all(abs((seen >> shift & 255) - (own >> shift & 255)) <= 12 for shift in (16, 8, 0))

    def whole(self, number, place):
        """Whether a window is seen in its colour from the strip to the lower edge of its page and from one side to the
        other, all but what is written there. The answer is that, and where the colour is seen."""
        x, y, width, height = map(int, place)
        height -= STRIP
        seen = self.ask(f'bounds {x} {y + STRIP} {width} {height} {COLOURS[number]:x}')[1]
        left, top, right, bottom, share = map(float, seen.split())
        return max(left, top, width - right, height - bottom) <= 1 and share > .8, seen

    def see(self, what, numbers, timeout=5):
        """Waits until exactly these windows are on the screen and each is seen whole."""
        deadline = time.monotonic() + timeout
        while True:
            shown = self.windows()
            seen = {number: self.whole(number, place) for number, place in shown.items()}
            if set(shown) == set(numbers) and all(whole for whole, _ in seen.values()):
                return print('ok  ', what, flush=True)
            if time.monotonic() > deadline:
                raise Failed(f'{what}: on the screen {shown}, seen {seen}, not {sorted(numbers)}')
            time.sleep(.03)

    def grip(self, number):
        """A place of what the window is moved by: its title bar, or the strip the example paints."""
        return self.at(number, (180, STRIP // 2 if self.frameless else -BAR // 2))

    def bring(self, number, goal):
        """Drags a window by its bar until the corner of its page is at a place, and requires that it follows. A guest
        that is busy may take no notice of a drag: there is a second one then, and the first is not kept quiet."""
        for again in (True, False):
            x, y = self.at(number, (0, 0))
            if max(abs(x - goal[0]), abs(y - goal[1])) < 3:
                # Two presses of a bar that go nowhere are the two that zoom a window.
                return print('ok  ', f'window {number} stands at {goal}', flush=True)
            grip = self.grip(number)
            self.hand.move(grip[0] - 6, grip[1])
            self.hand.move(*grip, .05)
            self.hand.button(True)
            self.hand.glide((grip[0] + goal[0] - x, grip[1] + goal[1] - y))
            time.sleep(.1)
            self.hand.button(False, pause=.25)
            at = self.at(number, (0, 0))
            follows = max(abs(at[0] - goal[0]), abs(at[1] - goal[1])) < 3
            if follows or not again:
                return check(follows, f'window {number} is dragged to {goal}: {at}')
            print(f'     window {number} was let go at {at} and not at {goal}', flush=True)
            time.sleep(1)

    def stand(self, number):
        """Drags a window to a place of its own, so that none covers another."""
        self.bring(number, (60 + 440 * (number % 3), 120 + 340 * (number // 3)))
        self.settle()

    def click(self, number, inside=CLEAR):
        self.hand.click(*self.at(number, inside))
        return self.until(f'a press on {number}', lambda line: ' press ' in line)[1]

    def typed(self, key):
        self.hand.key(key)
        return self.until('text', lambda line: ' text ' in line)[1]

    def focused(self):
        return [number for number, state in self.state.items() if state['focused'] == '1']

    def between(self, begin, end):
        """The milliseconds from each frame presented in this time to the next. The time itself cuts the first and the
        last of them short."""
        while not self.frames or self.frames[-1] < end - 50:
            before = len(self.frames)
            time.sleep(.1)
            if len(self.frames) == before:
                break
        inside = [at for at in list(self.frames) if begin <= at < end]
        return [b - a for a, b in zip([begin, *inside], [*inside, end])]

    def spins(self, seconds=2.):
        """The same for the only window that has something new all the time, from now on."""
        begin = self.now()
        time.sleep(seconds)
        return self.between(begin, self.now())

    def pace(self, number, seconds=2):
        """How many frames a second a window that spins draws, in the least of so many."""
        self.settle(.01)
        lines = [self.until(f'a second of {number}', lambda line: line.startswith(f'{number} pace'))[1]
                 for _ in range(seconds + 1)]
        return min(int(line.split()[2]) for line in lines[1:])

    def rest(self):
        """The example's own time at work in a second in which nothing happens, in milliseconds."""
        self.settle()
        frames = len(self.frames)
        begin, before = self.ask('spent')
        time.sleep(2)
        end, after = self.ask('spent')
        if len(self.frames) != frames:
            raise Failed('a frame was presented at rest')
        return (float(after) - float(before)) * 1000 / (end - begin)

    def ended(self, timeout=8):
        deadline = time.monotonic() + timeout
        while self.status is None:
            if time.monotonic() > deadline:
                raise Failed('the example did not end with its last window')
            time.sleep(.05)
        if self.status:
            raise Failed(f'the example ended with {self.status}: {self.errors[-3:]}')

    def close(self):
        try:
            self.process.stdin.write('end\n')
            self.process.stdin.flush()
        except (BrokenPipeError, ValueError):
            pass
        try:
            self.process.wait(10)
        except sp.TimeoutExpired:
            self.process.kill()


    def alive(self):
        """How many objects of each kind the example has: what a window that closed must not leave behind."""
        for _ in range(5):
            listed = guest(f'heap {self.pid} 2>&1')
            found = {}
            for line in listed.splitlines():
                row = re.match(r'\s*(\d+)\s+\d+\s+[\d.]+\s+(\S+)\s', line)
                if row:
                    name = row[2].removeprefix('NSKVONotifying_')
                    found[name] = found.get(name, 0) + int(row[1])
            # One window is open whenever this is asked: a list without it is not whole.
            if found.get('XenView'):
                return {name: found.get(name, 0) for name in KINDS}
            # The tool looks at another process from outside, and at times the system does not let it.
            time.sleep(1)
        raise Failed(f'the objects of the example cannot be counted: {listed[-300:]}')


# The height of a title bar, in points: what a framed window is taller than its page.
BAR = 28
KINDS = ('XenView', 'NSWindow', 'NSViewBackingLayer', 'CALayer', 'CAMetalLayer', 'RawWindowMetalLayer', 'NSTrackingArea',
         'SoftbufferObserver', 'CGImage', 'CFRunLoopObserver', 'CFRunLoopTimer', 'CFRunLoopSource', 'NSTimer')


class Restless:
    """Does something with the hand again and again until it is let go."""

    def __init__(self, act):
        self.over = threading.Event()

        def go():
            turn = 0
            while not self.over.is_set():
                act(turn)
                turn += 1
        self.thread = threading.Thread(target=go)
        self.thread.start()

    def stop(self):
        self.over.set()
        self.thread.join()


def holds(app, number, during):
    """Does what `during` does while a person holds a window in each way there is. The system runs a loop of its own on
    the example's thread in the last four."""
    hand = app.hand
    grip = app.grip(number)
    # The bar would take this press for the second of two if it followed another at once, and zoom the window.
    time.sleep(.7)
    hand.move(*grip, .05)
    hand.button(True)
    during('pressed on its title bar')
    restless = Restless(lambda turn: hand.move(grip[0] + abs(turn % 60 - 30), grip[1], .008))
    during('dragged by a hand that never rests')
    restless.stop()
    # Nor is it let go where it was pressed, for the same reason.
    hand.move(grip[0] + 20, grip[1], .05)
    hand.button(False)
    app.settle(.2)
    if not app.frameless:
        close = app.at(number, (14, -14))
        hand.move(*close, .05)
        hand.button(True)
        during('held by its close button')
        hand.glide(app.at(number))
        hand.button(False)
        app.settle(.2)
    corner = app.at(number, (SIZE[0] - 2, SIZE[1] - 2))
    hand.move(*corner, .05)
    hand.button(True)
    hand.move(corner[0] + 1, corner[1] + 1)
    during('held by its corner')
    restless = Restless(lambda turn: hand.move(corner[0] + abs(turn % 60 - 30), corner[1] + abs(turn % 60 - 30), .008))
    during('resized by a hand that never rests')
    restless.stop()
    hand.move(corner[0] + 12, corner[1] + 12, .05)
    hand.button(False)
    app.settle(.2)
    hand.click(70, 11)
    time.sleep(.3)
    during('the menu of the application open')
    hand.key('esc')
    time.sleep(.3)
    app.settle(.2)


def alone(app, kept=None):
    """One window that always has something new to show, whatever the system holds the loop for, until its person closes
    it. What was measured is put in `kept`."""
    kept = {} if kept is None else kept
    kept['the first frame'] = [app.first(0)]
    app.settle()
    app.stand(0)
    app.see('a window is seen', [0])
    kept['at work in a second of rest'] = [app.rest()]
    app.tell('0 spin on')
    time.sleep(.3)
    late = []

    def during(held):
        gaps = app.spins()
        kept[held] = gaps[1:-1] or gaps
        print(f'     {held}: {paced(gaps)}', flush=True)
        if max(gaps) >= LIMIT:
            late.append(held)
    during('let alone')
    holds(app, 0, during)
    check(not late, 'a window alone goes on while the system holds the loop' + but(late))
    app.tell('0 spin off')
    app.settle()
    if app.frameless:
        app.tell('0 close')
    else:
        app.hand.click(*app.at(0, (14, -14)))
    app.ended()
    print('ok   and the run ends as it is closed', flush=True)


def appears(app, before, count):
    """Names window 2 `count` times, each time after `before`, and looks at its place meanwhile. The answer is how often
    the first thing seen of it was the finished window, and the milliseconds to its first frame as the example counts
    them and to its being seen."""
    x, y = app.at(2, (12, 12))
    area = f'{x} {y} {SIZE[0] - 24} {SIZE[1] - 24}'
    app.hand.move(1500, 900)
    app.settle()
    app.ask(f'keep done {area}')
    finished, first, seen, looks = 0, [], [], []
    for _ in range(count):
        app.tell(before)
        app.settle()
        app.ask(f'keep without {area}')
        if float(app.ask(f'apart done {area}')[1]) < .5:
            raise Failed(f'window 2 is still seen after {before!r}')
        app.ask(f'watch without done {area}')
        time.sleep(.05)
        named = app.tell('show 2')
        first.append(app.first(2))
        at, saw = app.watched.get(timeout=8)
        if saw == 'nothing':
            raise Failed('window 2 was named and is not seen')
        apart, look = map(float, saw.split())
        seen.append(at - named)
        looks.append(look)
        finished += apart < .01
        if apart >= .01:
            print(f'     seen before it was finished: {apart:.0%} of it was not there')
        app.settle()
    return finished, first, seen, max(looks)


def but(late):
    return f', but not while it is {" or ".join(late)}' if late else ''


def high(values):
    """What 95 in 100 of these are not above."""
    return sorted(values)[math.ceil(.95 * len(values)) - 1]


def middle(values):
    return f'{statistics.median(values):.1f} ms, p95 {high(values):.1f}, at most {max(values):.1f}'


def paced(gaps):
    """How often a window was drawn, from the times between its frames."""
    whole = gaps[1:-1] or gaps
    return (f'{(len(gaps) - 1) * 1000 / sum(gaps):.0f} frames a second, one after another in '
            f'{statistics.median(whole):.1f} ms, p95 {high(whole):.1f}, at most {max(gaps):.1f}')


def compare(start, count):
    """One window on two builds, in turns as in `bench/ab.py`: whichever runs second finds a warmer machine, so neither
    always does. The answer for each is the middle of what the rounds said, then the least and the most."""
    rounds = {'before': [], 'after': []}
    for turn in range(count):
        for side in (('before', 'after'), ('after', 'before'))[turn % 2]:
            print(f'---- round {turn + 1} of {count}: {side}', flush=True)
            rounds[side].append({})
            app = start(side)
            try:
                alone(app, rounds[side][-1])
            except Failed as error:
                print('FAILED', error, flush=True)
            finally:
                app.close()
    for what in rounds['after'][0]:
        for name, of in (('p50', statistics.median), ('p95', high)):
            cells = []
            for side, kept in rounds.items():
                values = [of(one[what]) for one in kept if what in one]
                cells.append(f'{side} {statistics.median(values):7.2f} [{min(values):.2f}..{max(values):.2f}]')
            single = all(len(one.get(what, [0])) == 1 for one in rounds['after'])
            print(f'{what:40} {"   " if single else name} ms  {"   ".join(cells)}')
            if single:
                break


def goes_on(app, number, seconds):
    """Has a window change its size again and again, and requires that each is taken at once and the last one is seen.
    The answer is how many there were and the longest any took."""
    count, longest = 0, 0
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        app.sizes = getattr(app, 'sizes', 0) + 1
        wide = 371 + app.sizes % 30
        asked = app.tell(f'{number} size {wide} {SIZE[1]}')
        taken, _ = app.until(f'the size {wide} of window {number}',
                             lambda line: line.startswith(f'{number} state size={wide}x{SIZE[1]}'))
        count, longest = count + 1, max(longest, taken - asked)
    deadline = time.monotonic() + .5
    while not app.shows(number, (wide - 6, 180)):
        if time.monotonic() > deadline:
            seen = {at: f'{app.colour(app.at(number, (at, 180))):06x}' for at in (300, 350, 368, wide - 6)}
            raise Failed(f'window {number} took its last size, {wide}, and is not drawn: {app.windows()}, {seen}')
    return count, longest


def several(app, count):
    """One run from its first window to its last."""
    hand, first = app.hand, []
    first.append((0, app.first(0)))
    app.settle()
    check('windows=1' in ' '.join(f'{k}={v}' for k, v in app.state[0].items()), 'the host opens windows')
    app.stand(0)
    app.tell('show 1')
    first.append((1, app.first(1)))
    app.settle()
    (x, y), (left, top) = app.at(0, (0, 0)), app.at(1, (0, 0))
    check(10 < left - x < 60 and 10 < top - y < 60, f'a second window opens beside the first: {left - x, top - y}')
    check(app.shows(0, (10, 150)) and app.shows(1), 'and both are seen')
    app.stand(1)
    app.see('two windows are seen', [0, 1])
    size = 'x'.join(map(str, SIZE))
    check(app.state[1]['size'] == app.state[0]['size'] == size, 'each has the size asked for')

    # What a person does reaches the window it was done to; what they share is one.
    check(app.click(0) == '0 press 1', 'a press reaches the window under it')
    app.settle()
    check(app.focused() == [0], 'which takes the keyboard')
    check(app.typed('a') == '0 text "a"', 'and what is typed')
    begun = len(app.said)
    check(app.click(1) == '1 press 2', 'and so does the other')
    app.settle()
    told = [line for _, line in app.said[begun:] if ' state ' in line]
    lost = next((at for at, line in enumerate(told) if line.startswith('0 ') and 'focused=0' in line), None)
    gained = next((at for at, line in enumerate(told) if line.startswith('1 ') and 'focused=1' in line), None)
    check(lost is not None and gained is not None and lost < gained,
          'the first is told it lost it before the second is told it has it')
    check(app.focused() == [1] and app.typed('b') == '1 text "b"', 'where a key is typed')
    app.click(0)
    check(app.typed('b') == '0 text "ab"', 'each keeps its text')
    for key, number in (('shift', 1), ('meta_l', 1)):
        # A modifier that goes down over one window and is held as another takes the keyboard.
        hand.send({'type': 'key', 'data': {'down': True, 'key': {'type': 'qcode', 'data': key}}})
        time.sleep(.05)
        hand.click(*app.at(number))
        time.sleep(.1)
        hand.send({'type': 'key', 'data': {'down': False, 'key': {'type': 'qcode', 'data': key}}})
        app.settle()
        app.click(0)
    app.settle()
    before = app.focused()
    hand.key('meta_l', 'grave_accent')
    app.settle()
    print(f'     Command and ` took the keyboard from {before} to {app.focused()}')
    app.click(0)
    app.settle()

    # A press that began in one belongs to it wherever it is let go, and the pointer has each window's own shape.
    hand.move(*app.at(0), .05)
    hand.button(True)
    hand.glide(app.at(1))
    hand.button(False)
    check(not any(' press ' in line for line in app.settle()), 'a press let go over another window is a press on neither')
    hand.move(*app.at(0, (3, 120)), .05)
    hand.move(*app.at(0, (4, 120)), .25)
    check(app.ask('cursor')[1] == 'across', 'an edge of one has its cursor')
    hand.move(*app.at(1), .05)
    hand.move(*app.at(1, (302, 200)), .25)
    check(app.ask('cursor')[1] == 'arrow', 'and the page of the other its own')
    hand.move(*app.at(1, (3, 120)), .05)
    hand.move(*app.at(1, (4, 120)), .25)
    check(app.ask('cursor')[1] == 'across', 'also where the keyboard is not')
    hand.move(1500, 900, .05)
    hand.move(1504, 900, .25)
    check(app.ask('cursor')[1] == 'arrow', 'and outside of both there is none of theirs')

    # What is asked of one is not the other's.
    app.tell('1 size 420 300')
    app.until('the size of 1', lambda line: line.startswith('1 state size=420x300'))
    app.settle()
    check(app.windows()[1][2:] == (420, 300) and app.windows()[0][2:] == SIZE, "a size asked of one is not the other's")
    app.tell('1 size 360 240')
    app.settle()
    for word, state, wait in (('maximize', 'maximized', .6), ('fullscreen', 'fullscreen', 2.5)):
        app.tell(f'1 {word} on')
        app.settle(wait)
        on = app.state[1][state] == '1' and app.state[0][state] == '0' and app.state[0]['size'] == size
        app.tell(f'1 {word} off')
        app.settle(wait)
        check(on and app.state[1][state] == '0' and app.state[1]['size'] == size,
              f'one is {state} and a window again, the other neither')
    app.see('both are where they were', [0, 1])
    app.tell('0 focus')
    app.settle()
    check(app.focused() == [0], 'the keyboard goes where it is asked to')

    # One made ready is not seen, and appears finished.
    app.tell('ready 2')
    app.settle()
    app.see('a window that is made ready is not seen', [0, 1])
    for asked in ('maximize on', 'maximize off', 'fullscreen on', 'fullscreen off', 'minimize', 'focus'):
        app.tell(f'2 {asked}')
    app.settle(1)
    app.see('nor whatever is asked of it', [0, 1])
    check(app.focused() == [0], 'and it takes no keyboard')
    app.tell('show 2')
    first.append((2, app.first(2)))
    app.stand(2)
    app.see('then it is', [0, 1, 2])
    finished, took, seen, look = appears(app, 'ready 2', count)
    print(f'     hidden and shown again: a first frame in {middle(took)}; seen in {middle(seen)}, looking every '
          f'{look:.0f} ms')
    check(finished == count, f'a window that was ready appears finished: {finished} of {count}')
    app.tell('drop 2')
    app.settle()
    took = []
    for _ in range(count):
        app.tell('show 2')
        took.append(app.first(2))
        app.settle(.15)
        app.tell('drop 2')
        app.settle(.15)
    print(f'     closed and opened again: a first frame in {middle(took)}')

    # One no longer named goes, nothing more is said of it, and the one behind it takes the keyboard.
    app.tell('show 2')
    app.first(2)
    app.stand(2)
    app.tell('drop 2')
    app.see('one no longer named goes', [0, 1])
    check(not any(line.startswith('2 ') for line in app.settle()), 'and nothing more is said of it')
    check(app.state[0]['focused'] == '1' and app.typed('a').startswith('0 text '), 'the one behind it has the keyboard')
    for _ in range(5):
        app.tell('show 3')
        app.tell('drop 3')
    app.settle()
    app.see('named and let go of in one breath', [0, 1])
    before = app.rest()
    check(before < 5, f'at rest: {before:.2f} ms at work in a second')

    # The system holds the loop for one window, and the other goes on: it is asked for one size after another, and then
    # has something new to show all the time.
    app.click(0)
    late = []

    def during(held):
        sizes, answered = goes_on(app, 1, .7)
        app.tell('1 spin on')
        gaps = app.spins(1)
        app.tell('1 spin off')
        print(f'     with one {held} the other takes {sizes} sizes, each in {answered:.0f} ms at most, and then draws '
              f'{paced(gaps)}', flush=True)
        if max(answered, *gaps) >= LIMIT:
            late.append(held)
    holds(app, 0, during)
    check(not late, 'while the system holds the loop for one window the other goes on' + but(late))
    app.tell('1 size 360 240')
    app.tell('0 size 360 240')
    app.settle()

    # Two that always have something new to show share the thread that draws them.
    app.tell('0 spin on')
    app.tell('1 spin on')
    both = app.pace(0), app.pace(1)
    app.tell('1 size 700 420')
    time.sleep(.3)
    app.bring(1, (20, 60))
    app.settle(.05)
    covered = app.pace(1)
    app.tell('0 minimize')
    time.sleep(1.2)
    minimized = app.pace(1)
    print(f'     frames a second: {both[0]} and {both[1]}; one alone, the other covered {covered}, minimized {minimized}')
    check(min(covered, minimized) * 5 >= min(both) * 4 and min(both) >= 50, 'neither waits for the other')
    app.tell('0 spin off')
    app.tell('1 spin off')
    app.tell('1 size 360 240')
    app.settle()
    app.stand(1)
    app.tell('0 focus')
    app.settle(1)
    app.see('both are where they were', [0, 1])

    # Much at once is shown as soon as one thing is, not a frame for each later.
    presses = int(app.click(0).split()[-1])
    app.settle()
    begin, frames = app.now(), len(app.frames)
    down, up = ({'type': 'btn', 'data': {'down': down, 'button': 'left'}} for down in (True, False))
    for _ in range(30):
        hand.send(down)
        hand.send(up)
    app.until('the last of many presses', lambda line: line == f'0 press {presses + 30}')
    app.settle()
    print(f'     30 presses in a row are shown {app.frames[-1] - begin:.0f} ms after the first began, in '
          f'{len(app.frames) - frames} frames')

    # Presses that never rest in one window, each with something new to show, keep the other from nothing.
    app.tell('1 spin on')
    calm = app.pace(1, 1)

    def press(_):
        hand.send(down)
        hand.send(up)
    restless = Restless(press)
    pace = app.pace(1, 1)
    restless.stop()
    app.tell('1 spin off')
    app.settle()
    check(pace * LIMIT >= 1000, f'while presses never rest in one the other draws {pace} frames a second, {calm} otherwise')

    # One closes in the hand that holds it.
    for how in ('dragged', 'resized', 'held by its close button'):
        if how == 'held by its close button' and app.frameless:
            continue
        app.tell('show 2')
        app.first(2)
        app.stand(2)
        place = {'dragged': app.grip(2), 'resized': app.at(2, (SIZE[0] - 2, SIZE[1] - 2))}.get(how) or app.at(2, (14, -14))
        hand.move(*place, .05)
        hand.button(True)
        if how != 'held by its close button':
            hand.glide((place[0] - 20, place[1] + 20))
        app.tell('drop 2')
        time.sleep(.3)
        app.see(f'one closes while it is {how}', [0, 1])
        hand.button(False)
        app.settle()
        check(app.click(1).startswith('1 press '), 'and the other goes on')
        app.click(0)
        after = app.rest()
        check(after < 5, f'and the loop rests as before: {after:.2f} ms at work in a second')

    # The person closes one only if the application lets it go.
    def dismiss(number):
        if app.frameless:
            app.tell(f'{number} close')
            return
        hand.click(*app.at(number, (14, -14)))
        app.until(f'window {number} is asked', lambda line: line == f'{number} asked')
    if not app.frameless:
        app.tell('keep 1 on')
        dismiss(1)
        app.settle()
        app.see('one that refuses to close stays', [0, 1])
        app.tell('keep 1 off')
        dismiss(1)
    else:
        # The picture of the screen has the pointer in it: it is not to stand on the place that is looked at.
        hand.move(*app.at(0, (20, 100)))
        app.tell('drop 1')
    app.see('and goes when it does not', [0])
    app.settle()
    check(app.click(0).startswith('0 press '), 'the other goes on as before')

    # The application's own Quit asks every window a person can see. The one that lets go is gone. One stays, so nobody
    # asks the one that was made ready and not shown.
    app.tell('show 3')
    first.append((3, app.first(3)))
    app.stand(3)
    app.tell('ready 5')
    app.settle()
    app.tell('keep 0 on')
    begun = len(app.said)
    hand.key('meta_l', 'q')
    app.settle(.6)
    asked = [line for _, line in app.said[begun:] if line.endswith(' asked')]
    check(sorted(asked) == ['0 asked', '3 asked'], f'Command and Q ask every window that is seen: {asked}')
    app.see('one that refuses stays, the others go', [0])
    check(app.status is None, 'and the run is not over')
    app.tell('keep 0 off')

    # The window the run began with closes like any other, and the run ends with its last window.
    app.tell('show 4')
    first.append((4, app.first(4)))
    app.stand(4)
    app.tell('0 close')
    app.see('the first one closes and another stays', [4])
    app.settle()
    check(app.click(4).startswith('4 press '), 'which is pressed')
    check(app.typed('a') == '4 text "a"', 'and typed in')
    check(app.status is None, 'the run is not over')
    hand.key('meta_l', 'q')
    app.ended()
    print('ok   it ends as its last window is closed', flush=True)
    opened = [line for _, line in app.errors if line.startswith('adapter ')]
    renderer = [line for _, line in app.said if line.startswith('renderer')]
    print('    ', '; '.join(renderer), '; devices opened:', len(opened))
    check(len(opened) == (app.words[0] != 'software') and len(renderer) == 1, 'all windows were drawn on one device')
    print('     first frames, in milliseconds:', ' '.join(f'{number}:{took:.1f}' for number, took in first))


def leaks(app, count):
    """Opens and closes windows in each way there is, and requires that nothing of them is left."""
    app.first(0)
    app.settle()

    def round_trip(times):
        for turn in range(times):
            app.tell('show 1')
            app.first(1)
            app.tell('ready 2')
            app.tell('0 focus')
            app.settle(.1)
            if turn % 2:
                app.tell('ready 1')
                app.settle(.1)
            app.tell('drop 1')
            app.tell('drop 2')
            app.settle(.1)
    # What the system keeps for good it has by now.
    round_trip(2)
    time.sleep(1.5)
    before = app.alive()
    round_trip(count)
    time.sleep(1.5)
    after = app.alive()
    print('     alive before:', {name: value for name, value in before.items() if value})
    print(f'     after {2 * count} windows more:', {name: value for name, value in after.items() if value})
    # The block that was freed last is still counted as one in use, and a timer or two of the system's own come and go,
    # whatever is opened. Of nothing else may there be more than before.
    spare = {'NSTimer': 2, 'NSWindow': 1, 'XenView': 1}
    grown = {name: after[name] - before[name] for name in KINDS}
    left = {name: more for name, more in grown.items() if more > spare.get(name, 0)}
    check(max(before['XenView'], before['NSWindow']) <= 2 and not left,
          f'windows that closed leave nothing behind {left}')
    app.tell('0 close')
    app.ended()


def lost(app):
    """Windows whose device goes with a frame of one of them."""
    app.first(0)
    app.stand(0)
    app.tell('show 1')
    app.first(1)
    app.stand(1)
    app.tell('ready 2')
    app.settle()
    app.tell('0 spin on')
    app.tell('1 spin on')
    app.until('the renderer after the device was lost', lambda line: line.startswith('renderer'))
    print('     after the device was lost:', app.pace(0, 1), 'and', app.pace(1, 1), 'frames a second')
    app.tell('0 spin off')
    app.tell('1 spin off')
    app.tell('show 2')
    app.first(2)
    app.stand(2)
    app.see('windows whose device was lost are seen', [0, 1, 2])
    for number in (0, 1, 2):
        check(app.click(number).startswith(f'{number} press ') and app.typed('a') == f'{number} text "a"',
              f'window {number} is heard')
    app.settle()
    opened = [line for _, line in app.errors if line.startswith('adapter ')]
    check(len(opened) == 2, 'one device took the place of the one lost')
    for number in (1, 2):
        app.tell(f'drop {number}')
    app.tell('0 close')
    app.ended()


def dark(app):
    """The person chooses how programs look while a window is open: it is told, and the frame the system draws goes with it."""
    app.first(0)
    app.stand(0)
    before = app.ask('dark')[1]
    check(app.state[0]['dark'] == before, f'a window is told at first what the person chose: {before}')
    seen = {}
    try:
        for chosen in ('1', '0') if before == '0' else ('0', '1'):
            app.ask(f'dark {chosen}')
            app.until(f'told that it is {chosen}', lambda line: line.startswith('0 state ') and f' dark={chosen} ' in line)
            app.settle(1)
            title = app.colour(app.at(0, (SIZE[0] - 20, -BAR // 2)))
            seen[chosen] = max(title >> shift & 255 for shift in (16, 8, 0))
    finally:
        app.ask(f'dark {before}')
    if not app.frameless:
        check(seen['1'] < 100 and seen['0'] > 180, f'its frame is as bright: {seen}')
    app.settle()
    app.tell('0 close')
    app.ended()


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('binary')
    arguments.add_argument('words', nargs='+', help='software, metal or vulkan, and frameless')
    arguments.add_argument('--times', type=int, default=10, help='how often a window is shown again to see it appear')
    arguments.add_argument('--parts', default='alone,several,leaks,dark,lost')
    arguments.add_argument('--against', help='an older build of the same example in the guest')
    arguments.add_argument('--rounds', type=int, default=5, help='how often each of the two builds runs')
    given = arguments.parse_args()
    awake()
    failed = []
    parts = {
        'alone': (alone, ''),
        'several': (lambda app: several(app, given.times), ''),
        'leaks': (lambda app: leaks(app, given.times), ''),
        'dark': (dark, ''),
        'lost': (lost, 'XEN_LOSE_DEVICE=60'),
    }
    with probe() as eye, closing(Hand()) as hand:
        if given.against:
            builds = {'before': given.against, 'after': given.binary}
            compare(lambda side: App(eye, hand, builds[side], given.words), given.rounds)
            return
        for name in given.parts.split(','):
            if name == 'lost' and given.words[0] == 'software':
                continue
            print(f'---- {name}: {" ".join(given.words)}', flush=True)
            act, environment = parts[name]
            app = App(eye, hand, given.binary, given.words, environment)
            try:
                act(app)
            except Failed as error:
                print('FAILED', error, flush=True)
                failed.append(name)
            finally:
                hand.send({'type': 'btn', 'data': {'down': False, 'button': 'left'}})
                app.close()
    if failed:
        sys.exit(f'FAILED: {", ".join(failed)}')
    print('windows: every window answered for itself')


if __name__ == '__main__':
    main()
