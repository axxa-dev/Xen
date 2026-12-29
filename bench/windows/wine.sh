#!/bin/sh
# Runs a Windows program under Wine, in a container that has no network and nothing of the person's; see
# docs/development.md:
#   sh bench/windows/wine.sh FOLDER PROGRAM ARGS...
# FOLDER is what the program sees as T:\, and PROGRAM and those of ARGS that name something in it are paths there.
# XEN_SOFTWARE_FIRST and XEN_LOSE_DEVICE are handed on. The image and the home that Wine takes minutes to make are kept.
set -eu
image=localhost/xen-wine
kept=${XDG_CACHE_HOME:-$HOME/.cache}/xen-wine
folder=$(realpath "$1"); shift

if ! podman image exists $image; then
    podman build -t $image - <<'IMAGE'
FROM registry.fedoraproject.org/fedora:45
RUN dnf -y install --setopt=install_weak_deps=False wine-core mesa-vulkan-drivers mesa-dri-drivers mesa-libGL \
    mesa-libEGL libglvnd-glx vulkan-loader xorg-x11-server-Xvfb xcompmgr && dnf clean all
IMAGE
fi

contained() {
    home=$1; shift
    podman run --rm --network none --userns keep-id --security-opt label=disable \
        -e XEN_SOFTWARE_FIRST -e XEN_LOSE_DEVICE -v "$home:/wine" -v "$folder:/folder:ro" \
        $image timeout "${LIMIT:-300}" sh -c '
            export HOME=/wine WINEPREFIX=/wine/prefix WINEDEBUG=-all WINEDLLOVERRIDES="mscoree=;mshtml=" DISPLAY=:7
            export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LIBGL_ALWAYS_SOFTWARE=1
            Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
            sleep 1
            xcompmgr -n >/dev/null 2>&1 &
            "$@"; code=$?
            wineserver -k
            exit $code' - "$@"
}

if [ ! -d "$kept" ]; then
    mkdir -p "$kept.new"
    # Its end does not come by itself.
    LIMIT=280 contained "$kept.new" wine wineboot -i >/dev/null 2>&1 || true
    ln -sfn /folder "$kept.new/prefix/dosdevices/t:"
    # Wine draws the frames itself, so a press on one of them is its own to answer.
    contained "$kept.new" wine reg add 'HKCU\Software\Wine\X11 Driver' /v Managed /d N /f >/dev/null 2>&1
    mv "$kept.new" "$kept"
fi

# Each run has a home of its own, so that several can go on at once.
once=$(mktemp -d "$kept.XXXXXX")
trap 'rm -rf "$once"' EXIT
cp -a --reflink=auto "$kept/." "$once"
for word in "$@"; do
    shift
    if [ -e "$folder/$word" ]; then
        word="T:\\$(printf %s "$word" | tr / '\\')"
    fi
    set -- "$@" "$word"
done
contained "$once" wine "$@"
