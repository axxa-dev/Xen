#!/bin/sh
set -eu
if [ "${1:-}" != --private ]; then
  : "${WIDTH:=980}" "${HEIGHT:=720}"
  test ! -e "$1"
  gamescope --backend headless --expose-wayland -w "$WIDTH" -h "$HEIGHT" -W "$WIDTH" -H "$HEIGHT" -- sh "$0" --private "$@"
  magick identify "$1" >/dev/null
  exit 0
fi
shift
test -n "${GAMESCOPE_WAYLAND_DISPLAY:-}"
test "$WAYLAND_DISPLAY" = "$GAMESCOPE_WAYLAND_DISPLAY"
unset DISPLAY
export XDG_SESSION_TYPE=wayland
out=$1; shift
test ! -e "$out"
case "$out" in /*.png) ;; *) echo 'Expected a new absolute PNG path' >&2; exit 2;; esac
"$@" &
pid=$!
trap 'kill "$pid" 2>/dev/null || :; wait "$pid" || :' EXIT
sleep 3
kill -0 "$pid"
gamescopectl screenshot "$out"
timeout 10 sh -c 'while ! magick identify "$1" >/dev/null 2>&1; do sleep 0.1; done' sh "$out"
magick "$out" -format '%wx%h %[pixel:p{490,360}]\n' info:
