#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

rustup show active-toolchain
(
    cd lints
    rustup show active-toolchain
    if command -v dylint-link >/dev/null && cargo dylint --version >/dev/null 2>&1; then
        echo "Dylint tools are already installed."
    else
        # Dylint 6.7 requires Rust >= 1.98. Build tools separately from the stable runtime.
        cargo install --locked --root ../target/dev-tools cargo-dylint@6.7.0 dylint-link@6.7.0
    fi
)
