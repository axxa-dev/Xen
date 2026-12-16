#!/bin/sh
# The delivery gate. Run from the workspace root.
#   sh tools/gate.sh            format, tests (both font configurations), doctests, strict rustdoc, lints, release examples
#   sh tools/gate.sh --demo     also run every gallery demo piece on software, gl and vulkan
#   sh tools/gate.sh --probes   also run the real-window input probes on software, gl and vulkan
# Needs cargo-nextest. --demo needs weston only; --probes also needs Xvfb, Xwayland and a C compiler
# (see docs/development.md).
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
for crate in core kit extensions/terminal extensions/svg android/ime; do
  for file in LICENSE-APACHE NOTICE; do
    step cmp "$file" "$crate/$file"
  done
done
step cargo fmt --all --check
step cargo nextest run --workspace
step cargo nextest run -p xen-ui -p xen-kit --no-default-features
step cargo test --doc --workspace
step env RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
step cargo clippy --workspace --all-targets -- -D warnings
step cargo clippy -p xen-ui -p xen-kit --no-default-features --all-targets -- -D warnings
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
fi
echo "== gate passed"
