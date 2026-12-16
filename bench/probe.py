"""Run the private pixel probe; surface its own errors, not compositor warnings."""
import subprocess


def run_probe(backend, program):
    args = [backend] if backend in ('software', 'gl', 'vulkan') else []
    # Some xvfb-run versions forward the child's stderr on stdout.
    run = subprocess.run(['sh', 'bench/run.sh', program, *args],
                         text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
    if run.returncode:
        messages = ('probe:', 'expected ', 'bad cell ', 'missing glyphs ',
                    'stale text ', 'middle glyphs ', 'Error: ')
        errors = [line for line in run.stdout.splitlines() if line.startswith(messages)]
        detail = '; '.join(errors) or 'no probe diagnostic'
        raise SystemExit(f'{backend} failed ({run.returncode}): {detail}')
    expected = {'software': 'Software', 'gl': 'OpenGl', 'vulkan': 'Vulkan'}.get(backend)
    if expected and f'renderer: {expected}; prior attempts: []' not in run.stdout:
        raise SystemExit(f'{backend}: requested renderer was not confirmed')
    return run.stdout
