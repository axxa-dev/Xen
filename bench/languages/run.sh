#!/bin/bash
# Another language against Rust, on this engine's work: docs/user/blood-benchmark.md says what came out of it.
#
#   bench/languages/run.sh kernel PATH_TO_BLOOD                 the same per-pixel work in both, equal checksums
#   bench/languages/run.sh window cpu|gpu NAME X Y -- PROGRAM   any X11 window, seen from outside (uiprobe.c)
#
# X and Y are a switch in the window, which is clicked. Run it on an idle machine.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# Everything goes to a directory made here, and only that one is removed.
scratch=$(mktemp -d "${TMPDIR:-/tmp}/xen-languages.XXXXXX")
pids=()
tidy() {
    for p in "${pids[@]}"; do kill "$p" 2>/dev/null || :; done
    wait || :
    case $scratch in
        */xen-languages.??????) rm -rf --one-file-system -- "$scratch" ;;
    esac
}
trap tidy EXIT

case ${1:-} in
kernel)
    blood=$(realpath "$2")
    cc -O2 -o "$scratch/icount" "$here/icount.c"
    cp -r "$here/kernel-blood" "$scratch/blood"
    # Rust does not check overflow in a release build and Blood does: measure both ways in both.
    mkdir "$scratch/wrap"
    cp "$here/kernel-blood/package.blood" "$scratch/wrap/"
    awk '/^priv fn/ && !/fn hash/ {print "@overflow(wrap)"} {print}' "$here/kernel-blood/main.blood" >"$scratch/wrap/main.blood"
    (cd "$scratch/blood" && "$blood" build --release -o "$scratch/blood-default")
    (cd "$scratch/wrap" && "$blood" build --release --opt 3 -o "$scratch/blood-wrap")
    source=$here/kernel-rust/src/main.rs
    rust=(rustc --edition 2024 -C opt-level=3 -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols "$source")
    "${rust[@]}" -o "$scratch/rust-x86-64"
    "${rust[@]}" -C target-cpu=haswell -o "$scratch/rust-haswell"
    "${rust[@]}" -C target-cpu=haswell -C overflow-checks=yes -o "$scratch/rust-haswell-checked"
    for one in rust-x86-64 rust-haswell rust-haswell-checked blood-default blood-wrap; do
        printf '%-22s %7d bytes  ' "$one" "$(stat -c %s "$scratch/$one")"
        "$scratch/$one"
        printf '%-22s ' ''
        "$scratch/icount" "$scratch/$one"
    done
    ;;
window)
    screen=$2 name=$3 x=$4 y=$5
    shift 6
    cc -O2 -o "$scratch/uiprobe" "$here/uiprobe.c" -lX11 -lXtst
    unset DISPLAY WAYLAND_DISPLAY
    mkdir -m 700 "$scratch/runtime"
    export XDG_RUNTIME_DIR=$scratch/runtime
    if [ "$screen" = cpu ]; then
        Xvfb -displayfd 3 -screen 0 1200x900x24 -nolisten tcp 3>"$scratch/display" 2>/dev/null &
        pids+=($!)
        export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
    else
        weston --no-config --backend=headless --shell=kiosk --renderer=gl --width=1200 --height=900 --idle-time=0 --socket=outer >/dev/null 2>&1 &
        pids+=($!)
        timeout 20 sh -c 'until test -S "$XDG_RUNTIME_DIR/outer"; do sleep 0.05; done'
        WAYLAND_DISPLAY=outer Xwayland -nolisten tcp -geometry 1200x900 -displayfd 3 3>"$scratch/display" 2>/dev/null &
        pids+=($!)
    fi
    timeout 20 sh -c 'until test -s "$1"; do sleep 0.05; done' sh "$scratch/display"
    read -r number <"$scratch/display"
    DISPLAY=:$number "$scratch/uiprobe" "$name" "$x" "$y" -- "$@"
    ;;
*)
    awk 'NR > 1 && /^#/ {sub(/^# ?/, ""); print; next} NR > 1 {exit}' "$0"
    exit 2
    ;;
esac
