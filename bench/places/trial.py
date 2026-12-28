"""A whole program, tried in a private desktop by what is said to it from a shell.

    python3 -B places open mutter [FILE]                          opens the desktop, runs FILE in it, and listens
    python3 -B places say mutter 'click(90, 40); picture("menu")'
    python3 -B places end mutter

`open` stays until it is told to end, or until nobody said anything for a while. What it is told is Python, with the
names of `Trial` and of its place, and with what FILE defined: that is where a project keeps how its programs are
started. What a line gives back is printed. Logs and pictures lie in `target/places/mutter`.

What runs here has a home directory, a `/tmp`, a session bus and a system bus of its own. It sees the processes of this
desktop and no others, so nothing it ends or asks can be the person's. It has a network where nobody else is: two programs
of one desktop find each other there, and no device of the person hears of them.
"""

import argparse
import ast
import contextlib
import inspect
import io
import os
import re
import signal
import socket
import subprocess as sp
import sys
import time
import traceback
from pathlib import Path

import places
from places import GUARD, ended, portal, wait_for

# Says that this runs where nobody else is already.
APART = 'PLACES_APART'
# Of their compositors a container is made, and none can be made in there.
CONTAINED = 'kwin', 'labwc', 'niri', 'cosmic'
# A network card that leads nowhere. Nothing that is started later may change it.
NETWORK = ('ip link add here type dummy && ip address add 10.90.0.1/24 dev here && ip link set here up multicast on && '
           'ip route add 224.0.0.0/4 dev here && exec setpriv --inh-caps=-all --ambient-caps=-all "$@"')


def apart(asked):
    """Runs this again where none of the machine's processes is, nor its network, its session and its `/tmp`."""
    asked.logs.mkdir(parents=True, exist_ok=True)
    seen = [str(path.resolve()) for path in (Path.cwd(), asked.logs, asked.file) if path]
    args = ['bwrap', '--dev-bind', '/', '/', '--proc', '/proc', '--perms', '1777', '--tmpfs', '/tmp', '--perms', '0700',
            '--tmpfs', f'/run/user/{os.getuid()}', *(word for path in seen for word in ('--bind', path, path)),
            '--chdir', seen[0], '--setenv', APART, '1', '--unshare-pid', '--die-with-parent']
    if not asked.net:
        args += ['--unshare-net', '--cap-add', 'CAP_NET_ADMIN', 'sh', '-c', NETWORK, 'sh']
    child = sp.Popen([*args, sys.executable, '-B', *sys.argv], start_new_session=True)

    def leave(*_):
        # It takes everything along once it is told to end, and may not be open yet.
        for _ in range(300):
            if child.poll() is not None or told(asked.logs, 'end') is not None:
                return
            time.sleep(.1)
        child.kill()
    for one in signal.SIGTERM, signal.SIGINT, signal.SIGHUP:
        signal.signal(one, leave)
    return child.wait()


class Trial:
    """What a person has besides a pointer and a keyboard: programs to start, a look at the screen, and settings."""

    def __init__(self, place, held):
        self.place, self.held, self.env, self.logs = place, held, place.env, place.logs.resolve()
        self.home = Path(place.env['HOME'])
        self.programs, self.heard, self.looks = {}, {}, 0
        held.callback(lambda: [self.stop(name) for name in reversed(self.programs)])

    def command(self, program, *args):
        # A program of the project is named from where this was started, and runs in its own home.
        named = Path(program).resolve() if '/' in str(program) else program
        return [*GUARD, str(named), *map(str, args)]

    def start(self, name, program, *args, **more):
        """Starts a program, which runs until `stop(name)` or the end; `more` is added to its environment."""
        assert name not in self.programs or self.programs[name].poll() is not None, f'{name} runs already'
        with (self.logs / f'{name}.log').open('ab') as log:
            process = sp.Popen(self.command(program, *args), env=dict(self.env, **more), cwd=self.home, stdin=sp.PIPE,
                               stdout=log, stderr=sp.STDOUT, text=True, bufsize=1)
        self.programs[name] = process
        return process

    def stop(self, name):
        """Ends a program, and gives what it ended with."""
        return ended(self.programs[name])

    def run(self, program, *args, timeout=30, **more):
        """Runs a program to its end, and gives what it said."""
        done = sp.run(self.command(program, *args), env=dict(self.env, **more), cwd=self.home, capture_output=True,
                      text=True, timeout=timeout)
        return (done.stdout + done.stderr).strip() + (f'\nended with {done.returncode}' if done.returncode else '')

    def tell(self, name, line):
        """Writes a line to a program."""
        self.programs[name].stdin.write(line + '\n')

    def said(self, name):
        """What a program said since this was asked last."""
        words = (self.logs / f'{name}.log').read_text(errors='replace')
        before, self.heard[name] = self.heard.get(name, 0), len(words)
        return words[before:].strip()

    def number(self, of):
        if isinstance(of, int):
            return of
        assert self.programs[of].poll() is None, f'{of} ended with {self.programs[of].returncode}'
        return self.programs[of].pid

    def children(self, of):
        """What a program started, as numbers and commands."""
        listed = sp.run(['pgrep', '-P', str(self.number(of)), '-a'], capture_output=True, text=True).stdout
        return [(int(line.split()[0]), line.partition(' ')[2]) for line in listed.splitlines()]

    def picture(self, name):
        """Writes what the screen shows into a file, and gives its path."""
        self.looks += 1
        path = self.logs / f'{self.looks:02}-{name}.png'
        self.place.eye(path)
        return path

    def seen(self, name, seconds, act):
        self.looks += 1
        folder = self.logs / f'{self.looks:02}-{name}'
        folder.mkdir()
        self.place.watch(seconds, folder, act)
        return sorted(folder.glob('*.png'), key=lambda path: int(path.stem))

    def frames(self, seconds=2):
        """How often the screen changed in that time."""
        return len(self.seen('frames', seconds, lambda: None)) - 1

    def first(self, name, program, *args, seconds=5, **more):
        """Starts a program, and gives after how many milliseconds a person saw something of it."""
        from PIL import Image, ImageChops
        begun = []
        # What was there before may still be on its way out: a picture waits until nothing changes.
        self.picture('before')

        def act():
            begun.append(time.monotonic_ns())
            self.start(name, program, *args, **more)
        empty, *shown = self.seen(name, seconds, act)
        with Image.open(empty) as before:
            for path in shown:
                with Image.open(path) as now:
                    if ImageChops.difference(before, now).getbbox():
                        return round((int(path.stem) - begun[0]) / 1e6, 1)
        raise AssertionError(f'nothing of {name} was seen in {seconds} s')

    def usage(self, of):
        own = Path(f'/proc/{self.number(of)}')
        spent = own.joinpath('stat').read_text().rsplit(')', 1)[1].split()[11:13]
        woken = 0
        for thread in own.glob('task/*/status'):
            with contextlib.suppress(OSError):
                woken += int(re.search(r'\nvoluntary_ctxt_switches:\s+(\d+)', thread.read_text())[1])
        memory = {key: int(size) // 1024 for key, size in
                  re.findall(r'(RssAnon|VmRSS):\s+(\d+)', own.joinpath('status').read_text())}
        return sum(map(int, spent)) / os.sysconf('SC_CLK_TCK'), woken, memory

    def rest(self, of, seconds=10):
        """What a program takes while nothing happens, by its name or number."""
        spent, woken, _ = self.usage(of)
        time.sleep(seconds)
        after, turns, memory = self.usage(of)
        return (f'{seconds} s at rest: {after - spent:.2f} s of a processor, woken {turns - woken} times, '
                f'{memory["RssAnon"]} MB of its own, {memory["VmRSS"]} MB in all')

    def settings(self):
        """From here on programs hear of the person's settings, as on GNOME; see `choose`."""
        self.held.enter_context(portal.opened(self.place))

    def notices(self):
        """From here on GNOME Shell shows what programs tell a person. On the other desktops nobody does."""
        self.choose(('org.gnome.desktop.notifications', 'show-banners'), 'true')
        teller = self.start('notices', 'gjs', '-m', '/usr/share/gnome-shell/org.gnome.Shell.Notifications')
        wait_for('who shows them', lambda: portal.owned(self.place, 'org.freedesktop.Notifications'), teller)

    def choose(self, setting, value):
        """Changes a setting: `choose(SCHEME, 'prefer-dark')`."""
        portal.choose(self.place, setting, value)


def world(place, trial):
    """The names that what is said can use."""
    own = {name: getattr(thing, name) for thing in (place, trial) for name in dir(thing) if not name.startswith('_')}
    said = {name: value for name, value in own.items() if callable(value)}
    given = {name: getattr(places, name) for name in ('LEFT', 'RIGHT', 'MIDDLE', 'BACK', 'FORWARD', 'KEYS')}
    return {**given, **said, 'SCHEME': portal.SCHEME, 'BUTTONS': portal.BUTTONS, 'Path': Path, 'sleep': time.sleep,
            'wait_for': wait_for, 'place': place, 'trial': trial, 'env': trial.env, 'home': trial.home, 'logs': trial.logs}


def listed():
    """What can be said, one to a line, for whoever asks for help."""
    for of in places.Place, Trial:
        for name, does in vars(of).items():
            if callable(does) and not name.startswith('_'):
                takes = str(inspect.signature(does)).replace('(self, ', '(').replace('(self)', '()')
                yield f'  {name}{takes}' + (f': {" ".join(does.__doc__.split())}' if does.__doc__ else '')


def obey(words, names):
    """Does what is said, and gives whether it could be done and what was printed."""
    out, good = io.StringIO(), True
    with contextlib.redirect_stdout(out):
        try:
            for one in ast.parse(words).body:
                if isinstance(one, ast.Expr):
                    value = eval(compile(ast.Expression(one.value), 'said', 'eval'), names)
                    if value is not None and not isinstance(value, sp.Popen):
                        print(value)
                else:
                    exec(compile(ast.Module([one], []), 'said', 'exec'), names)
        except Exception:
            good = False
            traceback.print_exc(file=out)
    return good, out.getvalue()


def listen(door, names, patience):
    """Obeys until it is told to end. Who told it so is held on to, and learns by that when everything is gone."""
    while True:
        door.settimeout(patience * 60)
        try:
            line, _ = door.accept()
        except TimeoutError:
            return print(f'nobody said anything for {patience} minutes', flush=True)
        line.settimeout(None)
        words = line.makefile().read()
        if words.strip() == 'end':
            return line
        with line, contextlib.suppress(BrokenPipeError):
            good, said = obey(words, names)
            line.sendall(f'{"done" if good else "failed"}\n{said}'.encode())


def opened(asked):
    """Opens the desktop that is asked for, and stays as long as it does."""
    logs = asked.logs
    door = logs / 'door'
    if APART not in os.environ and not asked.machine:
        if asked.kind.partition('-')[0] in CONTAINED:
            sys.exit(f'{asked.kind} runs in a container, and what is started beside it sees the processes and the network '
                     'of the machine: say --machine if that is meant')
        if told(logs, '') is not None:
            sys.exit(f'{logs} is open already')
        return apart(asked)
    logs.mkdir(parents=True, exist_ok=True)
    door.unlink(missing_ok=True)
    options = {name: value for name in ('screen', 'scale', 'extensions') if (value := getattr(asked, name))}
    with places.open(asked.kind, logs, **options) as place, contextlib.ExitStack() as held:
        address = held.enter_context(place.session())
        # The services of the machine are none of a trial's business, unless FILE says so.
        place.env['DBUS_SYSTEM_BUS_ADDRESS'] = address
        names = world(place, Trial(place, held))
        if asked.file:
            exec(compile(asked.file.read_text(), str(asked.file), 'exec'), names)
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(door))
            held.callback(door.unlink)
            listener.listen()
            print(f'{logs} is open', flush=True)
            whoever = listen(listener, names, asked.patience)
    if whoever:
        whoever.close()


def told(logs, words):
    """Says something to an open desktop, and gives the answer: nothing if it is not open."""
    with socket.socket(socket.AF_UNIX) as line:
        try:
            line.connect(str(logs / 'door'))
        except OSError:
            return None
        line.sendall(words.encode())
        line.shutdown(socket.SHUT_WR)
        return line.makefile().read()


def say(logs, words):
    answer = told(logs, words)
    if answer is None:
        sys.exit(f'{logs} is not open')
    done, _, said = answer.partition('\n')
    print(said, end='')
    return done != ('' if words == 'end' else 'done')


def main():
    plain = argparse.RawDescriptionHelpFormatter
    parser = argparse.ArgumentParser(prog='places', description=__doc__, formatter_class=plain,
                                     epilog='what can be said:\n' + '\n'.join(listed()))
    parser.add_argument('--logs', type=Path, help='another folder than target/places/KIND, for a second one of that kind')
    does = parser.add_subparsers(dest='what', required=True)
    begin = does.add_parser('open', help=places.open.__doc__)
    begin.add_argument('kind')
    begin.add_argument('file', type=Path, nargs='?')
    begin.add_argument('--screen', type=lambda size: tuple(map(int, size.split('x'))), help='its size, 1920x1080')
    begin.add_argument('--scale', type=float, help='the scale of its screen, where it has one: mutter and shell')
    begin.add_argument('--extension', type=Path, action='append', dest='extensions', help='a folder GNOME Shell loads')
    begin.add_argument('--net', action='store_true', help='leaves the programs the network of the machine')
    begin.add_argument('--machine', action='store_true', help='leaves them its processes too: for ' + ', '.join(CONTAINED))
    begin.add_argument('--patience', type=int, default=30, help='minutes without a word after which it ends')
    tell = does.add_parser('say', help='what is done there, or it is read from the input')
    tell.add_argument('kind')
    tell.add_argument('words', nargs='?')
    does.add_parser('end').add_argument('kind')
    asked = parser.parse_args()
    asked.logs = asked.logs or Path('target/places') / asked.kind
    if asked.what == 'open':
        return opened(asked)
    return say(asked.logs, 'end' if asked.what == 'end' else asked.words or sys.stdin.read())
