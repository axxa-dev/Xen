"""Open files with the `windows` example as a person does (D-0065); run on macOS where somebody is signed in.

usage: python3 bench/macos/opened.py PATH/TO/windows

It puts the example into a bundle that names a kind of document, has the system open files of that kind with it, which is
what a file manager asks for, and reads on its standard output what it was told: as it is started for a file, while it
runs, by the kind of the file alone, without a window, and with an address that names none.
"""
import os
import plistlib
import shutil
import subprocess as sp
import sys
import tempfile
import time
import unicodedata
from pathlib import Path

KIND = 'xen-opened'
REGISTER = ('/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/'
            'lsregister')
BUNDLE = {
    'CFBundleIdentifier': 'dev.xen.opened', 'CFBundleName': 'Opened', 'CFBundleExecutable': 'start',
    'CFBundlePackageType': 'APPL', 'CFBundleVersion': '1', 'NSHighResolutionCapable': True,
    'CFBundleDocumentTypes': [{'CFBundleTypeName': 'Opened', 'CFBundleTypeExtensions': [KIND],
                               'CFBundleTypeRole': 'Viewer', 'LSHandlerRank': 'Owner'}],
    'CFBundleURLTypes': [{'CFBundleURLName': 'Opened', 'CFBundleURLSchemes': [KIND]}],
}


class Bundle:
    """The example in a bundle: started by the system, told on its standard input and read on its standard output."""

    def __init__(self, home, program):
        self.home, self.app, self.said = home, home / 'Opened.app', 0
        self.input, self.out, self.pipe = None, home / 'out', home / 'in'
        self.program = self.app / 'Contents' / 'MacOS' / 'windows'
        self.program.parent.mkdir(parents=True)
        shutil.copy(program, self.program)
        # What the system starts has no standard input that can be written to.
        start = self.program.with_name('start')
        start.write_text(f'#!/bin/sh\necho $# > "{home}/arguments"\n'
                         f'exec "{self.program}" software < "{self.pipe}" > "{self.out}" 2> "{home}/log"\n')
        start.chmod(0o755)
        (self.app / 'Contents' / 'Info.plist').write_bytes(plistlib.dumps(BUNDLE))
        sp.run([REGISTER, '-f', self.app], check=True)

    def start(self, *what):
        """Has the system start it, for files or for none. A word waits for it on its standard input: it is woken as soon
        as it runs, before the system says what it was started for."""
        self.said = 0
        self.out.write_text('')
        os.mkfifo(self.pipe)
        # Both ends, so that neither side waits for the other.
        self.input = os.open(self.pipe, os.O_RDWR)
        self.tell('stay off')
        self.open('-a', self.app, *what)

    def open(self, *what):
        done = sp.run(['open', *map(str, what)], capture_output=True, text=True, timeout=20)
        assert done.returncode == 0, f'open: {done.stderr.strip()[:300]}'

    def tell(self, *lines):
        os.write(self.input, ''.join(f'{line}\n' for line in lines).encode())

    def lines(self):
        """What was said since it was looked at last."""
        # The system takes the letters of a name apart from their accents, which is the same name to it.
        lines = unicodedata.normalize('NFC', self.out.read_text()).splitlines()
        new, self.said = lines[self.said:], len(lines)
        return new

    def until(self, what, *wanted, timeout=15):
        """Waits until all of this was said, in any order, and returns what was said meanwhile."""
        deadline, seen = time.monotonic() + timeout, []
        while True:
            seen += self.lines()
            if all(any(line.startswith(one) for line in seen) for one in wanted):
                return seen
            assert time.monotonic() < deadline, f'{what}: it said {seen[-6:]}, and not {wanted}'
            time.sleep(.05)

    def end(self):
        self.tell('stay off', *(f'drop {number}' for number in range(9)))
        deadline = time.monotonic() + 10
        while sp.run(['pgrep', '-f', self.app / 'Contents'], stdout=sp.DEVNULL).returncode == 0:
            assert time.monotonic() < deadline, 'it does not end'
            time.sleep(.1)
        os.close(self.input)
        self.pipe.unlink()


def opened(*files):
    return 'opened ' + '|'.join(map(str, files))


def scenario(bundle):
    # Names that mean something in an address.
    files = [bundle.home / f'{name}.{KIND}' for name in ('a file #1 100%', 'twø & três?', 'third')]
    for file in files:
        file.write_text(file.name)
    one, two, three = files

    for _ in range(5):
        bundle.start(one)
        said = bundle.until('started for a file', opened(one), '1 first')
        time.sleep(.5)
        said += bundle.lines()
        assert said.count(opened(one)) == 1, said
        assert not any(line.startswith('0 ') for line in said), f'told after its windows were asked for: {said}'
        assert (bundle.home / 'arguments').read_text().strip() == '0', 'the file is among its arguments as well'
        bundle.end()
    print('started for a file, five times: told once, and no other window opens', flush=True)
    bundle.start(one)
    bundle.until('started once more', '1 first')
    bundle.open('-a', bundle.app, two, three)
    bundle.until('two while it runs', opened(two, three), '2 first', '3 first')
    print('two files while it runs: told together', flush=True)
    bundle.open(one)
    bundle.until('by its kind', opened(one), '4 first')
    print('a file by its kind alone: the same', flush=True)
    bundle.open(f'{KIND}:nothing')
    time.sleep(1.5)
    said = bundle.lines()
    assert not any(line.startswith('opened') for line in said), said
    print('an address that names no file: nothing', flush=True)

    bundle.tell('stay on', *(f'drop {number}' for number in range(5)))
    time.sleep(1.5)
    bundle.lines()
    bundle.open('-a', bundle.app, two)
    bundle.until('without a window', opened(two), '1 first')
    print('without a window: told, and there is one', flush=True)
    bundle.end()

    bundle.start()
    said = bundle.until('started for nothing', '0 first')
    time.sleep(1.5)
    said += bundle.lines()
    assert not any(line.startswith('opened') for line in said), said
    print('started for nothing: nothing', flush=True)
    bundle.end()

    # Who starts it by itself names files among its arguments, as on the other systems: they are not told a second time.
    (bundle.home / 'software').write_text('a file by the name of the renderer')
    with sp.Popen([bundle.program, 'software'], cwd=bundle.home, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.DEVNULL,
                  text=True) as process:
        time.sleep(4)
        said = process.communicate('drop 0\ndrop 1\n', timeout=10)[0].splitlines()
    assert any(line.startswith('0 first') for line in said), said
    assert not any(line.startswith('opened') for line in said), said
    print('started with a file as its argument: nothing', flush=True)


def main():
    # The system does not look for the application of a kind among what lies with the temporary files.
    home = Path(tempfile.mkdtemp(prefix='xen-opened-', dir=Path.home())).resolve()
    bundle = None
    try:
        bundle = Bundle(home, Path(sys.argv[1]))
        scenario(bundle)
        print('as expected')
    except AssertionError as error:
        print(f'NOT AS EXPECTED: {error}')
        return 1
    finally:
        if bundle:
            sp.run(['pkill', '-f', bundle.app / 'Contents'])
            sp.run([REGISTER, '-u', bundle.app])
        shutil.rmtree(home)
    return 0


if __name__ == '__main__':
    sys.exit(main())
