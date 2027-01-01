#!/usr/bin/env bash
# Installs the .deb from dist/ on a system without build tools and checks that
# the app finds all its libraries and keeps running. Run it in a clean container.
set -euo pipefail
cd "$(dirname "$0")/.."

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# The app needs a graphics driver, and a window manager to talk to.
apt-get install -qq --yes --no-install-recommends \
    ./dist/*.deb xvfb openbox mesa-vulkan-drivers fonts-dejavu-core > /dev/null

if ldd /usr/bin/livekit-meet | grep 'not found'; then
    exit 1
fi

export DISPLAY=:9 XDG_RUNTIME_DIR=/tmp/run
mkdir -m 700 "$XDG_RUNTIME_DIR"
Xvfb :9 -screen 0 1280x900x24 > /dev/null 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
sleep 1

log=$(mktemp)
status=0
timeout 10 livekit-meet > "$log" 2>&1 || status=$?
# `timeout` ends with 124 when it had to stop the program.
if [ "$status" -ne 124 ]; then
    cat "$log"
    echo "The app ended by itself with status $status"
    exit 1
fi
echo 'The app starts and keeps running'
