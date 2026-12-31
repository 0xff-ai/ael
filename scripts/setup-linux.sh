#!/usr/bin/env bash
# Installs the tools of this project in Poolparty's Linux image, as root. See [setup] in .poolparty.toml.
set -euo pipefail

curl -fsSL https://mise.run | MISE_VERSION=v2026.12.21 MISE_QUIET=1 sh
curl -fsSL https://sh.rustup.rs | sh -s -- -yq --profile minimal --default-toolchain none
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
rustup toolchain install
mise trust
mise install
{
  cat <<'EOF'
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
EOF
  mise env -s bash
} >> ~/.profile
