#!/bin/sh
# Compares the simulated mesh on another commit with the working tree, and
# prints a Markdown table: tools/compare-mesh.sh [commit]
# Both use the simulator of the working tree.
set -eu
cd "$(dirname "$0")/.."
results=$(mktemp -d)
base=$results/base
trap 'git worktree remove --force "$base" 2>/dev/null || true; rm -rf "$results"' EXIT

git worktree add --quiet --detach "$base" "${1:-develop}"
rm -rf "$base/crates/terp-repeater/tests/mesh"
cp -R crates/terp-repeater/tests/mesh "$base/crates/terp-repeater/tests/mesh"
cp tools/mesh-viewer.html "$base/tools/"

# Cargo can't tell the two checkouts apart, so in one target directory it would
# run the first version twice.
run() {
    CARGO_TARGET_DIR="$1" cargo test --quiet --locked -p terp-repeater --test mesh -- --ignored compare >&2
}
(cd "$base" && MESH_AFTER="$results/before" run "$OLDPWD/target/mesh-base")
MESH_BEFORE="$results/before" MESH_AFTER="$results/table" run "$PWD/target"
cat "$results/table"
