#!/usr/bin/env python3
"""Count the instructions the measurement examples execute, and compare two counts.

    python3 tools/frame-cost.py count <directory with example binaries> > change.tsv
    python3 tools/frame-cost.py compare baseline.tsv change.tsv [--tolerance 2]

`count` runs each example under Valgrind's Callgrind and prints `name<TAB>instructions`.
An instruction count does not depend on the load of the machine, unlike the times the
examples print, so two revisions built on one runner can be compared. It is not a time
and says nothing about a GPU. `compare` prints a Markdown table and fails when an example
executes more than `--tolerance` percent more instructions than the baseline.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

# Examples that draw without a window and finish in seconds outside Valgrind.
EXAMPLES = ('measure', 'measure_goo', 'measure_paint', 'measure_script', 'measure_surface', 'text_frames')


def instructions(binary):
    with tempfile.TemporaryDirectory() as scratch:
        out = Path(scratch) / 'callgrind.out'
        run = subprocess.run(['valgrind', '--tool=callgrind', '--callgrind-out-file=' + str(out), str(binary)],
                             capture_output=True, text=True)
        if run.returncode:
            raise SystemExit(binary.name + ' failed under Callgrind:\n' + run.stderr[-2000:])
        # The profile ends with `totals: <Ir>`; `summary:` carries the same number in its header.
        found = re.findall(r'^(?:totals|summary):\s*(\d+)', out.read_text(), re.M)
        if not found:
            raise SystemExit('No instruction total in the Callgrind profile of ' + binary.name)
        return int(found[-1])


def count(directory):
    present = [directory / name for name in EXAMPLES if (directory / name).is_file()]
    if not present:
        raise SystemExit('No measurement example in ' + str(directory))
    with ThreadPoolExecutor(max_workers=os.cpu_count() or 1) as pool:
        for binary, total in zip(present, pool.map(instructions, present)):
            print(binary.name + '\t' + str(total))


def read(path):
    rows = {}
    for line in Path(path).read_text().splitlines():
        name, total = line.split('\t')
        rows[name] = int(total)
    return rows


def compare(baseline, change, tolerance):
    before, after = read(baseline), read(change)
    print('| Example | Baseline | Change | Difference |')
    print('|---|---:|---:|---:|')
    worse = []
    for name in sorted(after):
        if name not in before:
            print(f'| `{name}` | not in the baseline | {after[name]:,} | |')
            continue
        difference = (after[name] - before[name]) * 100 / before[name]
        print(f'| `{name}` | {before[name]:,} | {after[name]:,} | {difference:+.2f}% |')
        if difference > tolerance:
            worse.append(name)
    for name in sorted(set(before) - set(after)):
        print(f'| `{name}` | {before[name]:,} | removed | |')
    print()
    print(f'Instructions executed under Callgrind; more than {tolerance:g}% above the baseline fails.')
    if worse:
        print('Above the tolerance: ' + ', '.join(worse))
    return 1 if worse else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest='command', required=True)
    counting = commands.add_parser('count')
    counting.add_argument('directory', type=Path)
    comparing = commands.add_parser('compare')
    comparing.add_argument('baseline', type=Path)
    comparing.add_argument('change', type=Path)
    comparing.add_argument('--tolerance', type=float, default=2.0, help='allowed growth in percent')
    args = parser.parse_args()
    if args.command == 'count':
        count(args.directory)
    else:
        sys.exit(compare(args.baseline, args.change, args.tolerance))


if __name__ == '__main__':
    main()
