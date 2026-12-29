#!/bin/bash
# libvirt QEMU hook: hands one PCI graphics card to the guests named below, one at a time, and takes it back afterwards.
#
# Why a hook and not `managed='yes'`: three faults, of which libvirt knows nothing.
#
# 1. The host's driver (amdgpu, up to Linux 7.4 at least) clears the owner's data of the PCI device when the last program
#    closes the card, and not when it is unbound: a display server can keep it open for hours. If a guest has the card by
#    then, vfio's data is what is cleared. The next thing vfio does with the device is a NULL pointer in the kernel, the
#    card is gone until the machine is started again, and so is whoever waits for it: libvirt, the guest, and the
#    shutdown of the host. So the card is removed and found again between the two owners. What is found is another device
#    to the kernel, and the late cleaning goes to the old one.
# 2. macOS's AMD driver does not start when the card's memory window (BAR 0) is larger than 1 GB ("The IOPCIDevice VRAM
#    Memory Descriptor is NULL"), and the host's driver enlarges it to the card's whole memory.
# 3. AMD's driver for Windows does not start when the card's doorbell window (BAR 2) is 256 MB, the largest it can be and
#    what the host finds this card with (code 43 in the device manager). With 8 MB it does.
#
# The windows can be set while the card has no driver. They are put back before the host has the card again.
#
# The guests' `<hostdev>` entries say `managed='no'`. Nothing here calls libvirt: a hook that does can deadlock the daemon.
#
# This is an example for one machine. Install a copy as /etc/libvirt/hooks/qemu (restart the daemon after adding it) and
# set the values below for the machine it runs on: `lspci -nn` gives the addresses and the identifiers. The hook does
# nothing for other guests, refuses a card whose identifiers differ from EXPECT, and refuses while a program other than
# the desktop draws on the card.
set -u

GUESTS="xen-macos-gpu xen-windows-gpu"   # guests that get the card, separated by spaces
WINDOWS="xen-macos-gpu:0:8 xen-windows-gpu:2:3"   # windows a guest needs at another size: guest:BAR:log2(size in MB)
CARD="0000:05:00.0"                      # the graphics function
SOUND="0000:05:00.1"                     # its audio function, passed with it
EXPECT="0x1002 0x73ff"                   # vendor and device the graphics function must report (here a Radeon RX 6600)
FOUND=/run/qemu-hook.windows             # how large those windows were, for the way back

guest="$1"
phase="$2/$3"
case " $GUESTS " in *" $guest "*) ;; *) exit 0 ;; esac

pci=/sys/bus/pci
sys=$pci/devices
say() { echo "qemu hook ($guest): $*" >&2; }

driver_of() { basename "$(readlink "$sys/$1/driver" 2>/dev/null)" 2>/dev/null; }

unbind() {
    local now
    now="$(driver_of "$1")"
    [ -z "$now" ] || echo "$1" > "$sys/$1/driver/unbind"
}

# Without a driver: removes both functions and has the kernel find them again.
renew() {
    local dev
    for dev in "$SOUND" "$CARD"; do
        [ -d "$sys/$dev" ] && [ -z "$(driver_of "$dev")" ] && echo 1 > "$sys/$dev/remove"
    done
    echo 1 > $pci/rescan
    for _ in $(seq 50); do
        [ -d "$sys/$CARD" ] && [ -d "$sys/$SOUND" ] && return 0
        sleep 0.1
    done
    return 1
}

# How large a window of the card is, the way `resourceN_resize` takes it: log2 of the size in MB.
window() {
    local from to size bits=0
    read -r from to _ < <(sed -n "$(($1 + 1))p" "$sys/$CARD/resource")
    size=$(((to - from + 1) >> 20))
    while [ $((size >>= 1)) -gt 0 ]; do bits=$((bits + 1)); done
    echo "$bits"
}

users_of() { lsof -t "$1" 2>/dev/null | xargs -r -n1 ps -o comm= -p 2>/dev/null | sort -u; }

take() {
    [ -d "$sys/$CARD" ] || { say "no device at $CARD"; exit 1; }
    local found
    found="$(cat "$sys/$CARD/vendor") $(cat "$sys/$CARD/device")"
    [ "$found" = "$EXPECT" ] || { say "$CARD is $found, not $EXPECT; edit this hook"; exit 1; }

    # Refuse while a program other than the desktop itself draws on the card: unbinding would break it.
    local node users
    for node in "$sys/$CARD"/drm/renderD*; do
        [ -e "$node" ] || continue
        users="$(users_of "/dev/dri/$(basename "$node")" |
            grep -v -x -e gnome-shell -e systemd -e systemd-logind -e Xwayland | tr '\n' ' ')"
        if [ -n "$users" ]; then
            say "the card is in use by: $users- stop them first"
            exit 1
        fi
    done
    # The same for the card's sound function: unbinding it waits, uninterruptibly, until every program that holds
    # one of its devices (a sound server, usually) lets go.
    for node in "$sys/$SOUND"/sound/card*/*; do
        [ -c "/dev/snd/$(basename "$node")" ] || continue
        users="$(users_of "/dev/snd/$(basename "$node")" | tr '\n' ' ')"
        if [ -n "$users" ]; then
            say "the card's sound is in use by: $users- stop them first"
            exit 1
        fi
    done

    # An idle card is not put to sleep: what wakes it runs in a thread of the kernel's own, where a fault has nobody to
    # end but that thread, and leaves the card waking for ever.
    if [ "$(cat /sys/module/vfio_pci/parameters/disable_idle_d3 2>/dev/null)" = N ]; then
        modprobe -r vfio_pci 2>/dev/null
    fi
    modprobe vfio-pci disable_idle_d3=1 || { say "vfio-pci is not available"; exit 1; }

    local dev
    for dev in "$CARD" "$SOUND"; do unbind "$dev"; done
    # The host's driver must not have the card once more when it is found.
    trap 'echo 1 > $pci/drivers_autoprobe' EXIT
    echo 0 > $pci/drivers_autoprobe
    renew || { say "the card was not found again"; exit 1; }
    for dev in "$CARD" "$SOUND"; do echo vfio-pci > "$sys/$dev/driver_override"; done
    echo 1 > $pci/drivers_autoprobe
    local one whose bar bits
    : > "$FOUND"
    for one in $WINDOWS; do
        IFS=: read -r whose bar bits <<< "$one"
        [ "$whose" = "$guest" ] || continue
        echo "$bar $(window "$bar")" >> "$FOUND"
        if ! echo "$bits" > "$sys/$CARD/resource${bar}_resize"; then
            say "could not set window $bar of $CARD"
            give_back
            exit 1
        fi
    done
    for dev in "$CARD" "$SOUND"; do
        echo "$dev" > $pci/drivers_probe
        [ "$(driver_of "$dev")" = vfio-pci ] || { say "$dev did not bind to vfio-pci"; give_back; exit 1; }
    done
}

give_back() {
    local dev bar bits
    for dev in "$CARD" "$SOUND"; do
        [ -d "$sys/$dev" ] || continue
        echo > "$sys/$dev/driver_override"
        [ "$(driver_of "$dev")" != vfio-pci ] || unbind "$dev"
    done
    if [ -s "$FOUND" ] && [ -z "$(driver_of "$CARD")" ]; then
        while read -r bar bits; do
            echo "$bits" > "$sys/$CARD/resource${bar}_resize" || say "window $bar of $CARD stays as the guest had it"
        done < "$FOUND"
    fi
    rm -f "$FOUND"
    # Found again rather than probed in place: the host driver then starts from a clean device and enlarges the memory
    # window again itself. Probing in place has failed here with -EEXIST on a leftover sysfs entry.
    renew || say "the card was not found again"
}

case "$phase" in
    prepare/begin) take ;;
    release/end) give_back ;;
esac
exit 0
