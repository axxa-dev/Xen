"""Whether macOS takes a password as one where the `fields` example asks for it: on a keyboard with Latin letters, and with
no other program hearing the keys for as long as its window has them.

usage: python3 bench/macos/fields.py FIELDS_IN_GUEST [software|metal|vulkan]

It needs what `bench/macos/windows.py` needs, and is told of it in the same way. The person's keyboard has a layout with
other letters while this runs, and the one it had when it ends.
"""
import argparse
import json
import re
import sys
import time
from contextlib import closing

import windows
from windows import BAR, App, Failed, Hand, awake, check, guest, probe

TEXT, PASSWORD, TERMINAL, ASKS = range(4)
ROWS = 'text', 'password', 'terminal'
# Its key for `f` writes the first letter of the alphabet.
OTHER, LETTER = 'com.apple.keylayout.Russian', '\N{CYRILLIC SMALL LETTER A}'


class Fields:
    def __init__(self, app):
        self.app, self.said = app, [''] * len(ROWS)
        deadline = time.monotonic() + 20
        while not (place := self.place()):
            if time.monotonic() > deadline:
                raise Failed('the window is not on the screen')
            time.sleep(.1)
        self.x, self.y = place
        app.settle()

    def place(self):
        for one in json.loads(self.app.ask('windows')[1]):
            if one['title'] == 'Fields':
                return one['at'][:2]
        return None

    def press(self, row):
        self.app.hand.click(int(self.x + 40), int(self.y + BAR + 25 + 40 * row))
        self.app.settle(.3)

    def types(self, row, letter):
        """Types the key, and requires that the row has this letter more."""
        self.said[row] += letter
        line = f'{ROWS[row]}\t{self.said[row]}'
        self.app.hand.key('f')
        # The end of a line is not told, so neither is that nothing is being composed.
        self.app.until(f'{line!r}', lambda said: said.rstrip() == line)

    def typed_with(self):
        return self.app.ask('typed')[1]

    def guarded(self):
        """The process that keeps the keys from all others, if one does."""
        found = re.search(r'SecureInputPID"=(\d+)', guest('ioreg -n Root -d1 | grep SecureInputPID'))
        return int(found[1]) if found else None

    def takes(self, row, secret):
        """Types into a row that is or is not for a password."""
        self.types(row, 'f' if secret else LETTER)
        layout, guard = self.typed_with(), self.guarded()
        check(layout != OTHER if secret else layout == OTHER, f'{ROWS[row]}: typed with {layout}')
        check(guard == (self.app.pid if secret else None),
              f'{ROWS[row]}: {"nobody else hears" if secret else "everybody may hear"} the keys')


def scenario(fields):
    app = fields.app
    fields.press(TEXT)
    chosen = app.ask(f'typed {OTHER}')[1]
    if chosen != OTHER:
        raise Failed(f'the layout {OTHER} cannot be had: {chosen}')
    fields.takes(TEXT, False)
    fields.press(PASSWORD)
    fields.takes(PASSWORD, True)
    fields.press(TEXT)
    fields.takes(TEXT, False)

    # A row that asks for a password while it is written in.
    fields.press(TERMINAL)
    fields.takes(TERMINAL, False)
    fields.press(ASKS)
    fields.takes(TERMINAL, True)
    fields.press(ASKS)
    fields.takes(TERMINAL, False)

    # Another program has the keyboard, which may ask for one as well.
    fields.press(PASSWORD)
    check(fields.guarded() == app.pid, 'a password is written in again')
    # By the person's own hand: while the keys are kept the system brings no program to the front for another.
    app.hand.key('meta_l', 'tab')
    time.sleep(1.5)
    check(fields.guarded() is None, 'another program in front hears its keys')
    app.hand.key('meta_l', 'tab')
    time.sleep(1.5)
    check(fields.guarded() == app.pid, 'and none does once the window is back')
    fields.takes(PASSWORD, True)

    # A letter of two keys is composed between them, also after all that.
    fields.press(TEXT)
    app.ask('typed com.apple.keylayout.US')
    for keys, letter, composed in (('alt', 'e'), '\N{ACUTE ACCENT}', True), (('e',), '\N{LATIN SMALL LETTER E WITH ACUTE}', False):
        app.hand.key(*keys)
        line = f'text\t{fields.said[TEXT]}{letter}' + (f'\t{letter}' if composed else '')
        app.until(repr(line), lambda said, line=line: said.rstrip() == line)
    print('ok   text: an accent and its letter are one', flush=True)


def main():
    arguments = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    arguments.add_argument('binary', help='the example in the guest')
    arguments.add_argument('backend', nargs='?', default='software')
    asked = arguments.parse_args()
    awake()
    with probe() as eye, closing(Hand()) as hand, closing(App(eye, hand, asked.binary, [asked.backend])) as app:
        before = app.ask('typed')[1]
        try:
            scenario(Fields(app))
        except windows.Failed as failure:
            print(f'FAILED {failure}')
            return 1
        finally:
            app.ask(f'typed {before}')
    # A program that ends in such a field lets everybody hear again.
    left = guest('ioreg -n Root -d1 | grep -c SecureInputPID')
    print('fields: a password is typed as one' if left == '0' else 'FAILED the keys are still kept from others')
    return int(left != '0')


if __name__ == '__main__':
    sys.exit(main())
