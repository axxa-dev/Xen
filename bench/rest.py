"""Time to the first presented frame, and what a window costs while nothing changes.

Run from the library root with an example built with --features frame-metrics:
    python3 bench/rest.py BINARY [--before BASELINE] [--rounds N] [--backends software gl vulkan]
Each launch gets its own private monitor from bench/run.sh, which reads the host from the environment
(PROBE_X11, PULSE_ACCELERATED). The first frame is the first one the client reports presented, not scanout.
At rest it reads, over three seconds, the process CPU clock, every thread's context switches and the frames
presented; the last two must be zero for a client that waits for events.
"""
import argparse
import ctypes
import glob
import os
import re
import statistics
import subprocess
import sys
import threading
import time

FIELDS = ('first frame ms', 'rest CPU ms/s', 'rest wakes/s', 'rest frames/s', 'RSS MiB', 'threads')


def switches(pid):
    total = 0
    for path in glob.glob(f'/proc/{pid}/task/*/status'):
        try:
            with open(path) as status:
                total += sum(int(line.split()[1]) for line in status if 'ctxt_switches' in line)
        except OSError:
            pass  # a worker thread ended between the listing and the read
    return total


def one(command):
    """Inside the private monitor: launch, wait for a frame, let it settle, then watch it rest."""
    clock = ctypes.c_int()
    start = time.monotonic()
    app = subprocess.Popen(command, stderr=subprocess.PIPE, text=True)
    frames = []

    def read():
        for line in app.stderr:
            if line.startswith('frame_ns '):
                frames.append(time.monotonic())
            elif line.startswith(('renderer: ', 'Error')):
                print(line, end='', flush=True)

    threading.Thread(target=read, daemon=True).start()
    try:
        while not frames:
            if app.poll() is not None or time.monotonic() - start > 10:
                raise SystemExit('rest: no frame; build the example with --features frame-metrics')
            time.sleep(.0005)
        first = (frames[0] - start) * 1000
        time.sleep(1)
        if ctypes.CDLL(None).clock_getcpuclockid(app.pid, ctypes.byref(clock)):
            raise SystemExit('rest: no process clock')
        cpu, woken, drawn, began = time.clock_gettime_ns(clock.value), switches(app.pid), len(frames), time.monotonic()
        time.sleep(3)
        seconds = time.monotonic() - began
        cpu = (time.clock_gettime_ns(clock.value) - cpu) / 1e6 / seconds
        woken = (switches(app.pid) - woken) / seconds
        drawn = (len(frames) - drawn) / seconds
        with open(f'/proc/{app.pid}/status') as status:
            text = status.read()
        rss = int(re.search(r'VmRSS:\s+(\d+)', text).group(1)) / 1024
        threads = int(re.search(r'Threads:\s+(\d+)', text).group(1))
        print(f'rest {first:.3f} {cpu:.4f} {woken:.3f} {drawn:.3f} {rss:.2f} {threads}', flush=True)
    finally:
        app.kill()
        app.wait()


def launch(binary, backend):
    run = subprocess.run(['sh', 'bench/run.sh', sys.executable, __file__, '--one', binary, backend],
                         env=dict(os.environ, APP_ONLY='1'), text=True,
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
    row = re.search(r'^rest (.+)$', run.stdout, re.M)
    expected = {'software': 'Software', 'gl': 'OpenGl', 'vulkan': 'Vulkan'}[backend]
    if not row or f'renderer: {expected}; prior attempts: []' not in run.stdout:
        detail = '; '.join(line for line in run.stdout.splitlines() if line.startswith(('rest', 'Error', 'renderer')))
        raise SystemExit(f'{backend} {binary}: {detail or "no measurement"}')
    return tuple(map(float, row.group(1).split()))


def main():
    if sys.argv[1:2] == ['--one']:
        return one(sys.argv[2:])
    parser = argparse.ArgumentParser()
    parser.add_argument('binary')
    parser.add_argument('--before')
    parser.add_argument('--rounds', type=int, default=5)
    parser.add_argument('--backends', nargs='+', default=['software', 'gl', 'vulkan'])
    args = parser.parse_args()
    sides = [('before', args.before), ('after', args.binary)] if args.before else [('now', args.binary)]
    for backend in args.backends:
        rows = {name: [] for name, _ in sides}
        for i in range(args.rounds):
            for name, binary in sides if i % 2 == 0 else sides[::-1]:
                rows[name].append(launch(binary, backend))
                print(backend, i + 1, name, *rows[name][-1], flush=True)
        for index, field in enumerate(FIELDS):
            cells = []
            for name, _ in sides:
                values = [row[index] for row in rows[name]]
                cells.append(f'{name} {statistics.median(values):9.3f} [{min(values):.3f}..{max(values):.3f}]')
            print(f'{backend:8} {field:14}', *cells, sep='  ', flush=True)


if __name__ == '__main__':
    main()
