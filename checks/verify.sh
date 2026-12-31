#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

if [ ! -x target/dev-tools/bin/dylint-link ] || [ "$(cargo dylint --version)" != "cargo-dylint 6.7.0" ]; then
    echo "Missing the pinned Dylint tools. Run bash checks/bootstrap.sh first." >&2
    exit 1
fi

cargo fmt --all --check
cargo fmt --manifest-path lints/Cargo.toml --check
cargo fmt --manifest-path checks/fixtures/Cargo.toml --check
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 checks/architecture.py
python3 checks/consistency.py
(cd lints && cargo check --locked)
nightly=$(cd lints && rustup show active-toolchain | cut -d' ' -f1)
cargo +"$nightly" -Zpublic-dependency check --locked --lib -p eng-core
# Only nightly compares the error code of a compile_fail example with the real
# one; stable accepts any failure.
cargo +"$nightly" test --locked --doc -p eng-core -p eng-brick -p eng-gpu
cargo dylint --workspace --all --fail-on-no-libraries -- --locked --all-targets
PYTHONPATH=checks python3 -m unittest -v test_architecture test_consistency test_vision_review test_lint test_wiki test_process test_mutants
cargo test --locked --workspace
