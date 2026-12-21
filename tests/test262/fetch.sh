#!/bin/sh
# Fetches TC39's test262 (the ECMAScript conformance suite) at a pinned commit into
# target/test262: the harness and the tests, not the staging area. Run once; then
#   cargo test --release -p vela --test test262                     # what passed must still pass
#   VELA_TEST262=built-ins/Array cargo test --release -p vela --test test262 -- --nocapture
#                                                    # run one directory, print what failed
#   VELA_TEST262=report:built-ins/Array cargo test --release -p vela --test test262 -- --nocapture
#                                                    # the same, and record it in passing.txt
# See crates/vela/tests/test262.rs for how a test runs.
set -eu
COMMIT=3bdf15a6e251c469fea90cc613486b84272785a7
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
DEST="$ROOT/target/test262"
if [ -f "$DEST/.vela-version" ] && [ "$(cat "$DEST/.vela-version")" = "$COMMIT" ]; then
  echo "test262: $COMMIT already in $DEST"
  exit 0
fi
rm -rf "$DEST"
git init --quiet "$DEST"
git -C "$DEST" remote add origin https://github.com/tc39/test262.git
git -C "$DEST" sparse-checkout set harness test/built-ins test/language test/annexB test/intl402
git -C "$DEST" fetch --quiet --depth 1 --filter=blob:none origin "$COMMIT"
git -C "$DEST" checkout --quiet FETCH_HEAD
# Test files are read and run as scripts by the driver; what is imported (module tests and
# their fixtures) is a module, as test262 says, whatever its syntax.
printf '{ "type": "module" }\n' > "$DEST/test/package.json"
echo "$COMMIT" > "$DEST/.vela-version"
echo "test262: $COMMIT in $DEST"
