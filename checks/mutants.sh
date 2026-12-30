#!/usr/bin/env bash
# Breaks the lines this branch changed in every crate outside the testing suite,
# and fails when no test notices a break. Run before opening a PR that changes
# them. On a clean main the diff is empty, so there is nothing to check.
# checks/consistency.py fails when a crate is missing from the list below.
# Window code that needs a display survives here: the windowed proof covers it,
# and cargo-mutants does not run that proof.

set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

if [ "$(cargo mutants --version 2>/dev/null)" != "cargo-mutants 27.1.0" ]; then
    echo "Missing the pinned cargo-mutants. Run:" >&2
    echo "  cargo install --locked --root target/dev-tools cargo-mutants@27.1.0" >&2
    exit 1
fi

base=$(git merge-base HEAD "${1:-origin/main}")
untracked=$(git ls-files --others --exclude-standard -- 'kernel/*.rs' 'engine/*.rs' 'tools/*.rs' 'bricks/*.rs')
if [ -n "$untracked" ]; then
    echo "git diff does not show these new files. Run git add -N on them first:" >&2
    echo "$untracked" >&2
    exit 1
fi
# Edits that are not committed yet count too.
if git diff --quiet "$base"; then
    echo "No changes against ${1:-origin/main}; nothing to mutate."
    exit 0
fi

mkdir -p target
diff_file="$PWD/target/branch.diff"
git diff "$base" > "$diff_file"
cargo mutants --in-diff "$diff_file" \
    -p eng-core -p eng-brick -p eng-scene -p eng-assets -p eng-gpu -p eng-platform -p input -p render-retro -p eng-control -p eng-cli \
    --output target/mutants -- --locked
