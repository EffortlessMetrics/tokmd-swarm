#!/usr/bin/env bash
set -euo pipefail

export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
tool_root="$HOME/.local/share/tokmd-codex"
# The required MSRV step in .github/workflows/ci.yml selects this version.
workspace_toolchain=1.95.0
toolchains=(stable "$workspace_toolchain")

check_node() {
    local version
    version=$("$1" --version)
    if [[ "$version" != "$2" || ! "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        printf 'Expected Node.js %s, got %s\n' "$2" "$version" >&2
        return 1
    fi
    printf '%s\n' "$version"
}

if (( $# )); then
    if [[ $# != 1 || $1 != --check ]]; then
        printf 'Usage: bash %s [--check]\n' "$0" >&2
        exit 2
    fi
    export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true
    git --version
    cc --version
    active=$(readlink "$tool_root/node/current")
    check_node "$tool_root/node/current/bin/node" "$active"
    "$tool_root/uv/uv" --version
    for channel in "${toolchains[@]}"; do
        rustup run "$channel" rustc --version
        rustup run "$channel" cargo --version
        rustup run "$channel" cargo fmt --version
        rustup run "$channel" cargo clippy --version
    done
    rustup run "$workspace_toolchain" cargo metadata --locked --offline --format-version 1 >/dev/null
    exit 0
fi

case "$(uname -m)" in
    x86_64) node_arch=x64 ;;
    aarch64|arm64) node_arch=arm64 ;;
    *) printf 'Unsupported Node.js architecture: %s\n' "$(uname -m)" >&2; exit 1 ;;
esac

if ! command -v rustup >/dev/null; then
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs |
        sh -s -- -y --default-toolchain none --no-modify-path
fi

for channel in "${toolchains[@]}"; do
    rustup toolchain install "$channel" --profile minimal \
        --component rustfmt,clippy --no-self-update
done
rustup run "$workspace_toolchain" cargo fetch --locked --manifest-path Cargo.toml

node_root="$tool_root/node"
mkdir -p "$node_root"

# Resolve the latest release from Node.js, then download that exact archive.
node_dist=https://nodejs.org/dist
node_checksum=$(curl --proto '=https' --tlsv1.2 -fsSL "$node_dist/latest/SHASUMS256.txt" |
    awk -v arch="$node_arch" '$2 ~ ("^node-v[0-9]+\\.[0-9]+\\.[0-9]+-linux-" arch "\\.tar\\.xz$") { print }' |
    sort -k2,2V | tail -n 1)
if [[ -z "$node_checksum" ]]; then
    printf 'No official Node.js Linux archive found for %s\n' "$node_arch" >&2
    exit 1
fi
read -r _ node_archive <<< "$node_checksum"
node_version=${node_archive#node-}
node_version=${node_version%%-linux-*}

if [[ ! -x "$node_root/$node_version/bin/node" ]]; then
    stage=$(mktemp -d "$node_root/.install.XXXXXXXX")
    trap 'rm -rf -- "$stage"' EXIT
    curl --proto '=https' --tlsv1.2 -fsSL "$node_dist/$node_version/$node_archive" \
        -o "$stage/$node_archive"
    (
        cd "$stage"
        sha256sum --check --strict <<< "$node_checksum"
        mkdir extracted
        tar -xJf "$node_archive" -C extracted --strip-components=1
        mv -T extracted "$node_root/$node_version"
    )
fi
check_node "$node_root/$node_version/bin/node" "$node_version"
ln -sfnT "$node_version" "$node_root/current"

curl --proto '=https' --tlsv1.2 -fsSL https://astral.sh/uv/install.sh |
    UV_UNMANAGED_INSTALL="$tool_root/uv" sh

# Verify the same contracts in a new shell before declaring setup successful.
bash "$0" --check
