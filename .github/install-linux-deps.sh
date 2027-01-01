#!/bin/sh
# Installs what the workspace needs to build on Ubuntu 24.04.
set -eu

# WebRTC's headers need clang 21, which Ubuntu does not have yet.
curl -sSf https://apt.llvm.org/llvm-snapshot.gpg.key |
    sudo tee /etc/apt/trusted.gpg.d/llvm.asc > /dev/null
echo 'deb http://apt.llvm.org/noble/ llvm-toolchain-noble-21 main' |
    sudo tee /etc/apt/sources.list.d/llvm.list > /dev/null

sudo apt-get update
sudo apt-get install -y --no-install-recommends \
    clang-21 libclang-dev cmake pkg-config \
    libglib2.0-dev libva-dev libdrm-dev libgbm-dev \
    libx11-dev libxfixes-dev libxdamage-dev libxrandr-dev libxcomposite-dev libxext-dev \
    libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libasound2-dev

if [ -n "${GITHUB_ENV:-}" ]; then
    printf 'CC=clang-21\nCXX=clang++-21\n' >> "$GITHUB_ENV"
else
    echo 'Now run: export CC=clang-21 CXX=clang++-21'
fi
