"""Client timings, not GPU timestamps. Build pulse with --features frame-metrics.

python3 bench/stages.py [BINARY] [BACKEND ...]: another build of the example, and only some backends.
"""
import statistics
import sys

from probe import run_probe

known = ['software', 'gl', 'vulkan']
binary = next((a for a in sys.argv[1:] if a not in known), 'target/release/examples/pulse')
for backend in [a for a in sys.argv[1:] if a in known] or known:
    output = run_probe(backend, binary)
    rows = []
    for line in output.splitlines():
        if line.startswith('adapter '):
            print(line)
        elif line.startswith('frame_ns '):
            _, *values = line.split()
            rows.append(tuple(map(int, values)))
    if len(rows) < 220:
        raise SystemExit(f'{backend}: {len(rows)} frames; build pulse with --features frame-metrics')
    print(backend, 'p50 / p95 (us), last 200 presented frames')
    for name, values in zip(['scene', 'prepare', 'acquire', 'encode/raster', 'submit', 'present'],
                            zip(*rows[-200:], strict=True), strict=True):
        print(f'{name:14} {statistics.median(values)/1000:10.2f} {sorted(values)[189]/1000:10.2f}')
