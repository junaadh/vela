#!/bin/sh
# Fetches Node's own tests (test/parallel, test/sequential, test/es-module, test/module-hooks,
# test/report, test/sqlite, test/common, test/fixtures) at the version vela-node ports from, into target/node-suite. Run once; then
#   cargo test --release -p vela --test node_suite            # what passed must still pass
#   VELA_NODE_SUITE=report cargo test --release -p vela --test node_suite -- --nocapture
#                                                            # run all, rewrite the status
set -eu
VERSION=v26.12.1
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DEST="$ROOT/target/node-suite"
if [ -f "$DEST/.vela-version" ] && [ "$(cat "$DEST/.vela-version")" = "$VERSION" ] && [ -d "$DEST/test/sqlite" ]; then
  echo "node-suite: $VERSION already in $DEST"
  exit 0
fi
rm -rf "$DEST"
git clone --quiet --depth 1 --filter=blob:none --sparse --branch "$VERSION" https://github.com/nodejs/node.git "$DEST"
git -C "$DEST" sparse-checkout set test/common test/fixtures test/parallel test/sequential test/es-module test/module-hooks test/report test/sqlite
echo "$VERSION" > "$DEST/.vela-version"
echo "node-suite: $VERSION in $DEST"
