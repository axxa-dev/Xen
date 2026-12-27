#!/bin/sh
# Outer Wayland server and rootful Xwayland are private to this benchmark.
# The measured client connects only to the inner Wayland compositor.
set -eu
unset DISPLAY WAYLAND_DISPLAY
XDG_RUNTIME_DIR=$(mktemp -d); export XDG_RUNTIME_DIR
file=$XDG_RUNTIME_DIR/display
tidy() {
    for p in "${x:-}" "${outer:-}"; do
        if test -n "$p";then kill "$p" 2>/dev/null || :; wait "$p" || :; fi
    done
    rm -f "$file"; rmdir "$XDG_RUNTIME_DIR" || :
}
trap tidy EXIT
weston --no-config --backend=headless --shell=kiosk --renderer=gl --width=1200 --height=900 --idle-time=0 --socket=outer &
outer=$!
timeout 20 sh -c 'while ! test -S "$XDG_RUNTIME_DIR/outer"; do sleep 0.05; done'
WAYLAND_DISPLAY=outer Xwayland -nolisten tcp -geometry 1200x900 -displayfd 3 3>"$file" &
x=$!
timeout 25 sh -c 'while ! test -s "$1";do sleep 0.05; done' sh "$file"
read -r n <"$file"
DISPLAY=:$n sh bench/run.sh --inside "$@"
