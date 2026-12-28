#!/bin/sh
# How soon the first window is there on macOS, how long its loop is held, and whether the change of the renderer is seen;
# see docs/development.md. It runs on the Mac itself, for the person whose desktop it is. That may be locked: nothing is
# typed, and the window is looked at and not the screen.
#
#     cargo build --release --example first
#     sh bench/macos/first.sh target/release/examples/first metal 20
#
# First the example times its own starts (D-0062). Then as many are looked at from the first moment of the window until it
# closes, by `eye.m`, which this builds: nothing on the page may differ from what is there in the end by more than the last
# bit of a blend. One start draws a frame that is black for a tenth of a second, and that has to be found.
set -eu
binary=$1 backend=${2:-metal} starts=${3:-20}

place=$(mktemp -d /tmp/xen-first.XXXXXX)
# No window is on a screen that sleeps.
caffeinate -u -t 3600 &
trap 'kill $!; rm -r "$place"' EXIT
cc -fobjc-arc -mmacosx-version-min=11.0 -Wno-deprecated-declarations -framework AppKit \
    -o "$place/eye" "$(dirname "$0")/eye.m"

"$binary" "$backend" starts "$starts"

# One start: "LEVELS PIXELS LOOKS LONGEST TOLD NAME". The window opens without the system's own animation.
look() {
    printf 'steady\nend\n' |
        "$place/eye" "$binary" "$backend" one early again "$@" -NSAutomaticWindowAnimationsEnabled NO |
        awk '$1 == "a" && NF == 7 { seen = $6 " " $7 " " $3 " " $4 }
             $1 == "o" && $3 == "told" { told++; name = $4 }
             END { print seen, told + 0, name }'
}

look blinks | awk '{ print "one black frame:", $1, "levels off in", $2, "pixels" } $1 <= 2 { exit 1 }' ||
    { echo 'FAILED: it was not seen, so the rest says nothing' >&2; exit 1; }
for _ in $(seq "$starts"); do look; done | awk '
    { levels = $1 > levels ? $1 : levels; pixels = $2 > pixels ? $2 : pixels; longest = $4 > longest ? $4 : longest }
    NR == 1 || $3 < looks { looks = $3 }
    NF != 6 || $5 != 1 || $1 > 2 || !$3 { failed++; print "FAILED:", $0 }
    { names[$6] }
    END {
        for (name in names) drawn = drawn " " name
        printf "%d starts, each told once of%s: looked at %d times or more, at most %.1f ms apart; ", NR, drawn, looks, longest
        printf "%d pixels off what stays at most, by %d levels\n", pixels, levels
        exit failed > 0
    }'
