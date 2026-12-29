"""Exercise instrumented Pulse binaries on a private X display; see docs/development.md."""

import argparse
import ctypes
import json
import os
import select
import shutil
import subprocess as sp
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from PIL import Image, ImageChops
from Xlib import X, Xutil, display
from Xlib.ext import xtest

BACKENDS = ('software', 'gl', 'vulkan')


def command(*args):
    return sp.check_output(list(map(str, args)), text=True, timeout=8).strip()


def xdo(*args):
    return command('xdotool', *args)


@contextmanager
def running(log, args, env, **options):
    with log.open('wb') as stream:
        proc = sp.Popen(args, env=env, stdout=stream, stderr=sp.STDOUT, **options)
        try:
            yield proc
            if proc.poll() is not None:
                raise RuntimeError(f'{args[0]} exited early; see {log}')
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(3)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def frames(log):
    return sum(line.startswith(b'frame_ns ') for line in log.read_bytes().splitlines())


@contextmanager
def pulse(binary, backend, mode, log, env, *, cover=False):
    env = dict(env, PULSE_REPAINT=mode)
    env['PULSE_GRID' if cover else 'PULSE_TEXT'] = '1'
    with running(log, [binary, backend], env) as app:
        deadline = time.monotonic() + 8
        while not frames(log):
            if time.monotonic() > deadline or app.poll() is not None:
                raise RuntimeError(f'No frame; check renderer and frame-metrics: {log}')
            time.sleep(.02)
        time.sleep(.55)
        yield app


def measure(conn, binary, backend, mode, log, env, locate=None):
    # Process CPU time including renderer worker threads, not the display server or the injector.
    clock = ctypes.c_int()
    if not locate:
        xdo('mousemove', 150, 100)
    with pulse(binary, backend, mode, log, env) as app:
        # A compositor places the window where it likes: find it, then let the pointer's arrival settle.
        x, y = (0, 0)
        if locate:
            x, y = locate()
            xdo('mousemove', x + 150, y + 100)
            time.sleep(.3)
        if ctypes.CDLL(None).clock_getcpuclockid(app.pid, ctypes.byref(clock)):
            raise RuntimeError('No process clock')
        start_frames = frames(log)
        cpu = time.clock_gettime_ns(clock.value)
        start = time.monotonic()
        for i in range(300):
            if mode == 'hover':
                xtest.fake_input(conn, X.MotionNotify, x=x + 200 + i, y=y + 100)
                conn.flush()
            time.sleep(max(0, start + (i + 1) / 60 - time.monotonic()))
        elapsed = time.monotonic() - start
        cpu_ms = (time.clock_gettime_ns(clock.value) - cpu) / 1e6
        return dict(cpu_ms=round(cpu_ms, 2), frames=frames(log) - start_frames,
                    seconds=round(elapsed, 4))


def cpu(conn, args):
    variants = [('before', args.before), ('after', args.binary)]

    def rounds(host, env, locate):
        for i in range(args.rounds):
            for backend in BACKENDS:
                for mode in ('hover', 'animate'):
                    for name, binary in variants[::(-1 if i % 2 else 1)]:
                        log = args.out / f'{host}-{i}-{backend}-{mode}-{name}.log'
                        record = measure(conn, binary, backend, mode, log, env, locate)
                        print(json.dumps(dict(host=host, round=i, backend=backend, mode=mode,
                                              variant=name, **record)), flush=True)

    rounds('x11', os.environ, None)
    with weston(args) as env:
        # One capture is enough to find the window, and an animating one differs between two.
        rounds('wayland', env, lambda: content(screen(args.out / 'where.png'))[:2])


def screen(path):
    command('import', '-window', 'root', path)
    return Image.open(path).convert('RGB')


def capture(path, env):
    root = screen(path)
    if 'WAYLAND_DISPLAY' not in env:
        return root
    # Weston's screenshot client captures both outputs side by side. Keep the
    # native image as well as the X11 root, and check both against the root.
    sp.run(['weston-screenshooter'], cwd=path.parent, timeout=8, check=True,
           env=dict(env, HOME=str(path.parent.resolve())))
    native = path.with_stem(path.stem + '-weston')
    next(path.parent.glob('wayland-screenshot-*.png')).rename(native)
    outputs = Image.open(native).convert('RGB')
    assert outputs.size == (2560, 960), outputs.size
    # Only the panel clock can advance between the two acquisitions.
    for x in (0, 1280):
        same(root.crop((0, 32, 1280, 960)), outputs.crop((x, 32, x + 1280, 960)), native)
    return outputs.crop((1280, 0, 2560, 960))


def content(im):
    # Pulse's text workload paints its 36 row backgrounds in this colour.
    channels = ImageChops.difference(im, Image.new('RGB', im.size, (32, 48, 64))).split()
    mask = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
    return mask.point(lambda p: 255 if p == 0 else 0).getbbox()


def same(reference, current, step):
    if current.size != reference.size or ImageChops.difference(reference, current).getbbox():
        raise AssertionError(f'Pixel mismatch: {step}')


@contextmanager
def cover(conn, binary, env, out, box):
    if 'WAYLAND_DISPLAY' in env:
        with pulse(binary, 'software', 'hover', out / 'cover.log', env, cover=True):
            yield
    else:
        x, y = box[:2]
        window = conn.screen().root.create_window(
            x + 215, y + 145, 445, 330, 0, X.CopyFromParent, X.InputOutput,
            X.CopyFromParent, background_pixel=0xe03060, override_redirect=1)
        window.map()
        conn.sync()
        try:
            yield
        finally:
            window.destroy()
            conn.sync()


def iconify(conn, xid):
    # Minimal non-compositing WM: honour the actual ICCCM WM_CHANGE_STATE request.
    root = conn.screen().root
    root.change_attributes(event_mask=X.SubstructureRedirectMask)
    conn.sync()
    xdo('windowminimize', xid)
    conn.sync()
    window = conn.create_resource_object('window', xid)
    while conn.pending_events():
        event = conn.next_event()
        if (event.type == X.ClientMessage and event.window == window and
                event.client_type == conn.intern_atom('WM_CHANGE_STATE') and
                event.data[1][0] == Xutil.IconicState):
            window.unmap()
            window.set_wm_state(state=Xutil.IconicState, icon=X.NONE)
            break
    else:
        raise RuntimeError('No minimize request')
    root.change_attributes(event_mask=0)
    conn.sync()
    return window


def exercise(conn, binary, backend, env, out):
    out.mkdir()
    wayland = 'WAYLAND_DISPLAY' in env
    log = out / 'pulse.log'
    with pulse(binary, backend, 'hover', log, env) as app:
        def shot(step):
            xdo('mousemove', 1, 1)
            time.sleep(.42)
            return capture(out / (step + '.png'), env)

        before = shot('reference')
        box = content(before)
        reference = before.crop(box)
        assert reference.size == (980, 720), box
        x, y, right, bottom = box
        if not wayland:
            xid = int(xdo('search', '--onlyvisible', '--pid', app.pid).splitlines()[0])
        moves = [str(v) for i in range(18) for v in
                 ('mousemove', x + 55 + i * 7, y + 81, 'sleep', '.015')]
        start = frames(log)
        xdo(*moves)
        same(reference, shot('hover').crop(box), out / 'hover')
        unchanged = frames(log) - start
        assert unchanged == 0, f'{unchanged} unnecessary presents'
        # Every frame says whether its window has the keyboard, and nothing here is painted by that.
        if not wayland:
            window = conn.create_resource_object('window', xid)
            for focus in (window, X.NONE) * 3 + (X.PointerRoot,):
                conn.set_input_focus(focus, X.RevertToNone, X.CurrentTime)
                conn.sync()
                time.sleep(.12)
            unchanged = frames(log) - start
            assert unchanged == 0, f'{unchanged} presents for the keyboard alone'
        start = frames(log)
        with cover(conn, binary, env, out, box):
            # There the window that covers it takes the keyboard. A compositor says so, and waits for a frame.
            turned = frames(log) - start
            covered = shot('covered').crop(box)
            assert ImageChops.difference(reference, covered).getbbox(), 'No cover'
            start = frames(log)
            sweep = sp.Popen(['xdotool', *moves])
            time.sleep(.08)
        if sweep.wait(timeout=4):
            raise RuntimeError('Uncover pointer sweep failed')
        xdo(*moves)
        same(reference, shot('uncovered').crop(box), out / 'uncovered')
        # An X server may have lost what was covered and asks for it. A compositor keeps what it was given and
        # asks for nothing: there the pixels are the whole check, here and after a restore.
        assert wayland or frames(log) > start, 'No presentation on uncover'
        start = frames(log)
        if wayland:
            xdo('mousemove', right - 40, bottom - 40, 'keydown', 'Super_L', 'mousedown', 3,
                'sleep', '.1', 'mousemove_relative', '--', -100, -80,
                'sleep', '.1', 'mouseup', 3, 'keyup', 'Super_L')
        else:
            xdo('windowsize', '--sync', xid, 880, 640)
        resized = shot('resized')
        box = content(resized)
        cropped = resized.crop(box)
        assert cropped.size == (880, 640), box
        same(reference.crop((0, 0, 880, 640)), cropped, out / 'resized')
        assert frames(log) > start, 'No presentation on resize'
        x, y, right, bottom = box
        if wayland:
            xdo('mousemove', right - 92, y - 18, 'click', 1)
        else:
            window = iconify(conn, xid)
        assert not content(shot('minimized')), 'Window did not minimize'
        start = frames(log)
        if wayland:
            xdo('keydown', 'Super_L', 'key', 'Tab', 'sleep', '.2', 'keyup', 'Super_L')
        else:
            window.set_wm_state(state=Xutil.NormalState, icon=X.NONE)
            window.map()
            conn.sync()
        time.sleep(.3)
        xdo(*moves)
        restored = shot('restored')
        same(cropped, restored.crop(content(restored)), out / 'restored')
        assert wayland or frames(log) > start, 'No presentation on restore'
        xdo('mousemove', x + 80, y + 100, 'click', 1)
        changed = shot('changed').crop(box)
        assert ImageChops.difference(cropped, changed).getbbox() == (0, 320, 880, 340), 'Wrong edit'
        xdo('mousemove', x + 80, y + 100, 'click', 1)
        same(cropped, shot('reverted').crop(box), out / 'reverted')
        print(out.name, 'exact; stationary-content hover presents:', unchanged,
              *(['as another takes the keyboard:', turned] if wayland else []), flush=True)


@contextmanager
def weston(args):
    # The X11 backend provides a seat for input; the headless backend mirrors
    # the output. Both belong to one private Weston. Clients have no DISPLAY.
    socket = 'repaint-' + str(os.getpid())
    config = args.out / 'weston.ini'
    config.write_text('[shell]\nbinding-modifier=super\nlocking=false\n'
                      'animation=none\nclose-animation=none\nstartup-animation=none\n'
                      '[output]\nname=screen0\nmode=1280x960\n'
                      '[output]\nname=headless\nmode=1280x960\nmirror-of=screen0\n')
    with running(args.out / 'weston.log', ['weston', '--backend=x11,headless', '--renderer=gl',
                 '--debug', '--idle-time=0', '--socket=' + socket,
                 '--config=' + str(config.resolve())], os.environ):
        env = dict(os.environ, WAYLAND_DISPLAY=socket, XDG_SESSION_TYPE='wayland')
        del env['DISPLAY']
        xdo('search', '--onlyvisible', '--sync', '--class', 'Weston')
        time.sleep(.6)
        yield env


def windows(conn, args):
    for backend in BACKENDS:
        exercise(conn, args.binary, backend, os.environ, args.out / ('x11-' + backend))
    with weston(args) as env:
        for backend in BACKENDS:
            exercise(conn, args.binary, backend, env, args.out / ('wayland-' + backend))


def accelerated(argv, script=__file__):
    # Xvfb has no GPU, and a compositor running on it cannot take the buffer of a hardware driver's client.
    # Rootful Xwayland on a headless Weston is a private X display of the same size that has the GPU.
    runtime = Path(tempfile.mkdtemp(prefix='xr-'))
    env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime))
    for key in ('DISPLAY', 'WAYLAND_DISPLAY', 'WAYLAND_SOCKET'):
        env.pop(key, None)
    with running(runtime / 'weston.log', ['weston', '--no-config', '--backend=headless', '--shell=kiosk',
                 '--renderer=gl', '--width=1360', '--height=1024', '--idle-time=0', '--socket=outer'], env):
        deadline = time.monotonic() + 20
        while not (runtime / 'outer').is_socket():
            if time.monotonic() > deadline:
                raise RuntimeError(f'No headless Weston with a GL renderer; see {runtime}')
            time.sleep(.05)
        ready, write = os.pipe()
        with running(runtime / 'xwayland.log', ['Xwayland', '-nolisten', 'tcp', '-geometry', '1360x1024',
                     '-displayfd', str(write)], dict(env, WAYLAND_DISPLAY='outer'), pass_fds=[write]):
            os.close(write)
            # The server writes its display number when it accepts clients, and closes the pipe if it dies.
            number = os.read(ready, 16).strip().decode() if select.select([ready], [], [], 25)[0] else ''
            if not number:
                raise RuntimeError(f'No rootful Xwayland; see {runtime}')
            status = sp.call([sys.executable, script, '--private', *argv], env=dict(env, DISPLAY=':' + number))
    # Reached only when both servers lived to the end: their logs explain nothing then.
    shutil.rmtree(runtime)
    return status


def main():
    # Never move a real user's pointer or run the tiny WM on their desktop.
    if sys.argv[1:2] != ['--private']:
        if '--accelerated' in sys.argv[1:]:
            sys.exit(accelerated([arg for arg in sys.argv[1:] if arg != '--accelerated']))
        os.execvp('xvfb-run', ['xvfb-run', '-a', '-s', '-screen 0 1360x1024x24',
                               sys.executable, __file__, '--private', *sys.argv[1:]])
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--before', type=Path, help='measure CPU against this baseline')
    parser.add_argument('--rounds', type=int, default=5)
    args = parser.parse_args(sys.argv[2:])
    args.out.mkdir(parents=True)
    for key in ('WAYLAND_DISPLAY', 'WAYLAND_SOCKET', 'PULSE_TEXT', 'PULSE_GRID', 'PULSE_SPREAD'):
        os.environ.pop(key, None)
    os.environ['XDG_SESSION_TYPE'] = 'x11'
    runtime = args.out.resolve() / 'runtime'
    runtime.mkdir(mode=0o700)
    os.environ['XDG_RUNTIME_DIR'] = str(runtime)
    conn = display.Display()
    assert not conn.get_selection_owner(conn.intern_atom('_NET_WM_CM_S0')), 'Unexpected compositor'
    if args.before:
        cpu(conn, args)
    else:
        windows(conn, args)


if __name__ == '__main__':
    main()
