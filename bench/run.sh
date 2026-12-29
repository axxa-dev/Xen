#!/bin/sh
set -eu
if [ "${1:-}" != --inside ]; then
  if [ "${PULSE_ACCELERATED:-0}" = 1 ]; then
    exec sh bench/accelerated.sh "$@"
  fi
  exec xvfb-run -a -s '-screen 0 1200x900x24 -noreset' sh "$0" --inside "$@"
fi
shift
unset WAYLAND_DISPLAY
# Pixels are compared here with those of an earlier frame, so one renderer draws all of them.
export XEN_SOFTWARE_FIRST="${XEN_SOFTWARE_FIRST:-0}"
probe=
socket=bench-$$
cleanup() {
  for p in "${app:-}" "${pid:-}"; do
    if [ -n "$p" ]; then kill "$p" 2>/dev/null || :; wait "$p" || :; fi
  done
  if [ -n "$probe" ]; then rm -f "$probe"; fi
}
trap cleanup EXIT
if [ "${APP_ONLY:-0}" != 1 ]; then
  probe=$(mktemp)
  env -u XDG_RUNTIME_DIR cc -O2 -Wall -Werror bench/input.c -o "$probe" -lX11 -lXtst
fi
if [ "${PROBE_X11:-0}" = 1 ]; then
  # The application is a client of the private X server itself, at its top left corner where the probe looks:
  # no compositor stands in between, and no window manager, so the keyboard is given to the window by hand.
  launch() { exec env -u WAYLAND_SOCKET XDG_SESSION_TYPE=x11 "$@"; }
  focus() {
    timeout 20 sh -c 'until xdotool search --pid "$1" >/dev/null 2>&1; do sleep 0.05; done' sh "$1"
    xdotool search --pid "$1" | while read -r window; do xdotool windowfocus "$window" 2>/dev/null || :; done
  }
else
  renderer=pixman
  if [ "${PULSE_ACCELERATED:-0}" = 1 ]; then renderer=gl; fi
  weston --no-config --backend=x11 --shell=kiosk --renderer="$renderer" --width=980 --height=720 --idle-time=0 --socket="$socket" &
  pid=$!
  timeout 90 sh -c 'while ! test -S "$XDG_RUNTIME_DIR/$1"; do sleep 0.05; done' sh "$socket"
  launch() { exec env -u DISPLAY WAYLAND_DISPLAY="$socket" XDG_SESSION_TYPE=wayland "$@"; }
  focus() { :; }
fi
if [ "${APP_ONLY:-0}" = 1 ]; then
  launch timeout -k 2 15 "$@" &
  app=$!
  status=0
  wait "$app" || status=$?
  app=
  exit "$status"
fi
launch "$@" &
app=$!
focus "$app"
"$probe" "$app"
