#!/bin/bash
# libvirt QEMU hook: hands one PCI graphics card to the guests named below and takes it back afterwards.
#
# Why a hook and not `managed='yes'`: macOS's AMD driver does not start when the card's memory window (BAR 0) is
# larger than 1 GB ("The IOPCIDevice VRAM Memory Descriptor is NULL"), and the host's driver enlarges it to the
# card's whole memory. So before the guest starts the window is set to 256 MB, which needs the card to have no
# driver; `vfio-pci` is bound after that. The guest's `<hostdev>` entries say `managed='no'`.
#
# Nothing here calls libvirt: a hook that does can deadlock the daemon.
#
# This is an example for one machine. Install a copy as /etc/libvirt/hooks/qemu (restart the daemon after adding
# it) and set the five values below for the machine it runs on: `lspci -nn` gives the addresses and the
# identifiers. The hook does nothing for other guests, refuses a card whose identifiers differ from EXPECT, and
# refuses while a program other than the desktop draws on the card.
set -u

GUESTS="xen-macos-gpu"       # guests that get the card, separated by spaces
CARD="0000:05:00.0"          # the graphics function
SOUND="0000:05:00.1"         # its audio function, passed with it
EXPECT="0x1002 0x73ff"       # vendor and device the graphics function must report (here a Radeon RX 6600)
WINDOW_BIT=8                 # resource0_resize takes log2(size in MB): 8 is 256 MB

guest="$1"
phase="$2/$3"
case " $GUESTS " in *" $guest "*) ;; *) exit 0 ;; esac

sys=/sys/bus/pci/devices
say() { echo "qemu hook ($guest): $*" >&2; }

driver_of() { basename "$(readlink "$sys/$1/driver" 2>/dev/null)" 2>/dev/null; }

unbind() {
    local now
    now="$(driver_of "$1")"
    [ -z "$now" ] || echo "$1" > "$sys/$1/driver/unbind"
}

take() {
    [ -d "$sys/$CARD" ] || { say "no device at $CARD"; exit 1; }
    local found
    found="$(cat "$sys/$CARD/vendor") $(cat "$sys/$CARD/device")"
    [ "$found" = "$EXPECT" ] || { say "$CARD is $found, not $EXPECT; edit this hook"; exit 1; }

    # Refuse while a program other than the desktop itself draws on the card: unbinding would break it.
    local node users
    for node in "$sys/$CARD"/drm/renderD*; do
        [ -e "$node" ] || continue
        users="$(lsof -t "/dev/dri/$(basename "$node")" 2>/dev/null | xargs -r -n1 ps -o comm= -p 2>/dev/null |
            sort -u | grep -v -x -e gnome-shell -e systemd -e systemd-logind -e Xwayland | tr '\n' ' ')"
        if [ -n "$users" ]; then
            say "the card is in use by: $users- stop them first"
            exit 1
        fi
    done
    # The same for the card's sound function: unbinding it waits, uninterruptibly, until every program that holds
    # one of its devices (a sound server, usually) lets go.
    for node in "$sys/$SOUND"/sound/card*/*; do
        [ -c "/dev/snd/$(basename "$node")" ] || continue
        users="$(lsof -t "/dev/snd/$(basename "$node")" 2>/dev/null | xargs -r -n1 ps -o comm= -p 2>/dev/null |
            sort -u | tr '\n' ' ')"
        if [ -n "$users" ]; then
            say "the card's sound is in use by: $users- stop them first"
            exit 1
        fi
    done

    modprobe vfio-pci || { say "vfio-pci is not available"; exit 1; }
    local dev
    for dev in "$CARD" "$SOUND"; do
        echo vfio-pci > "$sys/$dev/driver_override"
        unbind "$dev"
    done
    if ! echo "$WINDOW_BIT" > "$sys/$CARD/resource0_resize"; then
        say "could not set the memory window of $CARD"
        give_back
        exit 1
    fi
    for dev in "$CARD" "$SOUND"; do
        echo "$dev" > /sys/bus/pci/drivers_probe
        [ "$(driver_of "$dev")" = vfio-pci ] || { say "$dev did not bind to vfio-pci"; give_back; exit 1; }
    done
}

give_back() {
    local dev
    for dev in "$CARD" "$SOUND"; do
        [ -d "$sys/$dev" ] || continue
        echo > "$sys/$dev/driver_override"
        [ "$(driver_of "$dev")" != vfio-pci ] || unbind "$dev"
    done
    # Remove and rescan rather than probe in place: the host driver then starts from a clean device and enlarges
    # the memory window again itself. Probing in place has failed here with -EEXIST on a leftover sysfs entry.
    for dev in "$SOUND" "$CARD"; do
        [ -d "$sys/$dev" ] && [ -z "$(driver_of "$dev")" ] && echo 1 > "$sys/$dev/remove"
    done
    echo 1 > /sys/bus/pci/rescan
}

case "$phase" in
    prepare/begin) take ;;
    release/end) give_back ;;
esac
exit 0
