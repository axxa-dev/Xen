"""Programs people have, as clients of a place: they run in a container and see nothing but the place's own socket.

The image is built once: `podman build -t xen-desk -f bench/places/desk.Containerfile`. The container has no network. It
is given the runtime directory of the place and a home directory in it, where what a program was given can be looked at
from outside.
"""

import json
import os
import subprocess as sp
from contextlib import contextmanager
from pathlib import Path

from . import SCREEN, running
from .kwin import WATCH

IMAGE = 'localhost/xen-desk'
INSIDE = '/run/xen'
# A page that takes everything and says what it was given, and what it is served from: there is no other network.
PAGE = '''<!DOCTYPE html><meta charset=utf-8><title>takes</title><body style="margin:0;background:#cfd8ff;height:100vh">
<script>
const say = (what, value) => fetch('/said', {method: 'POST', body: JSON.stringify([what, value])})
let over = 0
addEventListener('dragenter', event => { event.preventDefault(); if (!over++) say('enter', [...event.dataTransfer.types]) })
addEventListener('dragover', event => { event.preventDefault(); event.dataTransfer.dropEffect = 'copy' })
addEventListener('dragleave', () => { if (!--over) say('leave', null) })
addEventListener('drop', async event => {
  event.preventDefault()
  over = 0
  const data = event.dataTransfer, files = [...data.files]
  const text = data.getData('text/plain'), list = data.getData('text/uri-list')
  const read = await Promise.all(files.map(async file => [file.name, await file.text()]))
  say('drop', {text, list, files: read})
})
say('ready', null)
</script>'''
SERVER = '''import http.server, pathlib
here = pathlib.Path(__file__).parent
class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.end_headers()
        self.wfile.write((here / 'page.html').read_bytes())
    def do_POST(self):
        body = self.rfile.read(int(self.headers['Content-Length']))
        with (here / 'said').open('ab') as said:
            said.write(body + b'\\n')
        self.send_response(204)
        self.end_headers()
    def log_message(self, *_): pass
http.server.ThreadingHTTPServer(('127.0.0.1', 8000), Page).serve_forever()
'''
# What Firefox is told so that it opens one window of a known size, asks nothing and draws without a graphics card.
FIREFOX = {'browser.shell.checkDefaultBrowser': False, 'browser.aboutwelcome.enabled': False,
           'datareporting.policy.dataSubmissionEnabled': False, 'browser.startup.homepage_override.mstone': 'ignore',
           'toolkit.telemetry.reportingpolicy.firstRun': False, 'gfx.webrender.software': True,
           'browser.sessionstore.resume_from_crash': False, 'termsofuse.acceptedVersion': 99,
           'browser.preonboarding.enabled': False, 'app.normandy.enabled': False}
WEB = 'python3 {home}/server.py & '
# The command of each, where it is given files, and what is dragged to it.
PROGRAMS = {
    'nautilus': 'exec nautilus --new-window {into}',
    'dolphin': 'exec dolphin --new-window {into}',
    'thunar': 'exec thunar {into}',
    'gnome-text-editor': 'exec gnome-text-editor --standalone --new-window',
    'kwrite': 'exec kwrite',
    'mousepad': 'exec mousepad --disable-server',
    'firefox': WEB + 'exec firefox --no-remote --profile {home}/firefox http://127.0.0.1:8000/',
    'chromium': WEB + 'exec chromium-browser --ozone-platform={kind} --no-sandbox --disable-gpu --no-first-run '
                      '--password-store=basic --user-data-dir={home}/chromium --window-size=800,640 '
                      '--window-position=0,0 --app=http://127.0.0.1:8000/',
}


class Program:
    """One of them, running: `home` is its home directory and `into` the one it shows, both as seen from outside."""

    def __init__(self, home, process):
        self.home, self.into, self.process = home, home / 'into', process

    def said(self):
        """What the page said so far."""
        said = self.home / 'said'
        return [json.loads(line) for line in said.read_text().splitlines()] if said.exists() else []


@contextmanager
def program(place, name, logs):
    """Runs a program in a place that is open."""
    run, x11 = Path(place.env['XDG_RUNTIME_DIR']), 'DISPLAY' in place.env
    home = run / f'desk-{name}'
    inside = f'{INSIDE}/{home.name}'
    for directory in home, home / 'into', home / 'firefox':
        directory.mkdir()
    (home / 'page.html').write_text(PAGE)
    (home / 'server.py').write_text(SERVER)
    (home / 'firefox' / 'user.js').write_text(
        ''.join(f'user_pref({json.dumps(key)}, {json.dumps(value)});\n' for key, value in FIREFOX.items()))
    size = {'width': '800', 'height': '640', 'sizemode': 'normal', 'screenX': '0', 'screenY': '0'}
    (home / 'firefox' / 'xulstore.json').write_text(json.dumps({'chrome://browser/content/browser.xhtml':
                                                                 {'main-window': size}}))
    env = {'XDG_RUNTIME_DIR': INSIDE, 'HOME': inside, 'LANG': 'C.UTF-8', 'GSK_RENDERER': 'cairo',
           'LIBGL_ALWAYS_SOFTWARE': '1', 'GTK_USE_PORTAL': '0', 'GDK_DEBUG': 'no-portals',
           'QT_ICON_THEME': 'breeze', 'NO_AT_BRIDGE': '1', 'GTK_A11Y': 'none'}
    volumes = [f'--volume={run}:{INSIDE}']
    if x11:
        env |= {'DISPLAY': place.env['DISPLAY'], 'GDK_BACKEND': 'x11', 'QT_QPA_PLATFORM': 'xcb', 'MOZ_ENABLE_WAYLAND': '0'}
        volumes.append('--volume=/tmp/.X11-unix:/tmp/.X11-unix')
        if auth := place.env.get('XAUTHORITY'):
            env['XAUTHORITY'] = f'{INSIDE}/{Path(auth).relative_to(run)}'
    else:
        env |= {'WAYLAND_DISPLAY': place.env['WAYLAND_DISPLAY'], 'GDK_BACKEND': 'wayland', 'QT_QPA_PLATFORM': 'wayland',
                'MOZ_ENABLE_WAYLAND': '1'}
    command = PROGRAMS[name].format(home=inside, into=f'{inside}/into', kind='x11' if x11 else 'wayland')
    container = f'{run.name}-{name}'
    args = ['podman', 'run', '--rm', '--init', '--interactive', '--pull=never', '--name', container, '--network=none',
            '--http-proxy=false', '--userns=keep-id', '--security-opt=label=disable', '--shm-size=512m', *volumes,
            *(f'--env={key}={value}' for key, value in env.items()), IMAGE, 'sh', '-c', WATCH, 'sh',
            'dbus-run-session', '--', 'sh', '-c', command]
    try:
        with running(name, args, dict(os.environ), logs, guard=(), stdin=sp.PIPE) as process:
            yield Program(home, process)
    finally:
        sp.run(['podman', 'rm', '--force', '--ignore', '--time=2', container], stdout=sp.DEVNULL, check=True)


__all__ = ['PROGRAMS', 'SCREEN', 'Program', 'program']
