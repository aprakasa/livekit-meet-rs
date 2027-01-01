#!/usr/bin/env bash
# Builds the app and the server for one platform and packs them into dist/.
# Usage: scripts/package.sh <rust target> <package name, such as linux-x64>
set -euo pipefail
cd "$(dirname "$0")/.."

target=$1
name=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
app="livekit-meet-$version-$name"
server="livekit-meet-server-$version-$name"
build="target/$target/release"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist

cargo build --release --locked --package meet-app --target "$target"
cargo build --release --locked --package meet-server --target "$target"

# Some systems only have one of these names.
python=$(command -v python || command -v python3)
"$python" scripts/licenses.py "$target" "$work/licenses"
cp crates/meet-rtc/assets/SOURCES.md "$work/licenses/media.md"
# WebRTC is linked in as a library that LiveKit has built, with its own licenses.
webrtc=$(find target/release/build "$build/build" -path '*livekit_webrtc*' -name LICENSE.md -print -quit 2> /dev/null || true)
cp "${webrtc:?WebRTC came without its licenses}" "$work/licenses/webrtc.md"

server_files() {
    mkdir "$work/$server"
    cp "$build/meet-server${1:-}" LICENSE .env.example "$work/$server/"
    cp -R "$work/licenses" "$work/$server/"
}

windows() {
    server_files .exe
    mkdir "$work/$app"
    cp "$build/livekit-meet.exe" LICENSE "$work/$app/"
    cp -R "$work/licenses" "$work/$app/"
    for package in "$app" "$server"; do
        (cd "$work" && 7z a -bso0 "$package.zip" "$package")
        mv "$work/$package.zip" dist/
    done
}

macos() {
    server_files
    tar -C "$work" -czf "dist/$server.tar.gz" "$server"
    crates/meet-app/macos/bundle.sh "$target"
    local bundle="target/LiveKit Meet.app"
    cp LICENSE "$bundle/Contents/Resources/"
    cp -R "$work/licenses" "$bundle/Contents/Resources/"
    # The files that were added are part of what is signed.
    codesign --force --sign - "$bundle"
    codesign --verify --strict "$bundle"
    ditto -c -k --keepParent "$bundle" "dist/$app.zip"
}

linux() {
    server_files
    tar -C "$work" -czf "dist/$server.tar.gz" "$server"

    local root="$work/$app"
    install -D -m 755 "$build/livekit-meet" "$root/usr/bin/livekit-meet"
    install -D -m 644 packaging/livekit-meet.desktop "$root/usr/share/applications/livekit-meet.desktop"
    install -D -m 644 crates/meet-app/assets/icon.png "$root/usr/share/icons/hicolor/512x512/apps/livekit-meet.png"
    install -D -m 644 LICENSE "$root/usr/share/doc/livekit-meet/copyright"
    install -D -m 644 -t "$root/usr/share/doc/livekit-meet/licenses" "$work/licenses/"*
    tar -C "$work" -czf "dist/$app.tar.gz" "$app"

    # dpkg-shlibdeps finds the libraries the program links to. It loads these by
    # name when it opens a window, plays sound or shares a screen.
    local loaded="libx11-6, libxext6, libxfixes3, libxdamage1, libxrandr2, libxcomposite1"
    loaded+=", libwayland-client0, libvulkan1, libegl1, libgl1, libgbm1, libdrm2, libva2, libva-drm2"
    loaded+=", libasound2t64, libpulse0, libpipewire-0.3-0t64, fontconfig"
    mkdir -p "$work/shlibs/debian"
    touch "$work/shlibs/debian/control"
    local linked
    linked=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$root/usr/bin/livekit-meet" | sed 's/^shlibs:Depends=//')
    mkdir "$root/DEBIAN"
    cat > "$root/DEBIAN/control" <<CONTROL
Package: livekit-meet
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: aprakasa <https://github.com/aprakasa/livekit-meet-rs>
Homepage: https://github.com/aprakasa/livekit-meet-rs
Section: net
Priority: optional
Depends: $linked, $loaded
Recommends: mesa-vulkan-drivers, xdg-desktop-portal
Description: Native client for LiveKit video meetings
CONTROL
    dpkg-deb --build --root-owner-group "$root" "dist/$app.deb"
}

case $target in
    *-windows-*) windows ;;
    *-apple-darwin) macos ;;
    *-linux-*) linux ;;
    *) echo "Unknown target: $target" >&2; exit 1 ;;
esac
ls -l dist
