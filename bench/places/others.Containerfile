# The compositors of `niri.py`, `labwc.py` and `cosmic.py`: nothing of them is installed on the machine.
FROM registry.fedoraproject.org/fedora:45
RUN dnf -y --setopt=install_weak_deps=False --setopt=tsflags=nodocs install \
        niri labwc cosmic-comp mesa-dri-drivers mesa-libEGL mesa-libGL dejavu-sans-fonts breeze-cursor-theme dbus-daemon \
        libxkbcommon-x11 libX11-xcb libXcursor libXi libXrandr \
    && dnf clean all
