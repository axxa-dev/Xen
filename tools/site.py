#!/usr/bin/env python3
"""Regenerate the public architecture snapshot and the native motion frames."""
from pathlib import Path
import json
import os
import shutil
import subprocess as sp

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / 'site'
BUILD = ROOT / 'target/site-build'


def run(*args, **kwargs):
    return sp.run(args, cwd=ROOT, check=True, **kwargs)


def snapshot():
    raw = run('cargo', 'metadata', '--no-deps', '--locked', '--format-version', '1',
              stdout=sp.PIPE).stdout
    workspace = json.loads(raw)['packages']
    local = {p['name'] for p in workspace}
    result = []
    for p in sorted(workspace, key=lambda p: p['name']):
        deps = {d['name']: d['target'] for d in p['dependencies']
                if d['kind'] is None and d['name'] in local}
        result.append(dict(name=p['name'], version=p['version'],
                           dependencies=sorted(deps),
                           conditions={k: v for k, v in deps.items() if v}))
    return json.dumps({'schema': 'xen/architecture@1', 'packages': result}, indent=2) + chr(10)


def build():
    BUILD.mkdir(parents=True, exist_ok=True)
    os.environ['CARGO_TARGET_DIR'] = str(ROOT / 'target')
    os.environ['TMPDIR'] = str(BUILD)
    examples = sorted((SITE / 'examples').glob('*.rs'))
    manifest = '''[workspace]
[package]
name = "xen-site"
version = "0.1.0"
edition = "2024"
publish = false
[dependencies]
xen = { package = "xen-ui", path = "../.." }
xen-kit = { path = "../../kit" }
[[bin]]
name = "site-preview"
path = "../../tools/site-preview.rs"
'''
    for path in examples:
        manifest += f'''[[bin]]
name = "{path.stem}"
path = "../../site/examples/{path.name}"
'''
    cargo = BUILD / 'Cargo.toml'
    cargo.write_text(manifest)
    shutil.copyfile(ROOT / 'Cargo.lock', BUILD / 'Cargo.lock')
    # The isolated package has one additional root and no registry dependencies of its own.
    run('cargo', 'check', '--offline', '--bins', '--manifest-path', cargo)
    run('cargo', 'run', '--offline', '--locked', '--release', '--manifest-path', cargo,
        '--bin', 'site-preview', '--', BUILD)
    for name in ['segments', 'pull']:
        path = BUILD / (name + '.webp')
        run('magick', BUILD / (name + '.ppm'), '-define', 'webp:lossless=true', path)
        shutil.copyfile(path, SITE / 'assets' / path.name)
    (SITE / 'architecture/map.json').write_text(snapshot())
    print(f'{len(examples)} Rust programs checked; map and native frames rebuilt.')


if __name__ == '__main__':
    build()
