#!/bin/sh
# Builds Tern Server (the engine without the window) for Linux: server-dist/tern-server-linux-{x86_64,aarch64}.tar.gz.
#   scripts/build-servers.sh [x86_64] [aarch64]        (both without an argument; needs Docker)
# Both on one machine: Debian bullseye (glibc 2.31, so it runs on most Linux machines of the last years) with Debian's own
# cross compiler for the other processor (only from bullseye's main archive: its security archive loses files). Each is
# started once, the foreign one with an emulator.
set -e
cd "$(dirname "$0")/.."
docker build -t tern-server-build - <<'DOCKERFILE'
FROM rust:1-bullseye
RUN case "$(dpkg --print-architecture)" in amd64) other=aarch64 ;; *) other=x86-64 ;; esac \
 && sed -i /security/d /etc/apt/sources.list && apt-get update && apt-get install -y --no-install-recommends gcc-$other-linux-gnu g++-$other-linux-gnu qemu-user-static \
 && rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
DOCKERFILE
# the person's own user and download cache, so nothing in target/ belongs to root and nothing is downloaded twice
mkdir -p "$HOME/.cargo/registry" "$HOME/.cargo/git" server-dist
docker run --rm --init --cpus "${BUILD_CPUS:-4}" --user "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/tmp/cargo \
  -v "$HOME/.cargo/registry:/tmp/cargo/registry" -v "$HOME/.cargo/git:/tmp/cargo/git" -v "$(cd .. && pwd):/work" -w /work/native \
  tern-server-build sh -c '
set -e
for arch in "$@"; do
  gnu=$arch-linux-gnu; target=$arch-unknown-linux-gnu; run=""
  if [ "$arch" != "$(uname -m)" ]; then
    run="qemu-$arch-static -L /usr/$gnu"
    name=$(echo "$target" | tr - _)
    export "CARGO_TARGET_$(echo "$name" | tr a-z A-Z)_LINKER=$gnu-gcc" "CC_$name=$gnu-gcc" "CXX_$name=$gnu-g++" "AR_$name=$gnu-ar"
  fi
  cargo build --release --locked --no-default-features --target "$target"
  cp "target/$target/release/tern-native" server-dist/tern-server
  "$gnu-strip" server-dist/tern-server
  echo "$arch: $($run server-dist/tern-server version)"
  tar -czf "server-dist/tern-server-linux-$arch.tar.gz" -C server-dist tern-server
  rm server-dist/tern-server
done' sh ${@:-x86_64 aarch64}
ls -lh server-dist
