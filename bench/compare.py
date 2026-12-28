"""Run from the library root after building all three release programs."""
import argparse
import re
import statistics

from probe import run_probe

parser = argparse.ArgumentParser()
parser.add_argument('--all-backends', action='store_true')
args = parser.parse_args()

programs = {
    'software': 'target/release/examples/pulse',
    'freya': 'bench/freya/target/release/pulse-freya',
    'gpui-pre': 'bench/gpui/target/release/pulse-gpui',
}
if args.all_backends:
    programs.update(gl=programs['software'], vulkan=programs['software'])
results = {k: [] for k in programs}
order = list(programs)
for i in range(len(order)):
    for key in order[i:] + order[:i]:
        output = run_probe(key, programs[key])
        match = re.search(r'p50=([0-9.]+)ms p95=([0-9.]+)ms', output)
        if not match:
            raise SystemExit(f'{key}: missing timing data')
        usage = re.search(r'cpu=([0-9.]+)ms rss=([0-9.]+)MiB idle=([0-9.]+)ms', output)
        if not usage:
            raise SystemExit('missing process measurements')
        row = tuple(map(float, match.groups()+usage.groups()))
        print(i+1, key, *row, flush=True)
        results[key].append(row)
medians = {k: tuple(map(statistics.median, zip(*rows))) for k, rows in results.items()}
for key, data in medians.items():
    print(key, 'median p50/p95 ms, CPU ms/200, RSS MiB, idle CPU ms/s:', *data)
    if key in ('freya', 'gpui-pre'):
        for backend in ('software', 'gl', 'vulkan'):
            if backend in medians:
                print(backend, 'reduction % (p50/p95/CPU/RSS):', *(round(100*(1-a/b), 1) for a,b in zip(medians[backend][:4], data[:4])))
