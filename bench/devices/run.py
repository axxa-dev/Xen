"""A pen, a mouse and a screen that feels fingers on a whole Linux desktop: see docs/development.md.

run.py image
run.py gnome|labwc wayland|x11 PROGRAM [software|gl|vulkan]

A device of the kernel reaches every desktop on the computer it is made on. So the desktop, the devices and the program are
in a guest that is thrown away: `image` makes its disk once, with podman, and every run starts it, works the example
`pointers` with devices as real ones are, and judges what that said. PROGRAM is its binary, built for this computer."""
import argparse
import json
import os
import re
import shlex
import shutil
import socket
import subprocess as sp
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORK = HERE.parents[1] / 'target/devices'
SHARE = WORK / 'share'
IMAGE = 'localhost/xen-devices'

# What the program has to say in each step of `work.py`, in this order and with anything in between.
WORKED = {
    'the pen comes over the control and moves':
        ['Plain Hover { phase: Enter', 'lit Some(Plain)', 'Plain Hover { phase: Move'],
    'the pen goes to the region that takes every button': ['Plain Hover { phase: Leave', 'lit None'],
    'the right button of the pen on the control': ['Plain Secondary'],
    'the right button of the pen on the region that takes every button':
        ['Every Button Secondary Down x1', 'Every Button Secondary Up x1'],
    'the middle button of the pen there': ['Every Button Middle Down x1', 'Every Button Middle Up x1'],
    'the tip twice on the control': ['down Pen', 'Plain Press', 'down Pen', 'Plain Press'],
    'the tip twice on the region that takes every button':
        ['Every Button Primary Down x1', 'Every Button Primary Up x1', 'Every Button Primary Down x2',
         'Every Button Primary Up x2'],
    'the tip drags the list': ['down Pen'] + ['List Scroll(Pixels('] * 4,
    'the tip drags the last part': ['Drag Drag Start Pen', 'Drag Drag Move Pen', 'Drag Drag End Pen'],
    'a notch of the mouse over the list, where the pen is': ['List Scroll(Lines(1.0))'],
    'the tip presses the list, and the wheel turns without a move of the mouse': ['down Pen', 'List Scroll(Lines(1.0))'],
    'the pen goes back to the control': ['Plain Hover { phase: Enter'],
    'the pen goes out of reach': ['Plain Hover { phase: Leave'],
    'a finger taps the control': ['touch', 'down Touch', 'Plain Press'],
    'a finger drags the list': ['touch', 'down Touch'] + ['List Scroll(Pixels('] * 4,
    'two fingers': ['touch', 'touch', 'Drag Drag End Touch'],
}
CARRIED = {
    f'{what} carries from the last part to the control':
        ['begins to carry', 'Every Carry { phase: Over', 'Plain Carry { phase: Drop', 'carry ended Taken']
    for what in ('the tip', 'the mouse', 'a finger')
}


# A desktop of wlroots lets only a mouse begin a drag. What a pen or a finger begins to carry there is over at once.
REFUSED = {
    'the tip carries from the last part to the control': ['begins to carry', 'carry ended Cancelled'],
    'a finger carries from the last part to the control': ['begins to carry', 'carry ended Cancelled'],
}


def image():
    sp.run(['podman', 'build', '-t', IMAGE, str(HERE)], check=True)
    # In the user's own namespace the files are root's, as they have to be on the disk.
    make = f'''m=$(podman image mount {IMAGE}) &&
        cp "$m/boot/devices-vmlinuz" vmlinuz && cp "$m/boot/devices-initramfs.img" initramfs.img &&
        chmod 644 vmlinuz initramfs.img && rm -f guest.img && mke2fs -q -t ext4 -d "$m" guest.img 5G &&
        podman image unmount {IMAGE}'''
    sp.run(['podman', 'unshare', 'sh', '-c', make], cwd=WORK, check=True)


def ask(talk, name, **words):
    talk.write(json.dumps({'execute': name, 'arguments': words}) + '\n')
    talk.flush()
    while True:
        said = json.loads(talk.readline())
        if 'return' in said or 'error' in said:
            return said


def guest(desktop, way, program, words):
    """Starts the guest and waits until it is done with the program or has had its time."""
    shutil.rmtree(SHARE, ignore_errors=True)
    SHARE.mkdir()
    for file in (HERE / 'guest.sh', HERE / 'work.py'):
        shutil.copy(file, SHARE)
    shutil.copy(program, SHARE / 'pointers')
    what = dict(DESKTOP=desktop, WAY=way, WORDS=' '.join(words))
    (SHARE / 'what').write_text(''.join(f'{name}={shlex.quote(value)}\n' for name, value in what.items()))
    control = WORK / 'control'
    control.unlink(missing_ok=True)
    # Only that target: the other one starts the login screen of GNOME, which takes the console.
    line = 'root=/dev/vda rw console=ttyS0 selinux=0 systemd.show_status=0 systemd.unit=multi-user.target'
    machine = sp.Popen(
        ['qemu-system-x86_64', '-enable-kvm', '-cpu', 'host', '-smp', '4', '-m', '4096', '-kernel', 'vmlinuz',
         '-initrd', 'initramfs.img', '-append', line, '-drive', 'file=guest.img,if=virtio,format=raw,snapshot=on',
         '-nic', 'none', '-virtfs', f'local,path={SHARE},mount_tag=share,security_model=none',
         '-vga', 'none', '-device', 'virtio-gpu-pci,xres=1280,yres=800', '-display', 'none',
         '-serial', 'file:serial.log', '-qmp', f'unix:{control},server,nowait'], cwd=WORK)
    try:
        until, shown = time.monotonic() + 240, False
        while not control.exists():
            if machine.poll() is not None or time.monotonic() > until:
                raise SystemExit('the guest does not start')
            time.sleep(.2)
        with socket.socket(socket.AF_UNIX) as end:
            end.connect(str(control))
            talk = end.makefile('rw')
            talk.readline()
            ask(talk, 'qmp_capabilities')
            while machine.poll() is None and time.monotonic() < until and not (SHARE / 'finished').exists():
                if not shown and (SHARE / 'show').exists():
                    shown = True
                    ask(talk, 'screendump', filename=str(WORK / f'{desktop}-{way}.png'), format='png')
                time.sleep(.3)
        machine.wait(20)
    except sp.TimeoutExpired:
        pass
    finally:
        machine.kill()
        machine.wait()
    if not (SHARE / 'finished').exists():
        raise SystemExit(f'the guest did not come to its end: {WORK / "serial.log"}')


def judge(said, steps, way):
    """Every step of the log against what is to be heard in it. Returns whether all of it was."""
    parts = re.split(r'^--- (.+)$', said, flags=re.M)[1:]
    done = dict(zip(parts[::2], parts[1::2]))
    good = True
    for step, wanted in steps.items():
        if way == 'x11' and step == 'the pen goes out of reach':
            wanted = []  # The one pointer of an X server stays where the pen left it.
        wanted = list(wanted) if step in done else ['the step itself']
        heard = [line for line in done.get(step, '').splitlines() if line and not line.startswith('frame')]
        for line in heard:
            if wanted and line.startswith(wanted[0]):
                wanted.pop(0)
        print('FAIL' if wanted else 'ok  ', step)
        if wanted:
            good = False
            print(f'     not heard: {wanted}', *heard, sep='\n       ')
    return good


def main():
    WORK.mkdir(parents=True, exist_ok=True)
    if sys.argv[1:] == ['image']:
        return image()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('desktop', choices=['gnome', 'labwc'])
    parser.add_argument('way', choices=['wayland', 'x11'])
    parser.add_argument('program', type=Path)
    parser.add_argument('backend', nargs='?', default='software', choices=['software', 'gl', 'vulkan'])
    args = parser.parse_args()
    if not (WORK / 'guest.img').exists():
        parser.error('no disk yet: run.py image')
    os.umask(0o022)
    good = True
    carried = CARRIED | (REFUSED if args.desktop == 'labwc' else {})
    for steps, words in (WORKED, [args.backend]), (carried, [args.backend, 'carry']):
        guest(args.desktop, args.way, args.program, words)
        said = (SHARE / 'pointers.log').read_text(errors='replace')
        (WORK / f'{args.desktop}-{args.way}-{"-".join(words)}.log').write_text(said)
        good &= judge(said, steps, args.way)
    return 0 if good else 1

if __name__ == '__main__':
    sys.exit(main())
