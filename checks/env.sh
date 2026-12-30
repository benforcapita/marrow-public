# Source from the repository root for local Cargo commands and CI.
if ! command -v rustup >/dev/null; then
    echo "Install rustup and add it to PATH before running Marrow checks." >&2
    return 1
fi

# Homebrew can expose rustup without adding its Cargo and rustc proxies.
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
    proxy_dir=$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve().parent)' "$(command -v rustup)")
    export PATH="$proxy_dir:$PATH"
fi
# Cargo searches its own folder first, unless PATH names it.
export PATH="$PWD/target/dev-tools/bin:$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
export DYLINT_LIBRARIES_DIR="$PWD/target/dylint/libraries"
