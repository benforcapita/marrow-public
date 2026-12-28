#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

if ! command -v dylint-link >/dev/null || ! cargo dylint --version; then
    echo "Missing Dylint tools. Run bash checks/bootstrap.sh first." >&2
    exit 1
fi

cargo fmt --all --check
cargo fmt --manifest-path lints/Cargo.toml --check
cargo fmt --manifest-path checks/fixtures/Cargo.toml --check
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 checks/architecture.py
(cd lints && cargo check --locked)
nightly=$(cd lints && rustup show active-toolchain | cut -d' ' -f1)
cargo +"$nightly" -Zpublic-dependency check --locked --lib -p eng-core
cargo dylint --workspace --all --fail-on-no-libraries -- --locked --all-targets
PYTHONPATH=checks python3 -m unittest -v test_architecture test_lint test_wiki test_process
cargo test --locked --workspace
