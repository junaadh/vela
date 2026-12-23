#!/bin/sh
# Builds dist/vela.wasm: release, for size but for the VM, stripped. The profile is set here alone, so
# native builds keep the workspace's.
set -eu
cd "$(dirname "$0")"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-zstack-size=4194304"
export CARGO_PROFILE_RELEASE_OPT_LEVEL=${VELA_OPT_LEVEL:-z}
export CARGO_PROFILE_RELEASE_LTO=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_PANIC=abort
export CARGO_PROFILE_RELEASE_STRIP=${VELA_STRIP:-symbols}
# The VM is what programs run in: it alone is built for speed.
cargo ${CARGO_GC-gc} build --config profile.release.package.vela-vm.opt-level=3 -j "${JOBS:-4}" -p vela-wasm --release --target wasm32-unknown-unknown
target_dir=$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
mkdir -p dist
cp "$target_dir/wasm32-unknown-unknown/release/vela_wasm.wasm" dist/vela.wasm
echo "dist/vela.wasm: $(wc -c < dist/vela.wasm) bytes, $(gzip -9 -c dist/vela.wasm | wc -c) gzipped"
