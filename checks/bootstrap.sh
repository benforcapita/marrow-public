#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source checks/env.sh

rustup show active-toolchain
(
    cd lints
    rustup show active-toolchain
    # Dylint 6.7 requires Rust >= 1.98. Build tools separately from the stable runtime.
    # Cargo skips a version that this checkout already has. Others on PATH do not count.
    cargo install --locked --root ../target/dev-tools cargo-dylint@6.7.0 dylint-link@6.7.0
)
if [ "$(uname -s)" = "Linux" ] && [ -z "${VK_DRIVER_FILES:-}" ]; then
    if ! compgen -G "/usr/share/vulkan/icd.d/*.json" >/dev/null && ! compgen -G "/etc/vulkan/icd.d/*.json" >/dev/null; then
        echo "Warning: no Vulkan ICD manifest found. Install mesa-vulkan-drivers and libvulkan1 for headless GPU tests." >&2
    fi
fi
