#!/usr/bin/env bash
# Breaks the lines this branch changed in every crate outside the testing suite,
# and fails when no test notices a break. Run it with HEAD as the base before
# each commit of a task, and without a base before opening a PR that changes
# these crates. On a clean main the diff is empty, so there is nothing to check.
# checks/consistency.py fails when a crate is missing from the list below.
# Window code that needs a display survives here: the windowed proof covers it,
# and cargo-mutants does not run that proof.
#
# After a run that missed mutants, `--missed` starts from the same commit and
# tries only what that run did not catch and what was edited since, so trying a
# new test takes about a minute. It believes the last run, so it is never the
# gate: finish with a run without it.

set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

usage() {
    echo "Usage: bash checks/mutants.sh [--missed] [base], where base is a commit: origin/main unless given," >&2
    echo "or with --missed the commit that the last run started from." >&2
    exit 1
}

missed=""
if [ "${1:-}" = "--missed" ]; then
    missed=1
    shift
fi
case "$#:${1:-}" in
    0:* | 1:[!-]*) ;;
    *) usage ;;
esac
named="${1:-origin/main}"
# The commit that the last results started from, kept inside them.
results=target/mutants/mutants.out
last_base="$results/base"
last=""
if [ -n "$missed" ]; then
    if [ ! -f "$last_base" ]; then
        echo "No earlier run to repeat from. Run bash checks/mutants.sh without --missed first." >&2
        exit 1
    fi
    read -r last < "$last_base"
    if [ $# -eq 0 ]; then
        named="$last"
    fi
fi
if ! git rev-parse --verify --quiet "$named^{commit}" > /dev/null; then
    usage
fi

if [ "$(cargo mutants --version 2>/dev/null)" != "cargo-mutants 27.1.0" ]; then
    echo "Missing the pinned cargo-mutants. Run:" >&2
    echo "  cargo install --locked --root target/dev-tools cargo-mutants@27.1.0" >&2
    exit 1
fi

if ! base=$(git merge-base HEAD "$named"); then
    echo "$named shares no commit with this branch, so there is no diff to mutate." >&2
    exit 1
fi
if [ -n "$missed" ] && [ "$base" != "$last" ]; then
    echo "The last run did not start from $named, so it tried other mutants and there is nothing to repeat." >&2
    echo "Run bash checks/mutants.sh --missed without a base, or bash checks/mutants.sh $named first." >&2
    exit 1
fi
untracked=$(git ls-files --others --exclude-standard -- 'kernel/*.rs' 'engine/*.rs' 'tools/*.rs' 'bricks/*.rs')
if [ -n "$untracked" ]; then
    echo "git diff does not show these new files. Run git add -N on them first:" >&2
    echo "$untracked" >&2
    exit 1
fi
# Edits that are not committed yet count too.
if git diff --no-ext-diff --quiet "$base"; then
    echo "No changes against $named; nothing to mutate."
    exit 0
fi

mkdir -p target
diff_file="$PWD/target/branch.diff"
# A personal git setting, such as colours or an attributes file that calls
# Rust binary, would give a diff that cargo-mutants reads as empty, and the gate
# would pass without trying a mutant.
git diff --text --no-color --no-ext-diff --no-textconv --src-prefix=a/ --dst-prefix=b/ "$base" > "$diff_file"
# cargo-mutants starts new results, or leaves the old ones when the diff holds
# no mutant. The mark tells which, so that old results keep their own commit.
if [ -d "$results" ]; then
    : > "$results/older"
fi
# No test reads debug symbols, and every mutant would build them again.
export CARGO_PROFILE_TEST_DEBUG=none
status=0
# Four mutants are tried at once, each in its own copy of the tree. A mutant
# that never ends costs the whole timeout, which is three times the tests of the
# unbroken code.
cargo mutants --no-config --in-diff "$diff_file" ${missed:+--iterate} --timeout-multiplier 3 --jobs 4 \
    -p eng-core -p eng-brick -p eng-scene -p eng-assets -p eng-gpu -p eng-platform -p input -p render-retro -p eng-control -p eng-cli \
    --output target/mutants -- --locked || status=$?
if [ -d "$results" ] && [ ! -f "$results/older" ]; then
    echo "$base" > "$last_base"
fi
rm -f "$results/older"
if [ -n "$missed" ]; then
    echo "This run repeated only the mutants that the last run missed. It is not the gate:"
    echo "run bash checks/mutants.sh without --missed before the PR."
fi
exit "$status"
