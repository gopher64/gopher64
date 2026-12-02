#!/usr/bin/env bash
# Builds gopher64 for the Wii U inside Docker and writes target/wiiu/gopher64.{elf,rpx,wuhb}.
#
# The first run builds the Rust toolchain image (about 6 minutes, needs ~15 GB of disk). After that
# a build takes about half a minute. Nothing from your machine is used besides this repository.
set -euo pipefail
cd "$(dirname "$0")/.."

docker image inspect gopher64-wiiu-toolchain >/dev/null 2>&1 \
  || docker build -t gopher64-wiiu-toolchain wiiu/toolchain
docker image inspect gopher64-wiiu-dev >/dev/null 2>&1 \
  || docker build -f wiiu/toolchain/Dockerfile.dev -t gopher64-wiiu-dev wiiu/toolchain

exec docker run --rm -v "$PWD":/work -v gopher64-wiiu-registry:/opt/cargo/registry \
  -v gopher64-wiiu-target:/cache/target -e CARGO_TARGET_DIR=/cache/target gopher64-wiiu-dev bash -c '
set -euo pipefail
git config --global --add safe.directory "*"
# symbols and relocations must survive for the ELF -> RPX conversion
export CARGO_PROFILE_RELEASE_STRIP=none
cargo +cafe build --release --bin gopher64 --no-default-features --target powerpc-nintendo-cafe "$@"
mkdir -p /work/target/wiiu
cp /cache/target/powerpc-nintendo-cafe/release/gopher64.elf /work/target/wiiu/gopher64.elf
cargo-wiiu wiiu rpx /work/target/wiiu/gopher64.elf /work/target/wiiu/gopher64.rpx
cargo-wiiu wiiu wuhb /work/target/wiiu/gopher64.rpx /work/target/wiiu/gopher64.wuhb \
  --name "Gopher64" --icon /work/assets/wiiu/icon.png \
  --tv-image /work/assets/wiiu/tv.png --drc-image /work/assets/wiiu/drc.png
ls -la /work/target/wiiu
' bash "$@"
