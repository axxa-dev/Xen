# KWin for `kwin.py`: nothing of it is installed on the machine.
FROM registry.fedoraproject.org/fedora:43
RUN dnf -y --setopt=install_weak_deps=False --setopt=tsflags=nodocs install \
        kwin dbus-daemon breeze-cursor-theme wayland-utils \
    && dnf clean all
# The program asks for the right to run ahead of others (cap_sys_nice), which a rootless container does not have:
# with it the kernel refuses to start the program at all. It is only a matter of timing, so it goes.
RUN setcap -r /usr/bin/kwin_wayland && test -z "$(getcap /usr/bin/kwin_wayland)"
