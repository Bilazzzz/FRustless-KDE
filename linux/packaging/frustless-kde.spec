# Binary repackage of the locked workspace staged by build-rpm.sh.
%global debug_package %{nil}
Name: frustless-kde
Epoch: 1
Version: %{app_version}
Release: 1%{?dist}
Summary: Animated wallpapers for KDE Plasma 6 on Wayland
License: GPL-3.0-only
URL: https://github.com/Bilazzzz/FRustless-KDE
Source0: payload.tar
ExclusiveArch: x86_64
# rpmbuild discovers the linked ELF libraries. These dependencies cover dlopen,
# QML imports, helpers and the sandbox which ELF dependency generation misses.
Requires: mpv-libs, vulkan-loader, libglvnd-egl, libwayland-client, libwayland-egl
Requires: qt6-qtwayland, qt6-qtdeclarative, webkit2gtk4.1, alsa-lib
Requires: bubblewrap, xdg-dbus-proxy, xdg-utils, ca-certificates
Recommends: mesa-vulkan-drivers, mesa-va-drivers, pulseaudio-libs, gtk-layer-shell
Recommends: gstreamer1-plugins-good, yt-dlp

%description
Play Workshop scenes, web and video wallpapers with a native Plasma 6 wallpaper
plugin. Includes the manager and renderer. Does not change user desktops.

%install
mkdir -p "%{buildroot}"
tar -xf "%{SOURCE0}" -C "%{buildroot}"

%files
%license %{_licensedir}/%{name}
%{_bindir}/%{name}
%{_bindir}/%{name}-tools
%{_prefix}/lib/%{name}
%{_datadir}/plasma/wallpapers/io.github.Bilazzzz.frustless_kde.wallpaper
%{_datadir}/gnome-shell/extensions/frustless-kde@bilazzzz.github.io
%{_datadir}/applications/io.github.Bilazzzz.frustless_kde.*.desktop
%{_datadir}/metainfo/io.github.Bilazzzz.frustless_kde.Manager.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/io.github.Bilazzzz.frustless_kde.Manager.png
%{_docdir}/%{name}
