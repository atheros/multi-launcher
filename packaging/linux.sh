#!/usr/bin/env bash
set -euo pipefail

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
app=$(mktemp -d)
chmod 755 "$app"
mkdir -p dist "$app/usr/share/applications" "$app/DEBIAN"
install -Dm755 target/release/multi-launcher "$app/usr/bin/multi-launcher"
install -Dm644 LICENSE "$app/usr/share/doc/multi-launcher/copyright"
install -Dm644 assets/Multi-Launcher.svg "$app/usr/share/icons/hicolor/scalable/apps/multi-launcher.svg"
cat > "$app/usr/share/applications/multi-launcher.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Multi-Launcher
Exec=multi-launcher
Icon=multi-launcher
Categories=Development;
Terminal=false
EOF
cat > "$app/DEBIAN/control" <<EOF
Package: multi-launcher
Version: $version
Architecture: amd64
Maintainer: Multi-Launcher <atheros@users.noreply.github.com>
Depends: git, libfontconfig1, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0, libxcb1, libvulkan1, libssl3t64
Recommends: npm, curl
Description: Run scripts and manage local Git projects in one window.
EOF
deb="dist/multi-launcher_${version}_amd64.deb"
dpkg-deb --build --root-owner-group "$app" "$deb"
dpkg-deb --info "$deb"
mv "$app/DEBIAN" "$app.control"
ln -s usr/bin/multi-launcher "$app/AppRun"
ln -s usr/share/applications/multi-launcher.desktop "$app/multi-launcher.desktop"
rsvg-convert -w 256 -h 256 assets/Multi-Launcher.svg -o "$app/multi-launcher.png"
curl -fLsS --retry 3 https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage -o appimagetool
chmod +x appimagetool
image=dist/Multi-Launcher-x86_64.AppImage
ARCH=x86_64 ./appimagetool --appimage-extract-and-run "$app" "$image"
"$image" --appimage-extract
test -x squashfs-root/AppRun
