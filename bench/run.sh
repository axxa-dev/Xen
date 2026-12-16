#!/bin/sh
set -eu
if [ "${1:-}" != --inside ]; then
  if [ "${PULSE_ACCELERATED:-0}" = 1 ]; then
    exec sh bench/accelerated.sh "$@"
  fi
  exec xvfb-run -a -s '-screen 0 1200x900x24' sh "$0" --inside "$@"
fi
shift
unset WAYLAND_DISPLAY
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
renderer=pixman
if [ "${PULSE_ACCELERATED:-0}" = 1 ]; then renderer=gl; fi
weston --no-config --backend=x11 --shell=kiosk --renderer="$renderer" --width=980 --height=720 --idle-time=0 --socket="$socket" &
pid=$!
timeout 90 sh -c 'while ! test -S "$XDG_RUNTIME_DIR/$1"; do sleep 0.05; done' sh "$socket"
if [ "${APP_ONLY:-0}" = 1 ]; then
  timeout -k 2 15 env -u DISPLAY WAYLAND_DISPLAY="$socket" XDG_SESSION_TYPE=wayland "$@" &
  app=$!
  status=0
  wait "$app" || status=$?
  app=
  exit "$status"
fi
env -u DISPLAY WAYLAND_DISPLAY="$socket" XDG_SESSION_TYPE=wayland "$@" &
app=$!
"$probe" "$app"
