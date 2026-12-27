#!/usr/bin/env bash
# Breaks the kernel, eng-scene and eng-control lines this branch changed, and
# fails when no test notices a break. Run before opening a PR that changes
# them. On main itself the diff is empty, so there is nothing to check.

set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

if ! command -v cargo-mutants >/dev/null; then
    echo "Missing cargo-mutants. Run:" >&2
    echo "  cargo install --locked --root target/dev-tools cargo-mutants@27.1.0" >&2
    exit 1
fi

base=$(git merge-base HEAD "${1:-origin/main}")
if [ "$base" = "$(git rev-parse HEAD)" ]; then
    echo "No changes against ${1:-origin/main}; nothing to mutate."
    exit 0
fi

mkdir -p target
diff_file="$PWD/target/branch.diff"
git diff "$base" > "$diff_file"
cargo mutants --in-diff "$diff_file" -p eng-core -p eng-brick -p eng-scene -p eng-control --output target/mutants -- --locked
