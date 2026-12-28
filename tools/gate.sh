#!/bin/sh
# The delivery gate. Run from the workspace root.
#   sh tools/gate.sh            format, tests (both font configurations), doctests, strict rustdoc, lints, release examples
#   sh tools/gate.sh --demo     also run every gallery demo piece on software, gl and vulkan
#   sh tools/gate.sh --probes   also run the real-window input probes on software, gl and vulkan, on Wayland and on X11,
#                               and every window operation against a window manager
# Needs cargo-nextest. --demo needs weston only; --probes also needs Xvfb, Xwayland, xdotool, a C compiler and a
# Python with python-xlib, named by PYTHON when `python3` is another (see docs/development.md).
set -eu
# Compiler scratch stays in the build directory: the system temporary directory may have a quota.
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp"
export TMPDIR
demo=0
probes=0
for arg in "$@"; do
  case "$arg" in
    --demo) demo=1 ;;
    --probes) probes=1 ;;
    *) echo "usage: sh tools/gate.sh [--demo] [--probes]" >&2; exit 2 ;;
  esac
done
step() {
  echo "== $*"
  "$@"
}
window() {
  # $1 backend; the rest is the bench/run.sh command line with its leading environment.
  if [ "$1" = software ]; then
    shift
    step env "$@"
  else
    shift
    step env PULSE_ACCELERATED=1 "$@"
  fi
}
# Every published crate ships the license and the provenance notice; the copies must not drift.
for crate in core draw kit android/ime wayland/handle x11/handle win32 appkit extensions/*; do
  for file in LICENSE-APACHE NOTICE; do
    step cmp "$file" "$crate/$file"
  done
done
# GitHub's files live in .github/; the names in the root are links to them and must stay links.
for file in README.md CHANGELOG.md CONTRIBUTING.md SECURITY.md PULL_REQUEST_TEMPLATE.md; do
  step test "$(readlink "$file")" = ".github/$file"
done
# The change log is generated from docs/changes.json; the two must not drift.
step sh -c 'python3 tools/release-notes.py --changelog | cmp - .github/CHANGELOG.md'
# What lets another application in is in an application only if that asked for it (D-0049).
for crate in xen-ui xen-kit; do
  step sh -c "! cargo tree -p $crate -e all --target all --prefix none | grep '^xen-lend '"
done
# The packages outside the workspace that try the crates have lock files of their own. All of them follow the crates.
for package in . bench/android bench/android/probe bench/lend bench/windows; do
  step cargo update --manifest-path "$package/Cargo.toml" --workspace --locked
done
step cargo fmt --all --check
step cargo nextest run --workspace
step cargo nextest run -p xen-draw -p xen-ui -p xen-kit --no-default-features
step cargo test --doc --workspace
step env RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
step cargo clippy --workspace --all-targets -- -D warnings
step cargo clippy -p xen-draw -p xen-ui -p xen-kit --no-default-features --all-targets -- -D warnings
for renderer in gl vulkan; do
  step cargo clippy -p xen-ui --no-default-features --features "$renderer" --all-targets -- -D warnings
done
if rustup target list --installed 2>/dev/null | grep -q '^aarch64-linux-android$'; then
  step cargo clippy --workspace --target aarch64-linux-android -- -D warnings
else
  echo "== skipped: aarch64-linux-android target is not installed"
fi
step cargo build --release --workspace --examples
if [ "$demo" = 1 ]; then
  for backend in software gl vulkan; do
    step sh bench/demo.sh target/release/examples/gallery "$backend" --demo
  done
fi
if [ "$probes" = 1 ]; then
  for backend in software gl vulkan; do
    for probe in MOTION_PROBE SCROLL_PROBE DRAG_PROBE; do
      window "$backend" "$probe=1" sh bench/run.sh target/release/examples/motion "$backend"
    done
    window "$backend" KIT_PROBE=1 sh bench/run.sh target/release/examples/gallery "$backend"
  done
  # The same probes with the application a client of the X server itself. That server has no GPU, so the two
  # accelerated backends run on Mesa's software drivers.
  mesa="LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe"
  lavapipe=/usr/share/vulkan/icd.d/lvp_icd.$(uname -m).json
  if [ -f "$lavapipe" ]; then mesa="$mesa VK_DRIVER_FILES=$lavapipe"; fi
  for backend in software gl vulkan; do
    for probe in MOTION_PROBE SCROLL_PROBE DRAG_PROBE; do
      step env $mesa PROBE_X11=1 "$probe=1" sh bench/run.sh target/release/examples/motion "$backend"
    done
    step env $mesa PROBE_X11=1 KIT_PROBE=1 sh bench/run.sh target/release/examples/gallery "$backend"
  done
  step "${PYTHON:-python3}" -B bench/window.py target/release/examples/window target/tmp/window
fi
echo "== gate passed"
