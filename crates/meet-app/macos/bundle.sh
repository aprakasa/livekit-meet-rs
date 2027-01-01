#!/bin/sh
# Builds target/LiveKit Meet.app. macOS only lets an app use the camera and the
# microphone if its bundle says what for.
# Usage: bundle.sh [rust target]
set -eu
cd "$(dirname "$0")/../../.."

cargo build --release --locked --package meet-app ${1:+--target "$1"}
package=$(cargo pkgid --package meet-app)

app="target/LiveKit Meet.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/${1:+$1/}release/livekit-meet" "$app/Contents/MacOS/"
cp crates/meet-app/macos/Info.plist "$app/Contents/"
cp crates/meet-app/assets/icon.icns "$app/Contents/Resources/"
plutil -insert CFBundleShortVersionString -string "${package##*[@#]}" "$app/Contents/Info.plist"

# Signed for this machine only. Others need a Developer ID and notarisation.
codesign --force --sign - "$app"
echo "$app"
