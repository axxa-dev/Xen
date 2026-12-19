"""Two builds of the same example under the pixel probe, in alternating order.

Run from the library root: python3 bench/ab.py BEFORE AFTER [--rounds N] [--backends software gl vulkan].
The workload and the host come from the environment, as for bench/run.sh (PULSE_TEXT, PULSE_GRID,
PULSE_SPREAD, PULSE_ACCELERATED, PROBE_X11). Client timings on a private monitor, not scanout.
"""
import argparse
import re
import statistics

from probe import run_probe

parser = argparse.ArgumentParser()
parser.add_argument('before')
parser.add_argument('after')
parser.add_argument('--rounds', type=int, default=5)
parser.add_argument('--backends', nargs='+', default=['software', 'gl', 'vulkan'])
args = parser.parse_args()

names = ('p50 ms', 'p95 ms', 'CPU ms/200', 'RSS MiB', 'idle ms/s')
for backend in args.backends:
    rows = {'before': [], 'after': []}
    for i in range(args.rounds):
        # Whichever build runs second inherits a warmer machine; alternate so neither always does.
        for side in (('before', 'after'), ('after', 'before'))[i % 2]:
            output = run_probe(backend, getattr(args, side))
            timing = re.search(r'p50=([0-9.]+)ms p95=([0-9.]+)ms', output)
            usage = re.search(r'cpu=([0-9.]+)ms rss=([0-9.]+)MiB idle=([0-9.]+)ms', output)
            if not timing or not usage:
                raise SystemExit(f'{backend} {side}: missing measurements')
            rows[side].append(tuple(map(float, timing.groups() + usage.groups())))
            print(backend, i + 1, side, *rows[side][-1], flush=True)
    for index, name in enumerate(names):
        cells = []
        for side in ('before', 'after'):
            values = [row[index] for row in rows[side]]
            cells.append((statistics.median(values), min(values), max(values)))
        (b, b_low, b_high), (a, a_low, a_high) = cells
        change = f'{100 * (a / b - 1):+.1f}%' if b else 'n/a'
        print(f'{backend:8} {name:10} before {b:9.3f} [{b_low:.3f}..{b_high:.3f}]'
              f'  after {a:9.3f} [{a_low:.3f}..{a_high:.3f}]  {change}', flush=True)
