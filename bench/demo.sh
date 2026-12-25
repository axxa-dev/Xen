#!/bin/sh
# Run an application that drives itself (for example `gallery <backend> --demo`)
# against a private headless Wayland compositor. No X server is involved, so
# this works where Xvfb cannot start; probes that inject input still need
# bench/run.sh.
#   sh bench/demo.sh target/release/examples/gallery vulkan --demo
set -eu
renderer=pixman
case " $* " in *" gl "*|*" vulkan "*) renderer=gl ;; esac
socket=xen-demo-$$
weston --no-config --backend=headless --shell=kiosk --renderer="$renderer" \
  --width=980 --height=720 --idle-time=0 --socket="$socket" >/dev/null 2>&1 &
pid=$!
cleanup() {
  kill "$pid" 2>/dev/null || :
  wait "$pid" 2>/dev/null || :
  rm -f "$XDG_RUNTIME_DIR/$socket" "$XDG_RUNTIME_DIR/$socket.lock"
}
trap cleanup EXIT
timeout 20 sh -c 'while ! test -S "$XDG_RUNTIME_DIR/$1"; do sleep 0.05; done' sh "$socket"
timeout -k 2 60 env -u DISPLAY WAYLAND_DISPLAY="$socket" XDG_SESSION_TYPE=wayland "$@"
