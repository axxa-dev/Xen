# Programs people have, for `desk.py`: what is dragged out of an application is let go over them. Nothing of it is
# installed on the machine.
FROM registry.fedoraproject.org/fedora:43
RUN dnf -y --setopt=install_weak_deps=False --setopt=tsflags=nodocs install \
        dbus-daemon python3 xdg-user-dirs dejavu-sans-fonts dejavu-sans-mono-fonts mesa-dri-drivers \
        adwaita-icon-theme breeze-icon-theme breeze-cursor-theme qt6-qtwayland qt6-qtbase-gui \
        nautilus gnome-text-editor dolphin kwrite Thunar mousepad firefox chromium \
    && dnf clean all
