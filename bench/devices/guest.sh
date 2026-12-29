#!/bin/bash
# In the guest, as root: a desktop on the first console, the program in it, then the devices (see run.py).
exec >> /mnt/start.log 2>&1
cd /mnt || exit 1
. /mnt/what # DESKTOP, WAY and the WORDS of the program
modprobe uinput
udevadm settle
run=/run/user/1000
desk() {
    # A session of its own on the console, as a display manager would give it.
    systemd-run --unit=desk --collect -p User=person -p PAMName=login -p TTYPath=/dev/tty1 -p StandardInput=tty \
        -p TTYReset=yes -p TTYVHangup=yes -p UtmpIdentifier=tty1 -p UtmpMode=user -p Environment="XDG_SESSION_TYPE=wayland XDG_SEAT=seat0 XDG_VTNR=1 LIBSEAT_BACKEND=logind WLR_RENDERER=pixman" \
        -p StandardOutput=append:/mnt/desk.log -p StandardError=append:/mnt/desk.log "$@"
}
chvt 1
case $DESKTOP in
gnome) desk /usr/bin/gnome-shell --wayland ;;
labwc) desk /usr/bin/labwc ;;
esac
for _ in $(seq 120); do
    socket=$(ls $run 2>/dev/null | grep -E '^wayland-[0-9]+$' | head -1)
    [ -n "$socket" ] && break
    sleep .5
done
sleep 6
as() {
    runuser -u person -- env XDG_RUNTIME_DIR=$run DBUS_SESSION_BUS_ADDRESS=unix:path=$run/bus HOME=/home/person "$@"
}
if [ "$DESKTOP" = gnome ]; then
    as gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
        --method org.freedesktop.DBus.Properties.Set org.gnome.Shell OverviewActive '<false>'
    sleep 2
fi
log=/mnt/pointers.log
: > $log
chmod 666 $log
if [ "$WAY" = x11 ]; then
    at="XEN_SOFTWARE_FIRST=0 DISPLAY=:0 XAUTHORITY=$(ls -t $run/.mutter-Xwaylandauth.* 2>/dev/null | head -1)"
else
    at="XEN_SOFTWARE_FIRST=0 WAYLAND_DISPLAY=$socket"
fi
# shellcheck disable=SC2086
as $at /mnt/pointers $WORDS >> $log 2>&1 < /dev/null &
for _ in $(seq 60); do
    grep -q '^frame' $log && break
    sleep .5
done
sleep 2
carry=
case " $WORDS " in *" carry "*) carry=carry ;; esac
python3 /mnt/work.py "$(cat /sys/class/drm/card*-Virtual-1/modes | head -1)" $log $carry < /dev/null
: > /mnt/show
sleep 2
: > /mnt/finished
sync
systemctl poweroff
