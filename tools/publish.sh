#!/bin/sh
# Publish every crate of the workspace to crates.io, in dependency order (D-0040). Run by the release workflow with
# CARGO_REGISTRY_TOKEN set; not meant to be run by hand. A crate whose version is already in the registry is skipped,
# so an interrupted release can be run again. crates.io accepts five new crates at once and then one every ten
# minutes: a refused upload is retried after that interval.
set -eu
version=$(python3 tools/version.py)
log=$(mktemp)
trap 'rm -f "$log"' EXIT
for crate in xen-scene xen-draw xen-android-ime xen-wayland-handle xen-x11-handle xen-win32 xen-appkit xen-ui xen-kit xen-vector xen-terminal xen-meter xen-fonts xen-reach xen-lend; do
  attempt=0
  while :; do
    attempt=$((attempt + 1))
    echo "== $crate $version (attempt $attempt)"
    if cargo publish --locked -p "$crate" >"$log" 2>&1; then
      cat "$log"
      break
    fi
    cat "$log"
    if grep -qi "already exists\|already uploaded" "$log"; then
      echo "== $crate $version is already published"
      break
    fi
    if grep -qi "429\|too many\|rate limit\|published too many" "$log" && [ "$attempt" -lt 6 ]; then
      echo "== the registry limits new crates; waiting eleven minutes"
      sleep 660
      continue
    fi
    exit 1
  done
done
echo "== published $version"
